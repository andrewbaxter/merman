use {
    crate::{
        history::History,
        langserver::{
            LangNote,
            LangServers,
            langserver_export_list,
            langserver_export_text,
            langserver_log,
            langservers_observe,
        },
    },
    merman_api::{
        EditorOutput,
        Plugin,
        PluginEditor,
        PluginKind,
    },
    merman_langserver::{
        Announce,
        Source,
    },
    std::{
        collections::BTreeMap,
        path::{
            Path,
            PathBuf,
        },
        sync::{
            Arc,
            Mutex,
        },
    },
    tokio::sync::broadcast,
};

#[derive(Clone)]
struct PluginCandidate {
    ended_ms: i64,
    source: Source,
    type_: PluginType,
}

#[derive(Clone)]
pub struct PluginFound {
    pub ended_ms: i64,
    pub kind: PluginKind,
    pub server: String,
    pub source: Source,
}

pub struct Plugins {
    dir: PathBuf,
    history: Arc<History>,
    pub langservers: Arc<LangServers>,
    state: Mutex<PluginsState>,
    pub tx: broadcast::Sender<Vec<Plugin>>,
}

impl Plugins {
    pub fn plugins_found(&self, id: &str) -> Option<PluginFound> {
        return self.state.lock().unwrap().found.get(id).cloned();
    }

    fn plugins_key(&self, id: &str) -> String {
        return self.dir.join(id).to_string_lossy().into_owned();
    }

    pub fn plugins_list(&self) -> Result<Vec<Plugin>, loga::Error> {
        let enabled = self.history.history_plugins_enabled()?;
        return Ok(self.state.lock().unwrap().found.iter().map(|(id, found)| Plugin {
            enabled: enabled.contains(&self.plugins_key(id)),
            id: id.clone(),
            kind: found.kind.clone(),
            version: found.ended_ms,
        }).collect());
    }

    fn plugins_publish(&self) {
        match self.plugins_list() {
            Ok(plugins) => _ = self.tx.send(plugins),
            Err(e) => {
                for name in self.langservers.servers.keys() {
                    langserver_log(&self.langservers, name, &format!("merman: {}", e));
                }
            },
        }
        return;
    }

    pub fn plugins_set(&self, id: &str, enabled: bool) -> Result<(), loga::Error> {
        if !self.state.lock().unwrap().found.contains_key(id) {
            return Err(loga::err_with("There's no such plugin", loga::ea!(plugin = id)));
        }
        self.history.history_plugin_set(&self.plugins_key(id), enabled)?;
        self.plugins_publish();
        return Ok(());
    }
}

pub fn plugins_new(dir: PathBuf, history: Arc<History>, langservers: Arc<LangServers>) -> Arc<Plugins> {
    let mut notes = langservers_observe(&langservers);
    let plugins = Arc::new(Plugins {
        dir: dir,
        history: history,
        langservers: langservers,
        state: Mutex::new(PluginsState::default()),
        tx: broadcast::channel(16).0,
    });
    tokio::spawn({
        let plugins = Arc::downgrade(&plugins);
        async move {
            while let Some(note) = notes.recv().await {
                let Some(plugins) = plugins.upgrade() else {
                    return;
                };
                let server = match note {
                    LangNote::Announce(note) => {
                        let reconcile = match note.announce {
                            Announce::Compiled(compiled) => 'candidate: {
                                let Source::Local(local) = &compiled.source else {
                                    break 'candidate false;
                                };
                                if compiled.import_state != 0 {
                                    break 'candidate false;
                                }
                                let mut state = plugins.state.lock().unwrap();
                                let candidates = state.candidates.entry(note.server.clone()).or_default();
                                let type_ = match compiled.export.as_ref().and_then(|e| e.type_name.as_deref()) {
                                    Some("editor") => PluginType::Editor,
                                    _ => break 'candidate candidates.remove(&local.path).is_some(),
                                };
                                candidates.insert(local.path.clone(), PluginCandidate {
                                    ended_ms: compiled.ended_ms,
                                    source: compiled.source.clone(),
                                    type_: type_,
                                });
                                true
                            },
                            Announce::Removed(removed) => {
                                if let Some(candidates) =
                                    plugins.state.lock().unwrap().candidates.get_mut(&note.server) {
                                    candidates.remove(&removed.path);
                                }
                                true
                            },
                            Announce::Project(_) => true,
                            Announce::Settled(_) | Announce::Dirty(_) => false,
                        };
                        if !reconcile {
                            continue;
                        }
                        note.server
                    },
                    LangNote::Stopped(server) => {
                        let changed = {
                            let mut state = plugins.state.lock().unwrap();
                            state.candidates.remove(&server);
                            let before = state.found.len();
                            state.found.retain(|_, found| found.server != server);
                            state.found.len() != before
                        };
                        if changed {
                            plugins.plugins_publish();
                        }
                        continue;
                    },
                };
                let server: &str = &server;
                let ls: &LangServers = &plugins.langservers;
                let roots = ls.projects.lock().unwrap().get(server).map(|p| p.roots.clone()).unwrap_or_default();
                let wanted = {
                    let state = plugins.state.lock().unwrap();
                    let mut wanted = vec![];
                    if let Some(candidates) = state.candidates.get(server) {
                        for root in &roots {
                            let Some(candidate) = candidates.get(root) else {
                                continue;
                            };
                            let Ok(id) = Path::new(root).strip_prefix(&plugins.dir) else {
                                continue;
                            };
                            wanted.push((id.to_string_lossy().into_owned(), candidate.clone()));
                        }
                    }
                    wanted
                };
                let mut changed = false;
                let mut kept = vec![];
                for (id, candidate) in wanted {
                    let current = plugins.state.lock().unwrap().found.get(&id).cloned();
                    if current.as_ref().is_some_and(|f| f.server == server && f.ended_ms == candidate.ended_ms) {
                        kept.push(id);
                        continue;
                    }
                    let source = &candidate.source;
                    let kind: Result<PluginKind, loga::Error> = async {
                        match candidate.type_ {
                            PluginType::Editor => {
                                let name =
                                    langserver_export_text(ls, server, source, 0, vec!["name".to_string()]).await?;
                                let mut input = vec![];
                                for index in langserver_export_list(
                                    ls,
                                    server,
                                    source,
                                    0,
                                    vec!["input".to_string()],
                                ).await? {
                                    input.push(
                                        langserver_export_text(
                                            ls,
                                            server,
                                            source,
                                            0,
                                            vec!["input".to_string(), index],
                                        )
                                            .await?
                                            .to_lowercase(),
                                    );
                                }
                                let mut output = vec![];
                                for index in langserver_export_list(
                                    ls,
                                    server,
                                    source,
                                    0,
                                    vec!["output".to_string()],
                                ).await? {
                                    let name =
                                        langserver_export_text(
                                            ls,
                                            server,
                                            source,
                                            0,
                                            vec!["output".to_string(), index.clone(), "name".to_string()],
                                        ).await?;
                                    let source_parts =
                                        langserver_export_list(
                                            ls,
                                            server,
                                            source,
                                            0,
                                            vec!["output".to_string(), index.clone(), "source".to_string()],
                                        ).await?;
                                    let type_source = if source_parts.is_empty() {
                                        None
                                    } else {
                                        Some(
                                            langserver_export_text(
                                                ls,
                                                server,
                                                source,
                                                0,
                                                vec![
                                                    "output".to_string(),
                                                    index,
                                                    "source".to_string(),
                                                    "some".to_string(),
                                                ],
                                            ).await?,
                                        )
                                    };
                                    output.push(EditorOutput {
                                        name: name,
                                        source: type_source,
                                    });
                                }
                                return Ok(PluginKind::Editor(PluginEditor {
                                    input: input,
                                    name: name,
                                    output: output,
                                }));
                            },
                        }
                    }.await;
                    match kind {
                        Ok(kind) => {
                            plugins.state.lock().unwrap().found.insert(id.clone(), PluginFound {
                                ended_ms: candidate.ended_ms,
                                kind: kind,
                                server: server.to_string(),
                                source: candidate.source,
                            });
                            kept.push(id);
                        },
                        Err(e) => {
                            langserver_log(
                                ls,
                                server,
                                &format!("merman: reading the declaration of plugin {}: {}", id, e),
                            );
                        },
                    }
                    changed = true;
                }
                let changed = {
                    let mut state = plugins.state.lock().unwrap();
                    let before = state.found.len();
                    state.found.retain(|id, found| found.server != server || kept.contains(id));
                    changed || state.found.len() != before
                };
                if changed {
                    plugins.plugins_publish();
                }
            }
        }
    });
    return plugins;
}

#[derive(Default)]
struct PluginsState {
    candidates: BTreeMap<String, BTreeMap<String, PluginCandidate>>,
    found: BTreeMap<String, PluginFound>,
}

#[derive(Clone, Copy)]
enum PluginType {
    Editor,
}
