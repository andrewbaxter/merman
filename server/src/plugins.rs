use {
    crate::langserver::{
        LangNote,
        LangServers,
        langserver_export_list,
        langserver_export_text,
        langserver_log,
        langservers_observe,
    },
    merman_api::{
        Plugin,
        PluginEnabled,
        PluginHook,
        PluginHookInput,
        PluginHookNode,
        PluginHookOutput,
        PluginTypeMatch,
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

pub trait PluginSettings: Send + Sync {
    fn plugin_settings_base_set(&self, id: &str, enabled: bool) -> Result<(), loga::Error>;
    fn plugin_settings_enabled(&self, id: &str) -> PluginEnabled;
}

#[derive(Clone)]
struct PluginCandidate {
    ended_ms: i64,
    source: Source,
}

#[derive(Clone)]
pub struct PluginFound {
    pub ended_ms: i64,
    pub hooks: Vec<PluginHook>,
    pub name: String,
    pub server: String,
    pub source: Source,
}

pub struct Plugins {
    dir: PathBuf,
    pub langservers: Arc<LangServers>,
    settings: Box<dyn PluginSettings>,
    state: Mutex<PluginsState>,
    pub tx: broadcast::Sender<Vec<Plugin>>,
}

impl Plugins {
    pub fn plugins_found(&self, id: &str) -> Option<PluginFound> {
        return self.state.lock().unwrap().found.get(id).cloned();
    }

    pub fn plugins_list(&self) -> Vec<Plugin> {
        return self.state.lock().unwrap().found.iter().map(|(id, found)| Plugin {
            enabled: self.settings.plugin_settings_enabled(id),
            id: id.clone(),
            hooks: found.hooks.clone(),
            name: found.name.clone(),
            version: found.ended_ms,
        }).collect();
    }

    pub fn plugins_publish(&self) {
        _ = self.tx.send(self.plugins_list());
        return;
    }

    pub fn plugins_set(&self, id: &str, enabled: bool) -> Result<(), loga::Error> {
        if !self.state.lock().unwrap().found.contains_key(id) {
            return Err(loga::err_with("There's no such plugin", loga::ea!(plugin = id)));
        }
        self.settings.plugin_settings_base_set(id, enabled)?;
        self.plugins_publish();
        return Ok(());
    }
}

pub fn plugins_new(dir: PathBuf, langservers: Arc<LangServers>, settings: Box<dyn PluginSettings>) -> Arc<Plugins> {
    let mut notes = langservers_observe(&langservers);
    let plugins = Arc::new(Plugins {
        dir: dir,
        settings: settings,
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
                                if compiled.export.as_ref().and_then(|e| e.type_name.as_deref()) !=
                                    Some("merman_plugin") {
                                    break 'candidate candidates.remove(&local.path).is_some();
                                }
                                candidates.insert(local.path.clone(), PluginCandidate {
                                    ended_ms: compiled.ended_ms,
                                    source: compiled.source.clone(),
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
                    let declared: Result<(String, Vec<PluginHook>), loga::Error> = async {
                        let name =
                            langserver_export_text(
                                ls,
                                server,
                                source,
                                0,
                                vec!["editor".to_string(), "name".to_string()],
                            ).await?;
                        let mut hooks = vec![];
                        for index in langserver_export_list(ls, server, source, 0, vec!["hooks".to_string()]).await? {
                            let hook = vec!["hooks".to_string(), index.clone()];
                            for tag in langserver_export_list(ls, server, source, 0, hook.clone()).await? {
                                async fn plugin_types(
                                    ls: &LangServers,
                                    server: &str,
                                    source: &Source,
                                    path: Vec<String>,
                                ) -> Result<Vec<PluginTypeMatch>, loga::Error> {
                                    let mut types = vec![];
                                    for index in langserver_export_list(ls, server, source, 0, path.clone()).await? {
                                        let at = |rest: &[&str]| {
                                            let mut out = path.clone();
                                            out.push(index.clone());
                                            out.extend(rest.iter().map(|s| s.to_string()));
                                            return out;
                                        };
                                        let name =
                                            langserver_export_text(ls, server, source, 0, at(&["name"])).await?;
                                        let type_source =
                                            if langserver_export_list(ls, server, source, 0, at(&["source"]))
                                                .await?
                                                .is_empty() {
                                                None
                                            } else {
                                                let relative =
                                                    langserver_export_text(
                                                        ls,
                                                        server,
                                                        source,
                                                        0,
                                                        at(&["source", "some"]),
                                                    ).await?;
                                                let Source::Local(local) = source else {
                                                    return Err(
                                                        loga::err(
                                                            "A plugin built from a remote source can't name a local type source",
                                                        ),
                                                    );
                                                };
                                                let mut resolved = PathBuf::new();
                                                for part in Path::new(&local.path)
                                                    .parent()
                                                    .unwrap()
                                                    .join(&relative)
                                                    .components() {
                                                    match part {
                                                        std::path::Component::ParentDir => {
                                                            resolved.pop();
                                                        },
                                                        std::path::Component::CurDir => { },
                                                        part => resolved.push(part),
                                                    }
                                                }
                                                Some(resolved.to_string_lossy().into_owned())
                                            };
                                        types.push(PluginTypeMatch {
                                            name: name,
                                            source: type_source,
                                        });
                                    }
                                    return Ok(types);
                                }

                                let mut at = hook.clone();
                                at.push(tag.clone());
                                match tag.as_str() {
                                    "input" => {
                                        at.push("extensions".to_string());
                                        let mut extensions = vec![];
                                        for ext in langserver_export_list(ls, server, source, 0, at.clone()).await? {
                                            let mut ext_at = at.clone();
                                            ext_at.push(ext);
                                            extensions.push(
                                                langserver_export_text(ls, server, source, 0, ext_at)
                                                    .await?
                                                    .to_lowercase(),
                                            );
                                        }
                                        hooks.push(PluginHook::Input(PluginHookInput { extensions: extensions }));
                                    },
                                    "output" => {
                                        at.push("types".to_string());
                                        hooks.push(
                                            PluginHook::Output(
                                                PluginHookOutput {
                                                    types: plugin_types(ls, server, source, at).await?,
                                                },
                                            ),
                                        );
                                    },
                                    "node" => {
                                        at.push("types".to_string());
                                        hooks.push(
                                            PluginHook::Node(
                                                PluginHookNode { types: plugin_types(ls, server, source, at).await? },
                                            ),
                                        );
                                    },
                                    tag => return Err(
                                        loga::err_with(
                                            "The plugin has a hook merman doesn't know",
                                            loga::ea!(hook = tag),
                                        ),
                                    ),
                                }
                            }
                        }
                        return Ok((name, hooks));
                    }.await;
                    match declared {
                        Ok((name, hooks)) => {
                            plugins.state.lock().unwrap().found.insert(id.clone(), PluginFound {
                                ended_ms: candidate.ended_ms,
                                hooks: hooks,
                                name: name,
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
