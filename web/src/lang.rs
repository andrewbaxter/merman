use {
    crate::client::Client,
    merman_api::{
        EditorDefaults,
        EditorInfo,
        ReqLangFileState,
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
pub enum LangEditorOutput {
    Shared(EditorInfo),
    Unique,
}

pub struct Lang {
    pub changed: RefCell<Option<Rc<dyn Fn(&str)>>>,
    pub client: Client,
    defaults: EditorDefaults,
    pub editors: Vec<EditorInfo>,
    files: RefCell<HashMap<String, LangFile>>,
    servers: RefCell<BTreeMap<String, bool>>,
}

pub fn lang_source_key(source: &Source) -> &str {
    match source {
        Source::Local { path } => return path,
        Source::Remote { spec } => return spec,
    }
}

impl Lang {
    pub fn lang_new(client: Client, editors: Vec<EditorInfo>, defaults: EditorDefaults) -> Rc<Lang> {
        let lang = Rc::new(Lang {
            client: client,
            changed: RefCell::new(None),
            defaults: defaults,
            editors: editors,
            files: RefCell::new(HashMap::new()),
            servers: RefCell::new(BTreeMap::new()),
        });
        for editor in &lang.editors {
            lang.lang_load(editor.root.clone());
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

    pub fn lang_announce(&self, server: &str, announce: Announce) {
        let path = {
            let mut files = self.files.borrow_mut();
            match announce {
                Announce::Dirty { path } => {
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
                Announce::Settled { path } => {
                    files.entry(path.clone()).or_default().dirty.remove(server);
                    path
                },
                Announce::Removed { path } => {
                    if let Some(file) = files.get_mut(&path) {
                        file.dirty.remove(server);
                        file.compiles.retain(|(s, _), _| s != server);
                        if file.dirty.is_empty() && file.compiles.is_empty() {
                            files.remove(&path);
                        }
                    }
                    path
                },
            }
        };
        self.lang_notify(&path);
        return;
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

    pub fn lang_editors_input(&self, path: &str) -> Vec<EditorInfo> {
        let Some(ext) = Path::new(path).extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()) else {
            return vec![];
        };
        let mut out = self.editors.iter().filter(|e| e.input.contains(&ext)).cloned().collect::<Vec<_>>();
        if let Some(default) = self.defaults.input.get(&ext) {
            if let Some(index) = out.iter().position(|e| e.root == *default) {
                out[..index + 1].rotate_right(1);
            }
        }
        return out;
    }

    pub fn lang_editor_input_default(&self, path: &str) -> Option<EditorInfo> {
        let ext = Path::new(path).extension()?.to_str()?.to_lowercase();
        let root = self.defaults.input.get(&ext)?;
        return self.editors.iter().find(|e| e.root == *root).cloned();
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
        for editor in &self.editors {
            let matched = editor.output.iter().any(|o| {
                return o.name == *type_name && o.source.as_ref().is_none_or(|s| Some(s) == type_source.as_ref());
            });
            if matched {
                out.push(LangEditorOutput::Shared(editor.clone()));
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
