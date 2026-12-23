use {
    crate::client::Client,
    merman_api::{
        EditorDefaults,
        Marks,
        ReqLangEditorMeta,
        ReqLangFileState,
        RespLangEditorMeta,
    },
    merman_langserver::{
        Announce,
        CompileError,
        Compiled,
        Source,
    },
    std::{
        cell::RefCell,
        collections::{
            BTreeMap,
            BTreeSet,
            HashMap,
            HashSet,
        },
        path::Path,
        rc::Rc,
    },
};

#[derive(Default, Clone)]
pub struct LangFile {
    pub dirty: HashSet<String>,
    pub compiles: BTreeMap<(String, i64), Compiled>,
}

#[derive(Clone)]
pub struct LangExport {
    pub ended_ms: i64,
    pub import_state: i64,
    pub server: String,
    pub source: Source,
    pub type_name: Option<String>,
    pub type_source: Option<Source>,
}

#[derive(Clone)]
pub struct LangEditor {
    pub meta: RespLangEditorMeta,
    pub root: String,
}

#[derive(Clone)]
pub enum LangEditorOutput {
    Shared(LangEditor),
    Unique,
}

pub struct Lang {
    pub changed: RefCell<Option<Rc<dyn Fn(&str)>>>,
    pub client: Client,
    defaults: EditorDefaults,
    editors: RefCell<HashMap<String, (i64, RespLangEditorMeta)>>,
    fetching: RefCell<HashMap<String, i64>>,
    files: RefCell<HashMap<String, LangFile>>,
    marked: RefCell<BTreeSet<String>>,
    roots: RefCell<BTreeSet<String>>,
    servers: RefCell<BTreeMap<String, bool>>,
}

pub fn lang_source_key(source: &Source) -> &str {
    match source {
        Source::Local(local) => return &local.path,
        Source::Remote(remote) => return &remote.spec,
    }
}

fn lang_ext(path: &str) -> Option<String> {
    return Path::new(path).extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase());
}

impl Lang {
    pub fn lang_new(client: Client, marks: Marks, defaults: EditorDefaults) -> Rc<Lang> {
        let lang = Rc::new(Lang {
            client: client,
            changed: RefCell::new(None),
            defaults: defaults,
            editors: RefCell::new(HashMap::new()),
            fetching: RefCell::new(HashMap::new()),
            files: RefCell::new(HashMap::new()),
            marked: RefCell::new(marks.editors.into_iter().collect()),
            roots: RefCell::new(marks.roots.into_iter().collect()),
            servers: RefCell::new(BTreeMap::new()),
        });
        let built = lang.lang_built();
        for path in built {
            lang.lang_load(path);
        }
        return lang;
    }

    fn lang_notify(&self, path: &str) {
        let changed = self.changed.borrow().clone();
        if let Some(changed) = changed {
            changed(path);
        }
        return;
    }

    pub fn lang_announce(self: &Rc<Self>, server: &str, announce: Announce) {
        let path = {
            let mut files = self.files.borrow_mut();
            match announce {
                Announce::Dirty(dirty) => {
                    let path = dirty.path;
                    let file = files.entry(path.clone()).or_default();
                    file.dirty.insert(server.to_string());
                    file.compiles.retain(|(s, _), _| s != server);
                    path
                },
                Announce::Compiled(compiled) => {
                    let path = lang_source_key(&compiled.source).to_string();
                    files
                        .entry(path.clone())
                        .or_default()
                        .compiles
                        .insert((server.to_string(), compiled.import_state), compiled);
                    path
                },
                Announce::Settled(settled) => {
                    let path = settled.path;
                    files.entry(path.clone()).or_default().dirty.remove(server);
                    path
                },
                Announce::Removed(removed) => {
                    let path = removed.path;
                    if let Some(file) = files.get_mut(&path) {
                        file.dirty.remove(server);
                        file.compiles.retain(|(s, _), _| s != server);
                        if file.dirty.is_empty() && file.compiles.is_empty() {
                            files.remove(&path);
                        }
                    }
                    self.editors.borrow_mut().remove(&path);
                    path
                },
            }
        };
        self.lang_editor_refresh(&path);
        self.lang_notify(&path);
        return;
    }

    fn lang_built(&self) -> Vec<String> {
        return self.roots.borrow().union(&self.marked.borrow()).cloned().collect();
    }

    fn lang_editor_refresh(self: &Rc<Self>, path: &str) {
        if !self.marked.borrow().contains(path) {
            self.editors.borrow_mut().remove(path);
            return;
        }
        let Some(export) = self.lang_export(path) else {
            return;
        };
        if export.type_name.as_deref() != Some("editor") {
            self.editors.borrow_mut().remove(path);
            return;
        }
        if self.editors.borrow().get(path).is_some_and(|(ended_ms, _)| *ended_ms == export.ended_ms) {
            return;
        }
        if self.fetching.borrow().get(path) == Some(&export.ended_ms) {
            return;
        }
        self.fetching.borrow_mut().insert(path.to_string(), export.ended_ms);
        wasm_bindgen_futures::spawn_local({
            let lang = self.clone();
            let path = path.to_string();
            async move {
                let response = lang.client.client_send(ReqLangEditorMeta {
                    import_state: export.import_state,
                    server: export.server,
                    source: export.source,
                }).await;
                if lang.fetching.borrow().get(&path) != Some(&export.ended_ms) {
                    return;
                }
                lang.fetching.borrow_mut().remove(&path);
                match response {
                    Ok(meta) => {
                        lang.editors.borrow_mut().insert(path.clone(), (export.ended_ms, meta));
                    },
                    Err(e) => {
                        web_sys::console::error_1(
                            &wasm_bindgen::JsValue::from_str(&format!("Reading the editor {}: {}", path, e)),
                        );
                        lang.editors.borrow_mut().remove(&path);
                    },
                }
                lang.lang_notify(&path);
            }
        });
        return;
    }

    pub fn lang_marks_set(self: &Rc<Self>, marks: Marks) {
        let previous = self.lang_built().into_iter().collect::<BTreeSet<_>>();
        let changed = {
            let roots = marks.roots.into_iter().collect::<BTreeSet<_>>();
            let marked = marks.editors.into_iter().collect::<BTreeSet<_>>();
            let mut changed = BTreeSet::new();
            changed.extend(self.roots.borrow().symmetric_difference(&roots).cloned());
            changed.extend(self.marked.borrow().symmetric_difference(&marked).cloned());
            *self.roots.borrow_mut() = roots;
            *self.marked.borrow_mut() = marked;
            changed
        };
        let next = self.lang_built().into_iter().collect::<BTreeSet<_>>();
        for path in &changed {
            if !self.marked.borrow().contains(path) {
                self.editors.borrow_mut().remove(path);
            }
            if next.contains(path) && !previous.contains(path) {
                self.lang_load(path.clone());
            }
            self.lang_editor_refresh(path);
            self.lang_notify(path);
        }
        return;
    }

    pub fn lang_is_root(&self, path: &str) -> bool {
        return self.roots.borrow().contains(path);
    }

    pub fn lang_is_marked(&self, path: &str) -> bool {
        return self.marked.borrow().contains(path);
    }

    pub fn lang_editor(&self, root: &str) -> Option<LangEditor> {
        return self.editors.borrow().get(root).map(|(_, meta)| LangEditor {
            meta: meta.clone(),
            root: root.to_string(),
        });
    }

    pub fn lang_status(&self, server: &str, running: bool) {
        self.servers.borrow_mut().insert(server.to_string(), running);
        return;
    }

    pub fn lang_running(&self) -> bool {
        return self.servers.borrow().values().any(|r| *r);
    }

    pub fn lang_path_relevant(path: &str) -> bool {
        return Path::new(path).extension().is_some();
    }

    pub fn lang_load(self: &Rc<Self>, path: String) {
        wasm_bindgen_futures::spawn_local({
            let lang = self.clone();
            async move {
                let Ok(resp) = lang.client.client_send(ReqLangFileState { path: path.clone() }).await else {
                    return;
                };
                {
                    let mut files = lang.files.borrow_mut();
                    let file = files.entry(path.clone()).or_default();
                    for server in resp.servers {
                        lang.servers.borrow_mut().insert(server.server.clone(), server.running);
                        file.compiles.retain(|(s, _), _| *s != server.server);
                        file.dirty.remove(&server.server);
                        let Some(state) = server.state else {
                            continue;
                        };
                        if state.dirty {
                            file.dirty.insert(server.server.clone());
                        }
                        for compiled in state.compiles {
                            file.compiles.insert((server.server.clone(), compiled.import_state), compiled);
                        }
                    }
                }
                lang.lang_editor_refresh(&path);
                lang.lang_notify(&path);
            }
        });
        return;
    }

    pub fn lang_file(&self, path: &str) -> Option<LangFile> {
        return self.files.borrow().get(path).cloned();
    }

    pub fn lang_export(&self, path: &str) -> Option<LangExport> {
        let files = self.files.borrow();
        let file = files.get(path)?;
        for ((server, import_state), compiled) in &file.compiles {
            let Some(export) = &compiled.export else {
                continue;
            };
            return Some(LangExport {
                ended_ms: compiled.ended_ms,
                import_state: *import_state,
                server: server.clone(),
                source: compiled.source.clone(),
                type_name: export.type_name.clone(),
                type_source: export.type_source.clone(),
            });
        }
        return None;
    }

    fn lang_editors(&self) -> Vec<LangEditor> {
        let mut out = self.editors.borrow().iter().map(|(root, (_, meta))| LangEditor {
            meta: meta.clone(),
            root: root.clone(),
        }).collect::<Vec<_>>();
        out.sort_by(|a, b| (&a.meta.name, &a.root).cmp(&(&b.meta.name, &b.root)));
        return out;
    }

    pub fn lang_editors_input(&self, path: &str) -> Vec<LangEditor> {
        let Some(ext) = lang_ext(path) else {
            return vec![];
        };
        let mut out = self.lang_editors().into_iter().filter(|e| e.meta.input.contains(&ext)).collect::<Vec<_>>();
        if let Some(default) = self.defaults.input.get(&ext) {
            if let Some(index) = out.iter().position(|e| e.root == *default) {
                out[..index + 1].rotate_right(1);
            }
        }
        return out;
    }

    pub fn lang_editor_input_default(&self, path: &str) -> Option<LangEditor> {
        let ext = lang_ext(path)?;
        let root = self.defaults.input.get(&ext)?;
        return self.lang_editor(root).filter(|e| e.meta.input.contains(&ext));
    }

    pub fn lang_editors_output(&self, export: &LangExport) -> Vec<LangEditorOutput> {
        let Some(type_name) = &export.type_name else {
            return vec![];
        };
        let type_source = export.type_source.as_ref().map(|s| lang_source_key(s).to_string());
        let mut out = vec![];
        if type_name == "editor" {
            out.push(LangEditorOutput::Unique);
        }
        for editor in self.lang_editors() {
            let matched = editor.meta.output.iter().any(|o| {
                return o.name == *type_name && o.source.as_ref().is_none_or(|s| Some(s) == type_source.as_ref());
            });
            if matched {
                out.push(LangEditorOutput::Shared(editor));
            }
        }
        if let Some(default) = self.defaults.output.get(type_name) {
            if let Some(index) = out.iter().position(|e| match e {
                LangEditorOutput::Shared(editor) => editor.root == *default,
                LangEditorOutput::Unique => false,
            }) {
                out[..index + 1].rotate_right(1);
            }
        }
        return out;
    }

    pub fn lang_errors(&self, path: &str) -> Vec<CompileError> {
        let mut out = vec![];
        for file in self.files.borrow().values() {
            for compiled in file.compiles.values() {
                for error in &compiled.errors {
                    if lang_source_key(&error.location.source) == path {
                        out.push(error.clone());
                    }
                }
            }
        }
        return out;
    }
}
