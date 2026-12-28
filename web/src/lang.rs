use {
    crate::{
        client::Client,
        panels::menu::MenuRow,
    },
    merman_api::{
        EditorDefaults,
        LangServerProject,
        Plugin,
        PluginEditor,
        PluginKind,
        ReqLangFileState,
    },
    merman_langserver::{
        Announce,
        CompileError,
        Compiled,
        Project,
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

pub const EXPORTER_DIR_HTML: &str = "dir_html";

pub struct Lang {
    pub changed: RefCell<Option<Rc<dyn Fn(&str)>>>,
    pub client: Client,
    defaults: EditorDefaults,
    files: RefCell<HashMap<String, LangFile>>,
    plugins: RefCell<Vec<Plugin>>,
    pub plugins_changed: RefCell<Option<Rc<dyn Fn()>>>,
    projects: RefCell<BTreeMap<String, LangProject>>,
    servers: RefCell<BTreeMap<String, bool>>,
}

impl Lang {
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
                    path
                },
                Announce::Project(project) => {
                    drop(files);
                    self.lang_project_set(server, project);
                    return;
                },
            }
        };
        self.lang_notify(&path);
        return;
    }

    pub fn lang_editor(&self, id: &str) -> Option<LangEditor> {
        return self.lang_editors().into_iter().find(|e| e.id == id);
    }

    pub fn lang_editor_input_default(&self, path: &str) -> Option<LangEditor> {
        let ext = lang_ext(path)?;
        let id = self.defaults.input.get(&ext)?;
        return self.lang_editor(id).filter(|e| e.meta.input.contains(&ext));
    }

    fn lang_editors(&self) -> Vec<LangEditor> {
        let mut out = self.plugins.borrow().iter().filter(|p| p.enabled).map(|p| match &p.kind {
            PluginKind::Editor(meta) => LangEditor {
                id: p.id.clone(),
                meta: meta.clone(),
                version: p.version,
            },
        }).collect::<Vec<_>>();
        out.sort_by(|a, b| (&a.meta.name, &a.id).cmp(&(&b.meta.name, &b.id)));
        return out;
    }

    pub fn lang_editors_input(&self, path: &str) -> Vec<LangEditor> {
        let Some(ext) = lang_ext(path) else {
            return vec![];
        };
        let mut out = self.lang_editors().into_iter().filter(|e| e.meta.input.contains(&ext)).collect::<Vec<_>>();
        if let Some(default) = self.defaults.input.get(&ext) {
            if let Some(index) = out.iter().position(|e| e.id == *default) {
                out[..index + 1].rotate_right(1);
            }
        }
        return out;
    }

    pub fn lang_editors_output(&self, export: &LangExport) -> Vec<LangEditorOutput> {
        let mut out = vec![];
        if export.exporter == EXPORTER_DIR_HTML {
            out.push(LangEditorOutput::Webpage);
        }
        let Some(type_name) = &export.type_name else {
            return out;
        };
        let type_source = export.type_source.as_ref().map(|s| lang_source_key(s).to_string());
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
                LangEditorOutput::Shared(editor) => editor.id == *default,
                LangEditorOutput::Unique | LangEditorOutput::Webpage => false,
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
                exporter: export.exporter.clone(),
                server: server.clone(),
                source: compiled.source.clone(),
                type_name: export.type_name.clone(),
                type_source: export.type_source.clone(),
            });
        }
        return None;
    }

    pub fn lang_file(&self, path: &str) -> Option<LangFile> {
        return self.files.borrow().get(path).cloned();
    }

    pub fn lang_is_root(&self, path: &str) -> bool {
        return self
            .projects
            .borrow()
            .values()
            .any(|p| p.project.as_ref().is_some_and(|state| state.roots.contains(path)));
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

    pub fn lang_new(
        client: Client,
        projects: Vec<LangServerProject>,
        plugins: Vec<Plugin>,
        defaults: EditorDefaults,
    ) -> Rc<Lang> {
        let lang = Rc::new(Lang {
            client: client,
            changed: RefCell::new(None),
            defaults: defaults,
            files: RefCell::new(HashMap::new()),
            plugins: RefCell::new(plugins),
            plugins_changed: RefCell::new(None),
            projects: RefCell::new(BTreeMap::new()),
            servers: RefCell::new(BTreeMap::new()),
        });
        for project in projects {
            lang.projects.borrow_mut().insert(project.server.clone(), LangProject {
                extensions: project.extensions,
                project: None,
            });
            if let Some(announced) = project.project {
                lang.lang_project_set(&project.server, announced);
            }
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

    pub fn lang_path_relevant(path: &str) -> bool {
        return Path::new(path).extension().is_some();
    }

    pub fn lang_plugins(&self) -> Vec<Plugin> {
        return self.plugins.borrow().clone();
    }

    pub fn lang_plugins_set(&self, plugins: Vec<Plugin>) {
        *self.plugins.borrow_mut() = plugins;
        let changed = self.plugins_changed.borrow().clone();
        if let Some(changed) = changed {
            changed();
        }
        return;
    }

    fn lang_project_set(self: &Rc<Self>, server: &str, project: Project) {
        let next = LangProjectState {
            modules: project.modules.into_iter().collect(),
            roots: project.roots.into_iter().collect(),
        };
        let (changed, added) = {
            let mut projects = self.projects.borrow_mut();
            let Some(entry) = projects.get_mut(server) else {
                return;
            };
            let empty = LangProjectState {
                modules: BTreeSet::new(),
                roots: BTreeSet::new(),
            };
            let previous = entry.project.as_ref().unwrap_or(&empty);
            let mut changed = BTreeSet::new();
            changed.extend(previous.roots.symmetric_difference(&next.roots).cloned());
            changed.extend(previous.modules.symmetric_difference(&next.modules).cloned());
            let added = next.roots.difference(&previous.roots).cloned().collect::<Vec<_>>();
            entry.project = Some(next);
            (changed, added)
        };
        for path in added {
            self.lang_load(path);
        }
        for path in changed {
            self.lang_notify(&path);
        }
        return;
    }

    pub fn lang_reachable(&self, path: &str) -> bool {
        let Some(ext) = lang_ext(path) else {
            return true;
        };
        let mut claimed = false;
        for project in self.projects.borrow().values() {
            if !project.extensions.contains(&ext) {
                continue;
            }
            let Some(state) = &project.project else {
                return true;
            };
            if state.modules.contains(path) {
                return true;
            }
            claimed = true;
        }
        return !claimed;
    }

    pub fn lang_running(&self) -> bool {
        return self.servers.borrow().values().any(|r| *r);
    }

    pub fn lang_status(&self, server: &str, running: bool) {
        self.servers.borrow_mut().insert(server.to_string(), running);
        if !running {
            if let Some(project) = self.projects.borrow_mut().get_mut(server) {
                project.project = None;
            }
        }
        return;
    }
}

fn lang_ext(path: &str) -> Option<String> {
    return Path::new(path).extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase());
}

pub fn lang_plugin_row(plugin: &Plugin) -> MenuRow {
    let text = match &plugin.kind {
        PluginKind::Editor(editor) => editor.name.clone(),
    };
    return MenuRow {
        faded: !plugin.enabled,
        icon: None,
        target: None,
        text: text,
    };
}

pub fn lang_source_key(source: &Source) -> &str {
    match source {
        Source::Local(local) => return &local.path,
        Source::Remote(remote) => return &remote.spec,
    }
}

#[derive(Clone)]
pub struct LangEditor {
    pub id: String,
    pub meta: PluginEditor,
    pub version: i64,
}

#[derive(Clone)]
pub enum LangEditorOutput {
    Shared(LangEditor),
    Unique,
    Webpage,
}

#[derive(Clone)]
pub struct LangExport {
    pub ended_ms: i64,
    pub exporter: String,
    pub import_state: i64,
    pub server: String,
    pub source: Source,
    pub type_name: Option<String>,
    pub type_source: Option<Source>,
}

#[derive(Default, Clone)]
pub struct LangFile {
    pub compiles: BTreeMap<(String, i64), Compiled>,
    pub dirty: HashSet<String>,
}

struct LangProject {
    extensions: Vec<String>,
    project: Option<LangProjectState>,
}

struct LangProjectState {
    modules: BTreeSet<String>,
    roots: BTreeSet<String>,
}
