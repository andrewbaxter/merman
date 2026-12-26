use {
    base64::Engine,
    crate::{
        ai,
        display,
        events,
        history::{
            dbm,
            self,
        },
        langserver::{
            LangServers,
            self,
        },
        locks,
        plugins::{
            Plugins,
            self,
        },
    },
    futures::{
        SinkExt,
        StreamExt,
    },
    good_ormning::sqlite::{
        good_query,
        good_query_opt,
    },
    http::{
        Response,
        header::CONTENT_TYPE,
    },
    http_body_util::BodyExt,
    htwrap::htserve::responses::{
        Body,
        body_full,
        response_400,
    },
    hyper::{
        Request,
        body::Incoming,
    },
    hyper_tungstenite::tungstenite::Message,
    loga::{
        ErrContext,
        ResultContext,
        ea,
    },
    merman_api::{
        AiMessage,
        AiRole,
        AiSessionInfo,
        AiStatus,
        EditorDefaults,
        ExportOpen,
        LangServerFileState,
        LangServerFlush,
        LangServerProject,
        LangServerTools,
        ListEntry,
        RespAiClear,
        RespAiHistory,
        RespAiResume,
        RespAiSend,
        RespAiSessions,
        RespDocEdit,
        RespDocOpen,
        RespDocStep,
        RespDocSync,
        RespDocWrite,
        RespEdit,
        RespFileRead,
        RespFileWrite,
        RespFlush,
        RespHistoryStep,
        RespLangExportOpen,
        RespLangExportRead,
        RespLangFileState,
        RespLangFlush,
        RespLangSourceRead,
        RespLangTool,
        RespLangTools,
        RespList,
        RespLocationSet,
        RespLockAcquire,
        RespLockRelease,
        RespOpen,
        RespPluginList,
        RespPluginSet,
        RespRedo,
        RespStart,
        RespSync,
        RespUndo,
        WsClient,
        WsServer,
        WsServerEvent,
        api::{
            Req,
            ServerReq,
            ServerResp,
        },
    },
    merman_core::{
        batch::{
            BatchEdit,
            batch_apply,
        },
        patch::{
            Patch,
            PatchSet,
            SetTarget,
        },
        spec::{
            SpecCompression,
            SpecSyntax,
        },
        syntax::Syntax,
    },
    merman_files::{
        config,
        syntax_load,
    },
    notify::{
        EventKind,
        RecursiveMode,
        Watcher,
    },
    std::{
        path::{
            Path,
            PathBuf,
        },
        sync::Arc,
    },
    tokio::{
        io::AsyncWriteExt,
        sync::broadcast,
    },
};

struct ExportKey {
    import_state: i64,
    langservers: Arc<LangServers>,
    server: String,
    source: merman_langserver::Source,
}

#[derive(Default)]
struct Exports {
    by_id: std::collections::HashMap<u64, ExportKey>,
    next: u64,
}

pub struct Workspace {
    _watcher: notify::RecommendedWatcher,
    pub ai: Arc<ai::Ai>,
    pub config: Arc<config::Config>,
    pub dir: PathBuf,
    editor_defaults: EditorDefaults,
    pub events: Arc<events::Events>,
    exports: std::sync::Mutex<Exports>,
    file: Option<PathBuf>,
    pub history: Arc<history::History>,
    keys: String,
    pub langservers: Arc<langserver::LangServers>,
    locations: foyer::HybridCache<String, String>,
    pub locks: Arc<locks::Locks>,
    pub plugins: Arc<Plugins>,
    theme: String,
}

impl Workspace {
    fn compression_for(&self, path: &Path) -> Result<SpecCompression, loga::Error> {
        return Ok(syntax_load(&self.config, path)?.1);
    }

    fn dir_contains(&self, path: &Path) -> Result<PathBuf, loga::Error> {
        let path = std::fs::canonicalize(path).context_with("Error resolving path", ea!(path = path.display()))?;
        if !path.starts_with(&self.dir) {
            return Err(
                loga::err_with(
                    "The path is outside the directory the editor was started in",
                    ea!(path = path.display(), dir = self.dir.display()),
                ),
            );
        }
        return Ok(path);
    }

    fn doc_path(&self, path: &str) -> Result<PathBuf, loga::Error> {
        let path = self.dir.join(path);
        let parent = self.dir_contains(path.parent().context("The path has no parent directory")?)?;
        return Ok(parent.join(path.file_name().context("The path has no file name")?));
    }

    fn edit_apply(
        &self,
        path: &Path,
        revision: Option<u64>,
        new_level: bool,
        patches: Vec<merman_core::patch::Patch>,
        select_before: Option<String>,
        select_after: Option<String>,
    ) -> Result<Option<u64>, loga::Error> {
        let history = &self.history;
        let mut db = history.db.lock().unwrap();
        let mut files = history.files.lock().unwrap();
        let state = history.history_state(&mut db, &mut files, path, || self.compression_for(path))?;
        if revision.is_some_and(|r| state.revision != r) {
            return Ok(None);
        }
        let mut steps =
            history::apply_all(
                &mut state.value,
                &patches,
            ).map_err(|e| loga::err_with(e, ea!(path = path.display())))?;
        let top = if !new_level && state.mergeable && state.position > 0 {
            good_query_opt!(
                dbm,
                "select rowid, steps from level where file = ${i64 = state.id} and seq = ${i64 = state.position - 1}";
                &mut *db
            ).map_err(|e| loga::err(e.to_string()))?
        } else {
            None
        };
        match top {
            Some(top) => {
                let mut merged: Vec<(merman_core::patch::Patch, merman_core::patch::Patch)> =
                    serde_json::from_str(&top.steps).context("Error reading an undo level")?;
                for step in steps.drain(..) {
                    if let Some(last) = merged.last_mut() {
                        if merman_core::patch::patch_merge(last, &step) {
                            continue;
                        }
                    }
                    merged.push(step);
                }
                good_query!(
                    dbm,
                    "update level set steps = ${string = &serde_json::to_string(&merged).unwrap()}, select_after = ${opt string = select_after.as_deref()} where rowid = ${i64 = top.rowid}";
                    &mut *db
                ).map_err(|e| loga::err(e.to_string()))?;
            },
            None => {
                history::history_level_push(&mut db, state, &steps, select_before, select_after)?;
            },
        }
        state.revision += 1;
        state.dirty = true;
        state.mergeable = true;
        let revision = state.revision;
        drop(files);
        drop(db);
        history.history_schedule_write(path);
        return Ok(Some(revision));
    }

    fn history_step(
        &self,
        path: &str,
        revision: u64,
        redo: bool,
    ) -> Result<(u64, Option<RespHistoryStep>), loga::Error> {
        let path = self.dir_contains(Path::new(path))?;
        let path: &Path = &path;
        let history = &self.history;
        let mut db = history.db.lock().unwrap();
        let mut files = history.files.lock().unwrap();
        let state = history.history_state(&mut db, &mut files, path, || self.compression_for(path))?;
        if state.revision != revision {
            return Ok((state.revision, None));
        }
        let seq = if redo {
            state.position
        } else {
            state.position - 1
        };
        let level = good_query_opt!(
            dbm,
            "select steps, select_before, select_after from level where file = ${i64 = state.id} and seq = ${i64 = seq}";
            &mut *db
        ).map_err(|e| loga::err(e.to_string()))?;
        let Some(level) = level else {
            return Ok((state.revision, Some(RespHistoryStep {
                patches: "[]".to_string(),
                select: None,
            })));
        };
        let steps: Vec<(merman_core::patch::Patch, merman_core::patch::Patch)> =
            serde_json::from_str(&level.steps).context("Error reading an undo level")?;
        let (patches, select) = if redo {
            (steps.into_iter().map(|(forward, _)| forward).collect::<Vec<_>>(), level.select_after)
        } else {
            (steps.into_iter().rev().map(|(_, reverse)| reverse).collect::<Vec<_>>(), level.select_before)
        };
        history::apply_all(&mut state.value, &patches).map_err(|e| loga::err_with(e, ea!(path = path.display())))?;
        state.position = if redo {
            state.position + 1
        } else {
            state.position - 1
        };
        good_query!(
            dbm,
            "update file set position = ${i64 = state.position} where rowid = ${i64 = state.id}";
            &mut *db
        ).map_err(|e| loga::err(e.to_string()))?;
        state.revision += 1;
        state.dirty = true;
        state.mergeable = false;
        let revision = state.revision;
        drop(files);
        drop(db);
        history.history_schedule_write(path);
        return Ok((revision, Some(RespHistoryStep {
            patches: serde_json::to_string(&patches).unwrap(),
            select: select,
        })));
    }

    pub async fn workspace_api(&self, body: &[u8]) -> Response<Body> {
        let req = match serde_json::from_slice::<Req>(&body) {
            Ok(r) => r,
            Err(e) => {
                return response_400(
                    format!("Error parsing request: {}\nBody: {}", e, String::from_utf8_lossy(&body)),
                );
            },
        };
        let resp = match req.to_server_req() {
            ServerReq::Start(respond, _) => match self.plugins.plugins_list() {
                Ok(plugins) => respond(RespStart {
                    dir: display(&self.dir),
                    editable: self.ai.state.lock().await.status == AiStatus::Off,
                    single_session: self.ai.sandbox.turns.is_some(),
                    editor_defaults: self.editor_defaults.clone(),
                    file: self.file.as_deref().map(display),
                    keys: self.keys.clone(),
                    lang_projects: {
                        let projects = self.langservers.projects.lock().unwrap();
                        self.langservers.servers.iter().map(|(name, server)| LangServerProject {
                            extensions: server.extensions.clone(),
                            project: projects.get(name).cloned(),
                            server: name.clone(),
                        }).collect()
                    },
                    locks: self.locks.locks_list(),
                    plugins: plugins,
                    theme: self.theme.clone(),
                }),
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::List(respond, req) => match (|| -> Result<RespList, loga::Error> {
                let dir = self.dir_contains(Path::new(&req.dir))?;
                self.events.events_stamp(&dir);
                let mut dirs = vec![];
                let mut files = vec![];
                for entry in std::fs::read_dir(
                    &dir,
                ).context_with("Error reading directory", ea!(dir = dir.display()))? {
                    let Ok(entry) = entry else {
                        continue;
                    };
                    let Ok(kind) = entry.file_type() else {
                        continue;
                    };
                    let path = entry.path();
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let is_dir = if kind.is_symlink() {
                        match std::fs::metadata(&path) {
                            Ok(m) => m.is_dir(),
                            Err(_) => continue,
                        }
                    } else {
                        kind.is_dir()
                    };
                    if is_dir {
                        dirs.push(ListEntry {
                            name: name,
                            path: display(&path),
                            dir: true,
                        });
                    } else if self.config.config_mapping(&path).is_some() {
                        files.push(ListEntry {
                            name: name,
                            path: display(&path),
                            dir: false,
                        });
                    }
                }
                dirs.sort_by(|a, b| a.name.cmp(&b.name));
                files.sort_by(|a, b| a.name.cmp(&b.name));
                dirs.append(&mut files);
                return Ok(RespList {
                    parent: if dir == self.dir {
                        None
                    } else {
                        dir.parent().map(display)
                    },
                    dir: display(&dir),
                    entries: dirs,
                    location: None,
                });
            })() {
                Ok(mut v) => match self.locations.get(&v.dir).await {
                    Ok(cached) => {
                        v.location = cached.map(|e| e.value().clone());
                        respond(v)
                    },
                    Err(e) => ServerResp::err(format!("Error reading the location cache: {}", e)),
                },
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::AiSend(respond, req) => {
                let result: Result<(), loga::Error> = async {
                    let ai = &self.ai;
                    let mut state = ai.state.lock().await;
                    if req.text.trim() == "/cancel" {
                        let Some(session) = state.session.as_mut() else {
                            return Err(loga::err("There is no session to cancel"));
                        };
                        ai::ai_control(session, serde_json::json!({
                            "subtype": "interrupt"
                        })).await?;
                        ai::ai_message(&session.log, &ai.events, AiRole::System, "Cancel requested".to_string())?;
                        return Ok(());
                    }
                    if state.session.is_none() {
                        let (id, from) = match ai.sandbox.turns.as_ref().and_then(|t| t.session()) {
                            Some(ai::AiResume { fork_from: Some(parent), id }) => (id, ai::AiFrom::Fork(parent)),
                            Some(ai::AiResume { fork_from: None, id }) => (id, ai::AiFrom::Resume),
                            None => (uuid::Uuid::new_v4().to_string(), ai::AiFrom::New),
                        };
                        state.session = Some(ai::ai_spawn(ai, id, from)?);
                        langserver::langservers_pause(&self.langservers, true).await;
                    }
                    let session = state.session.as_mut().unwrap();
                    if let Some(model) =
                        req.text.trim().strip_prefix("/model").filter(|m| m.is_empty() || m.starts_with(' ')) {
                        let model = model.trim();
                        ai::ai_control(session, serde_json::json!({
                            "subtype": "set_model",
                            "model": if model.is_empty() {
                                None
                            }
                            else {
                                Some(model)
                            }
                        })).await?;
                        ai::ai_message(&session.log, &ai.events, AiRole::System, if model.is_empty() {
                            "Switching to the default model".to_string()
                        } else {
                            format!("Switching to model {}", model)
                        })?;
                        return Ok(());
                    }
                    if let Some(turns) = &ai.sandbox.turns {
                        turns.before_send(&session.id, &session.log, &req.text).await?;
                    }
                    ai::ai_message(&session.log, &ai.events, AiRole::User, req.text.clone())?;
                    let line = serde_json::json!({
                        "type": "user",
                        "message": {
                            "role": "user",
                            "content": req.text
                        }
                    });
                    session
                        .stdin
                        .write_all(format!("{}\n", line).as_bytes())
                        .await
                        .context("Error sending the message to claude")?;
                    ai::ai_status_set(&mut state, &ai.events, AiStatus::Thinking);
                    return Ok(());
                }.await;
                match result {
                    Ok(()) => respond(RespAiSend {}),
                    Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
                }
            },
            ServerReq::AiClear(respond, _) => {
                if self.ai.sandbox.turns.is_some() {
                    ServerResp::err("This workspace has one session for its whole life".to_string())
                } else {
                    let mut state = self.ai.state.lock().await;
                    if let Some(mut session) = state.session.take() {
                        session.reader.abort();
                        _ = session.child.kill().await;
                        langserver::langservers_pause(&self.langservers, false).await;
                    }
                    ai::ai_status_set(&mut state, &self.ai.events, AiStatus::Off);
                    respond(RespAiClear {})
                }
            },
            ServerReq::LangFileState(respond, req) => {
                let mut servers = vec![];
                for (name, server) in &self.langservers.servers {
                    let running = server.state.lock().await.stdin.is_some();
                    let state =
                        match langserver::langserver_request(
                            &self.langservers,
                            name,
                            merman_langserver::Request::FileState(
                                merman_langserver::RequestFileStateData { path: req.path.clone() },
                            ),
                        ).await {
                            Ok(merman_langserver::Response::FileState(state)) => Some(state),
                            _ => None,
                        };
                    servers.push(LangServerFileState {
                        server: name.clone(),
                        running: running,
                        state: state,
                    });
                }
                respond(RespLangFileState { servers: servers })
            },
            ServerReq::LangExportRead(respond, req) => {
                match langserver::langserver_export_read(
                    &self.langservers,
                    &req.server,
                    &req.source,
                    req.import_state,
                    req.path,
                ).await {
                    Ok(bytes) => respond(
                        RespLangExportRead { bytes_base64: base64::engine::general_purpose::STANDARD.encode(bytes) },
                    ),
                    Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
                }
            },
            ServerReq::PluginList(respond, _) => match self.plugins.plugins_list() {
                Ok(plugins) => respond(RespPluginList { plugins: plugins }),
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::PluginSet(respond, req) => match self.plugins.plugins_set(&req.id, req.enabled) {
                Ok(()) => respond(RespPluginSet {}),
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::LangSourceRead(respond, req) => {
                let result: Result<RespLangSourceRead, loga::Error> = async {
                    let name = match &req.source {
                        merman_langserver::Source::Local(local) => local.path.clone(),
                        merman_langserver::Source::Remote(remote) => {
                            let (origin, subpath) = remote.spec.rsplit_once('!').unwrap_or((&remote.spec, ""));
                            if subpath.is_empty() {
                                origin.rsplit_once('#').map(|(url, _)| url).unwrap_or(origin).to_string()
                            } else {
                                subpath.to_string()
                            }
                        },
                    };
                    let Some(mapping) = self.config.config_mapping(Path::new(&name)) else {
                        return Err(
                            loga::err_with("No syntax is configured for this source's extension", ea!(source = name)),
                        );
                    };
                    let syntax =
                        std::fs::read_to_string(
                            &mapping.syntax,
                        ).context_with(
                            "Error reading the syntax configured for this source",
                            ea!(syntax = mapping.syntax.display(), config = mapping.config.display()),
                        )?;
                    match langserver::langserver_request(
                        &self.langservers,
                        &req.server,
                        merman_langserver::Request::SourceRead(
                            merman_langserver::RequestSourceReadData { source: req.source },
                        ),
                    ).await? {
                        merman_langserver::Response::SourceRead(read) => return Ok(RespLangSourceRead {
                            syntax: syntax,
                            text: read.text,
                        }),
                        merman_langserver::Response::Failed(failed) => return Err(loga::err(failed.message)),
                        _ => return Err(loga::err("The language server answered with the wrong response")),
                    }
                }.await;
                match result {
                    Ok(v) => respond(v),
                    Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
                }
            },
            ServerReq::LangExportOpen(respond, req) => {
                let result: Result<RespLangExportOpen, loga::Error> = async {
                    let key = match req.export {
                        ExportOpen::Local(local) => ExportKey {
                            import_state: local.import_state,
                            langservers: self.langservers.clone(),
                            server: local.server,
                            source: local.source,
                        },
                        ExportOpen::Plugin(plugin) => {
                            let found =
                                self
                                    .plugins
                                    .plugins_found(&plugin.id)
                                    .context_with("There's no such plugin", ea!(plugin = plugin.id))?;
                            ExportKey {
                                import_state: 0,
                                langservers: self.plugins.langservers.clone(),
                                server: found.server,
                                source: found.source,
                            }
                        },
                    };
                    let mut exports = self.exports.lock().unwrap();
                    exports.by_id.retain(|_, k| {
                        return !(Arc::ptr_eq(&k.langservers, &key.langservers) && k.server == key.server &&
                            k.source == key.source);
                    });
                    exports.next += 1;
                    let id = exports.next;
                    exports.by_id.insert(id, key);
                    return Ok(RespLangExportOpen { id: id });
                }.await;
                match result {
                    Ok(v) => respond(v),
                    Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
                }
            },
            ServerReq::LangTools(respond, req) => {
                let mut servers = vec![];
                for (name, server) in &self.langservers.servers {
                    if !langserver::langserver_claims(server, &req.path) {
                        continue;
                    }
                    let tools =
                        match langserver::langserver_request(
                            &self.langservers,
                            name,
                            merman_langserver::Request::Tools,
                        ).await {
                            Ok(merman_langserver::Response::Tools(tools)) => tools.tools,
                            _ => continue,
                        };
                    servers.push(LangServerTools {
                        server: name.clone(),
                        tools: tools,
                    });
                }
                respond(RespLangTools { servers: servers })
            },
            ServerReq::LangTool(respond, req) => {
                let result: Result<RespLangTool, loga::Error> = async {
                    let (edits, report_json) =
                        match langserver::langserver_request(
                            &self.langservers,
                            &req.server,
                            merman_langserver::Request::Tool(merman_langserver::RequestToolData {
                                name: req.name.clone(),
                                args_json: req.args_json.clone(),
                            }),
                        ).await? {
                            merman_langserver::Response::Tool(tool) => (tool.edits, tool.report_json),
                            merman_langserver::Response::Failed(failed) => return Err(loga::err(failed.message)),
                            _ => return Err(loga::err("The language server answered with the wrong response")),
                        };
                    let mut applied = vec![];
                    if req.apply {
                        let mut by_file: Vec<(String, Vec<BatchEdit>)> = vec![];
                        for edit in &edits {
                            let merman_langserver::Source::Local(local) = &edit.location.source else {
                                return Err(
                                    loga::err_with(
                                        "The tool edits a remote source, which cannot be applied",
                                        ea!(tool = req.name),
                                    ),
                                );
                            };
                            let path = &local.path;
                            let value =
                                serde_json::from_str::<serde_json::Value>(
                                    &edit.value_json,
                                ).context("A tool edit's value isn't JSON")?;
                            let batch = BatchEdit {
                                id: edit.location.expr,
                                path: edit.path.clone(),
                                value: value,
                            };
                            match by_file.iter_mut().find(|(p, _)| p == path) {
                                Some((_, batch_edits)) => batch_edits.push(batch),
                                None => by_file.push((path.clone(), vec![batch])),
                            }
                        }
                        for (file, batch) in by_file {
                            let path = self.workspace_lock(&file, &req.client)?;
                            let (syntax_text, _) = syntax_load(&self.config, &path)?;
                            let spec =
                                serde_json::from_str::<SpecSyntax>(
                                    &syntax_text,
                                ).context("The syntax configured for the file isn't valid")?;
                            let syntax = match Syntax::syntax_resolve(spec, &self.config.theme) {
                                Ok(s) => s,
                                Err(errors) => {
                                    return Err(
                                        loga::agg_err_with(
                                            "Errors in syntax",
                                            errors.0.into_iter().map(|e| loga::err(e.to_string())).collect(),
                                            ea!(path = path.display()),
                                        ),
                                    );
                                },
                            };
                            let value = {
                                let history = &self.history;
                                let mut db = history.db.lock().unwrap();
                                let mut files = history.files.lock().unwrap();
                                let state =
                                    history.history_state(
                                        &mut db,
                                        &mut files,
                                        &path,
                                        || self.compression_for(&path),
                                    )?;
                                history::history_take_disk(&mut db, state, &path)?;
                                state.value.clone()
                            };
                            let value =
                                batch_apply(
                                    &syntax,
                                    value,
                                    &batch,
                                ).map_err(|e| loga::err_with(e, ea!(path = path.display(), tool = req.name)))?;
                            self.edit_apply(&path, None, true, vec![Patch::Set(PatchSet {
                                path: vec![],
                                target: SetTarget::Document,
                                value: value,
                            })], None, None)?;
                            applied.push(display(&path));
                        }
                    }
                    return Ok(RespLangTool {
                        applied: applied,
                        edits: edits,
                        report_json: report_json,
                    });
                }.await;
                match result {
                    Ok(v) => respond(v),
                    Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
                }
            },
            ServerReq::LangFlush(respond, _) => {
                let mut servers = vec![];
                for name in self.langservers.servers.keys() {
                    let result =
                        match langserver::langserver_request(
                            &self.langservers,
                            name,
                            merman_langserver::Request::Flush,
                        ).await {
                            Ok(merman_langserver::Response::Flush(flush)) => Ok(flush.compiled),
                            Ok(merman_langserver::Response::Failed(failed)) => Err(failed.message),
                            Ok(_) => Err("The language server answered with the wrong response".to_string()),
                            Err(e) => Err(e.to_string()),
                        };
                    servers.push(LangServerFlush {
                        server: name.clone(),
                        result: result,
                    });
                }
                respond(RespLangFlush { servers: servers })
            },
            ServerReq::AiHistory(respond, _) => {
                let result: Result<RespAiHistory, loga::Error> = async {
                    let state = self.ai.state.lock().await;
                    let mut messages = vec![];
                    if let Some(session) = &state.session {
                        let text =
                            std::fs::read_to_string(
                                &session.log,
                            ).context_with("Error reading the transcript", ea!(path = session.log.display()))?;
                        for line in text.lines() {
                            messages.push(
                                serde_json::from_str::<AiMessage>(
                                    line,
                                ).context_with("Error parsing the transcript", ea!(path = session.log.display()))?,
                            );
                        }
                    }
                    return Ok(RespAiHistory {
                        status: state.status,
                        messages: messages,
                    });
                }.await;
                match result {
                    Ok(v) => respond(v),
                    Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
                }
            },
            ServerReq::AiSessions(respond, _) => match (|| -> Result<RespAiSessions, loga::Error> {
                let mut sessions = vec![];
                let entries = match std::fs::read_dir(&self.ai.logs) {
                    Ok(entries) => entries,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        return Ok(RespAiSessions { sessions: sessions });
                    },
                    Err(e) => {
                        return Err(
                            loga::err_with(
                                format!("Error reading the transcript directory: {}", e),
                                ea!(path = self.ai.logs.display()),
                            ),
                        );
                    },
                };
                for entry in entries {
                    let entry = entry.context("Error reading the transcript directory")?;
                    let path = entry.path();
                    let Some(id) =
                        path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".jsonl")) else {
                            continue;
                        };
                    let text =
                        std::fs::read_to_string(
                            &path,
                        ).context_with("Error reading a transcript", ea!(path = path.display()))?;
                    let mut first = None;
                    let mut last_time = 0;
                    let mut count = 0;
                    for line in text.lines() {
                        let message =
                            serde_json::from_str::<AiMessage>(
                                line,
                            ).context_with("Error parsing a transcript", ea!(path = path.display()))?;
                        count += 1;
                        if message.role == AiRole::User {
                            if first.is_none() {
                                first = Some(message.text.clone());
                            }
                            last_time = message.time;
                        }
                    }
                    let Some(first) = first else {
                        continue;
                    };
                    sessions.push(AiSessionInfo {
                        id: id.to_string(),
                        first: first,
                        last_time: last_time,
                        messages: count,
                    });
                }
                sessions.sort_by(|a, b| b.last_time.cmp(&a.last_time));
                return Ok(RespAiSessions { sessions: sessions });
            })() {
                Ok(v) => respond(v),
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::AiResume(respond, req) => {
                let result: Result<(), loga::Error> = async {
                    if self.ai.sandbox.turns.is_some() {
                        return Err(loga::err("This workspace has one session for its whole life"));
                    }
                    let id =
                        uuid::Uuid::parse_str(&req.id)
                            .context_with("Session ids are uuids", ea!(id = req.id))?
                            .to_string();
                    if !self.ai.logs.join(format!("{}.jsonl", id)).is_file() {
                        return Err(loga::err_with("There is no transcript for this session", ea!(id = id)));
                    }
                    let mut state = self.ai.state.lock().await;
                    if let Some(mut session) = state.session.take() {
                        session.reader.abort();
                        _ = session.child.kill().await;
                    }
                    state.session = Some(ai::ai_spawn(&self.ai, id, ai::AiFrom::Resume)?);
                    langserver::langservers_pause(&self.langservers, true).await;
                    ai::ai_status_set(&mut state, &self.ai.events, AiStatus::Waiting);
                    return Ok(());
                }.await;
                match result {
                    Ok(()) => respond(RespAiResume {}),
                    Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
                }
            },
            ServerReq::LocationSet(respond, req) => match self.dir_contains(Path::new(&req.path)) {
                Ok(path) => {
                    self.locations.insert(display(&path), req.location);
                    respond(RespLocationSet {})
                },
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::Open(respond, req) => match (|| -> Result<(RespOpen, String), loga::Error> {
                let path = self.dir_contains(Path::new(&req.path))?;
                let syntax = syntax_load(&self.config, &path)?.0;
                self.events.events_stamp(&path);
                let history = &self.history;
                let (source, revision) = (|| -> Result<(String, u64), loga::Error> {
                    let path: &Path = &path;
                    let mut db = history.db.lock().unwrap();
                    let mut files = history.files.lock().unwrap();
                    let state = history.history_state(&mut db, &mut files, path, || self.compression_for(path))?;
                    history::history_take_disk(&mut db, state, path)?;
                    let source = if state.dirty {
                        merman_files::compress::format_document(&state.value)
                    } else {
                        state.disk.clone()
                    };
                    let recovered = state.dirty && state.write.is_none();
                    let revision = state.revision;
                    drop(files);
                    drop(db);
                    if recovered {
                        history.history_schedule_write(path);
                    }
                    return Ok((source, revision));
                })()?;
                return Ok((RespOpen {
                    syntax: syntax,
                    source: source,
                    revision: revision,
                    location: None,
                }, display(&path)));
            })() {
                Ok((mut v, path)) => match self.locations.get(&path).await {
                    Ok(cached) => {
                        v.location = cached.map(|e| e.value().clone());
                        respond(v)
                    },
                    Err(e) => ServerResp::err(format!("Error reading the location cache: {}", e)),
                },
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::Edit(respond, req) => match (|| -> Result<RespEdit, loga::Error> {
                let path = self.dir_contains(Path::new(&req.path))?;
                if self.locks.locks_acquire(&self.events, &display(&path), &req.client).is_err() {
                    return Ok(RespEdit {
                        accepted: false,
                        revision: req.revision,
                    });
                }
                let patches = serde_json::from_str(&req.patches).context("Error parsing the patches")?;
                let patches: Vec<merman_core::patch::Patch> = patches;
                let revision =
                    self.edit_apply(
                        &path,
                        Some(req.revision),
                        req.new_level,
                        patches,
                        req.select_before.clone(),
                        req.select_after.clone(),
                    )?;
                return Ok(match revision {
                    Some(revision) => RespEdit {
                        accepted: true,
                        revision: revision,
                    },
                    None => RespEdit {
                        accepted: false,
                        revision: req.revision,
                    },
                });
            })() {
                Ok(v) => respond(v),
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::Undo(respond, req) => match self
                .workspace_lock(&req.path, &req.client)
                .and_then(|_| self.history_step(&req.path, req.revision, false)) {
                Ok((revision, step)) => respond(RespUndo {
                    revision: revision,
                    step: step,
                }),
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::Redo(respond, req) => match self
                .workspace_lock(&req.path, &req.client)
                .and_then(|_| self.history_step(&req.path, req.revision, true)) {
                Ok((revision, step)) => respond(RespRedo {
                    revision: revision,
                    step: step,
                }),
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::Sync(respond, req) => match (|| -> Result<RespSync, loga::Error> {
                let path = self.dir_contains(Path::new(&req.path))?;
                let history = &self.history;
                let (revision, source, unwritten) = (|| -> Result<(u64, Option<String>, bool), loga::Error> {
                    let path: &Path = &path;
                    let revision = req.revision;
                    let mut db = history.db.lock().unwrap();
                    let mut files = history.files.lock().unwrap();
                    let state = history.history_state(&mut db, &mut files, path, || self.compression_for(path))?;
                    history::history_take_disk(&mut db, state, path)?;
                    if state.revision == revision {
                        return Ok((state.revision, None, false));
                    }
                    let source = if state.dirty {
                        merman_files::compress::format_document(&state.value)
                    } else {
                        state.disk.clone()
                    };
                    return Ok((state.revision, Some(source), state.unwritten_revision > revision));
                })()?;
                return Ok(RespSync {
                    revision: revision,
                    source: source,
                    unwritten: unwritten,
                });
            })() {
                Ok(v) => respond(v),
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::FileRead(respond, req) => match (|| -> Result<RespFileRead, loga::Error> {
                let path = self.doc_path(&req.path)?;
                let bytes = std::fs::read(&path).context_with("Error reading the file", ea!(path = path.display()))?;
                return Ok(RespFileRead { bytes_base64: base64::engine::general_purpose::STANDARD.encode(bytes) });
            })() {
                Ok(v) => respond(v),
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::FileWrite(respond, req) => match (|| -> Result<RespFileWrite, loga::Error> {
                let path = self.doc_path(&req.path)?;
                self.locks.locks_acquire(&self.events, &display(&path), &req.client).map_err(|holder| {
                    return loga::err_with(
                        "Another page is editing this file",
                        ea!(path = path.display(), holder = holder),
                    );
                })?;
                let bytes =
                    base64::engine::general_purpose::STANDARD
                        .decode(&req.bytes_base64)
                        .context("Error decoding the file's base64")?;
                std::fs::write(&path, bytes).context_with("Error writing the file", ea!(path = path.display()))?;
                (self.history.written)(&path);
                return Ok(RespFileWrite {});
            })() {
                Ok(v) => respond(v),
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::DocOpen(respond, req) => match (|| -> Result<RespDocOpen, loga::Error> {
                let path = self.doc_path(&req.path)?;
                self.events.events_stamp(&path);
                let history = &self.history;
                let mut db = history.db.lock().unwrap();
                let mut docs = history.docs.lock().unwrap();
                let state = history.history_doc_state(&mut db, &mut docs, &path)?;
                history::history_doc_take_disk(&mut db, state, &path)?;
                return Ok(RespDocOpen {
                    contents_base64: base64::engine::general_purpose::STANDARD.encode(&state.contents),
                    revision: state.revision,
                });
            })() {
                Ok(v) => respond(v),
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::DocEdit(respond, req) => match (|| -> Result<RespDocEdit, loga::Error> {
                let path = self.doc_path(&req.path)?;
                if self.locks.locks_acquire(&self.events, &display(&path), &req.client).is_err() {
                    return Ok(RespDocEdit {
                        accepted: false,
                        revision: req.revision,
                    });
                }
                let level =
                    base64::engine::general_purpose::STANDARD
                        .decode(&req.level_base64)
                        .context("Error decoding the level's base64")?;
                let contents =
                    base64::engine::general_purpose::STANDARD
                        .decode(&req.contents_base64)
                        .context("Error decoding the contents' base64")?;
                let history = &self.history;
                let revision = {
                    let mut db = history.db.lock().unwrap();
                    let mut docs = history.docs.lock().unwrap();
                    let state = history.history_doc_state(&mut db, &mut docs, &path)?;
                    if state.revision != req.revision {
                        return Ok(RespDocEdit {
                            accepted: false,
                            revision: state.revision,
                        });
                    }
                    history::history_doc_level_push(&mut db, state, &req.editor, &level, contents)?;
                    state.revision
                };
                history.history_doc_schedule_write(&path);
                return Ok(RespDocEdit {
                    accepted: true,
                    revision: revision,
                });
            })() {
                Ok(v) => respond(v),
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::DocStep(respond, req) => match (|| -> Result<RespDocStep, loga::Error> {
                let path = self.doc_path(&req.path)?;
                self.locks.locks_acquire(&self.events, &display(&path), &req.client).map_err(|holder| {
                    return loga::err_with(
                        "Another page is editing this file",
                        ea!(path = path.display(), holder = holder),
                    );
                })?;
                let history = &self.history;
                let mut db = history.db.lock().unwrap();
                let mut docs = history.docs.lock().unwrap();
                let state = history.history_doc_state(&mut db, &mut docs, &path)?;
                if state.revision != req.revision {
                    return Ok(RespDocStep {
                        level_base64: None,
                        revision: state.revision,
                    });
                }
                let seq = if req.redo {
                    state.position
                } else {
                    state.position - 1
                };
                let level = good_query_opt!(
                    dbm,
                    "select editor, data from doc_level where doc = ${i64 = state.id} and seq = ${i64 = seq}";
                    &mut *db
                ).map_err(|e| loga::err(e.to_string()))?;
                let level = match level {
                    Some(level) if level.editor == req.editor => level,
                    _ => {
                        return Ok(RespDocStep {
                            level_base64: None,
                            revision: state.revision,
                        });
                    },
                };
                state.position = if req.redo {
                    state.position + 1
                } else {
                    state.position - 1
                };
                good_query!(
                    dbm,
                    "update doc set position = ${i64 = state.position} where rowid = ${i64 = state.id}";
                    &mut *db
                ).map_err(|e| loga::err(e.to_string()))?;
                state.revision += 1;
                return Ok(RespDocStep {
                    level_base64: Some(base64::engine::general_purpose::STANDARD.encode(level.data)),
                    revision: state.revision,
                });
            })() {
                Ok(v) => respond(v),
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::DocWrite(respond, req) => match (|| -> Result<RespDocWrite, loga::Error> {
                let path = self.doc_path(&req.path)?;
                if self.locks.locks_acquire(&self.events, &display(&path), &req.client).is_err() {
                    return Ok(RespDocWrite {
                        accepted: false,
                        revision: req.revision,
                    });
                }
                let contents =
                    base64::engine::general_purpose::STANDARD
                        .decode(&req.contents_base64)
                        .context("Error decoding the contents' base64")?;
                let history = &self.history;
                let revision = {
                    let mut db = history.db.lock().unwrap();
                    let mut docs = history.docs.lock().unwrap();
                    let state = history.history_doc_state(&mut db, &mut docs, &path)?;
                    if state.revision != req.revision {
                        return Ok(RespDocWrite {
                            accepted: false,
                            revision: state.revision,
                        });
                    }
                    state.contents = contents;
                    state.dirty = true;
                    state.revision
                };
                history.history_doc_schedule_write(&path);
                return Ok(RespDocWrite {
                    accepted: true,
                    revision: revision,
                });
            })() {
                Ok(v) => respond(v),
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::DocSync(respond, req) => match (|| -> Result<RespDocSync, loga::Error> {
                let path = self.doc_path(&req.path)?;
                let history = &self.history;
                let mut db = history.db.lock().unwrap();
                let mut docs = history.docs.lock().unwrap();
                let state = history.history_doc_state(&mut db, &mut docs, &path)?;
                history::history_doc_take_disk(&mut db, state, &path)?;
                if Some(state.revision) == req.revision {
                    return Ok(RespDocSync {
                        contents_base64: None,
                        revision: state.revision,
                    });
                }
                return Ok(RespDocSync {
                    contents_base64: Some(base64::engine::general_purpose::STANDARD.encode(&state.contents)),
                    revision: state.revision,
                });
            })() {
                Ok(v) => respond(v),
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::LockAcquire(respond, req) => match self.dir_contains(Path::new(&req.path)) {
                Ok(path) => match self.locks.locks_acquire(&self.events, &display(&path), &req.client) {
                    Ok(()) => respond(RespLockAcquire {
                        granted: true,
                        holder: None,
                    }),
                    Err(holder) => respond(RespLockAcquire {
                        granted: false,
                        holder: Some(holder),
                    }),
                },
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
            ServerReq::LockRelease(respond, req) => {
                self.locks.locks_release(&self.events, &req.path, &req.client);
                respond(RespLockRelease {})
            },
            ServerReq::Flush(respond, req) => match self.workspace_lock(&req.path, &req.client).and_then(|path| {
                self.history.history_write(&path)?;
                return self.history.history_doc_write(&path);
            }) {
                Ok(()) => respond(RespFlush {}),
                Err(e) => ServerResp::err(serde_json::to_string_pretty(&e).unwrap()),
            },
        };
        return Response::builder()
            .status(200)
            .header(CONTENT_TYPE, "application/json")
            .body(body_full(resp.0))
            .unwrap();
    }

    pub async fn workspace_export(&self, rest: &str) -> Response<Body> {
        let result: Result<Response<Body>, loga::Error> = async {
            let (id, path) =
                rest.split_once('/').ok_or_else(|| loga::err("The export url has no path after its id"))?;
            let id = id.parse::<u64>().context("The export url's id is not a number")?;
            let (langservers, server, source, import_state) = {
                let exports = self.exports.lock().unwrap();
                let key = exports.by_id.get(&id).ok_or_else(|| loga::err("The export url's id is not open"))?;
                (key.langservers.clone(), key.server.clone(), key.source.clone(), key.import_state)
            };
            let path = path.split('/').map(|s| s.to_string()).collect::<Vec<_>>();
            let content_type = match path.last().and_then(|n| n.rsplit_once('.')).map(|(_, ext)| ext) {
                Some("js") => "text/javascript",
                Some("wasm") => "application/wasm",
                Some("json") | Some("map") => "application/json",
                Some("html") => "text/html",
                Some("css") => "text/css",
                _ => "application/octet-stream",
            };
            let bytes = langserver::langserver_export_read(&langservers, &server, &source, import_state, path).await?;
            return Ok(
                Response::builder().status(200).header(CONTENT_TYPE, content_type).body(body_full(bytes)).unwrap(),
            );
        }.await;
        return match result {
            Ok(response) => response,
            Err(e) => response_400(e.to_string()),
        };
    }

    pub fn workspace_flush(&self) {
        let paths: Vec<PathBuf> = self.history.files.lock().unwrap().keys().cloned().collect();
        for path in paths {
            if let Err(e) = self.history.history_write(&path) {
                eprintln!("Error writing {}: {}", path.display(), e);
            }
        }
        let paths: Vec<PathBuf> = self.history.docs.lock().unwrap().keys().cloned().collect();
        for path in paths {
            if let Err(e) = self.history.history_doc_write(&path) {
                eprintln!("Error writing {}: {}", path.display(), e);
            }
        }
        return;
    }

    fn workspace_lock(&self, path: &str, client: &str) -> Result<PathBuf, loga::Error> {
        let path = self.dir_contains(Path::new(path))?;
        self.locks.locks_acquire(&self.events, &display(&path), client).map_err(|holder| {
            return loga::err_with("Another page is editing this file", ea!(path = path.display(), holder = holder));
        })?;
        return Ok(path);
    }

    pub async fn workspace_shutdown(&self) {
        self.workspace_flush();
        let mut state = self.ai.state.lock().await;
        if let Some(mut session) = state.session.take() {
            session.reader.abort();
            _ = session.child.kill().await;
        }
        ai::ai_status_set(&mut state, &self.ai.events, AiStatus::Off);
        drop(state);
        langserver::langservers_kill(&self.langservers).await;
        return;
    }
}

pub fn workspace_new(args: WorkspaceArgs) -> Result<Arc<Workspace>, loga::Error> {
    let config = args.config;
    let dir = args.dir;
    let log = args.log;
    let events = events::events_new();
    let mut watcher = notify::RecommendedWatcher::new({
        let events = events.clone();
        let log = log.clone();
        move |res: Result<notify::Event, notify::Error>| {
            let event = match res {
                Ok(e) => e,
                Err(mut e) => {
                    let paths =
                        std::mem::take(&mut e.paths)
                            .iter()
                            .map(|p| p.display().to_string())
                            .collect::<Vec<_>>()
                            .join(", ");
                    log.log_err(loga::WARN, e.context_with("Error watching files", ea!(paths = paths)));
                    return;
                },
            };
            if event.need_rescan() {
                events.events_poll();
                return;
            }
            if let EventKind::Access(_) = event.kind {
                return;
            }
            for path in event.paths {
                events.events_publish(
                    merman_api::Event::FileChanged(merman_api::EventFileChanged { path: display(&path) }),
                );
            }
        }
    }, notify::Config::default().with_follow_symlinks(false)).context("Error creating file watcher")?;
    if let Err(mut e) = watcher.watch(&dir, RecursiveMode::Recursive) {
        let paths =
            std::mem::take(&mut e.paths).iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ");
        log.log_err(
            loga::WARN,
            e.context_with(
                &format!("Error watching {}, changes made outside the editor may be missed", dir.display()),
                ea!(paths = paths),
            ),
        );
    }
    let locks = Arc::new(locks::Locks::default());
    tokio::spawn({
        let events = events.clone();
        let locks = locks.clone();
        async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(10));
            loop {
                interval.tick().await;
                events.events_poll();
                locks.locks_expire(&events);
            }
        }
    });
    let langservers =
        langserver::langservers_new(dir.clone(), events.clone(), args.langserver_logs, &config.language_servers);
    let plugins = match args.plugins {
        WorkspacePlugins::Own => plugins::plugins_new(dir.clone(), args.history.clone(), langservers.clone()),
        WorkspacePlugins::Shared(plugins) => plugins,
    };
    tokio::spawn({
        let mut rx = plugins.tx.subscribe();
        let events = Arc::downgrade(&events);
        async move {
            loop {
                let plugins = match rx.recv().await {
                    Ok(plugins) => plugins,
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return,
                };
                let Some(events) = events.upgrade() else {
                    return;
                };
                events.events_publish(merman_api::Event::Plugins(merman_api::EventPlugins { plugins: plugins }));
            }
        }
    });
    let editor_defaults = EditorDefaults {
        input: config.editor_defaults.input.clone(),
        output: config.editor_defaults.output.clone(),
    };
    let ai = Arc::new(ai::Ai {
        api_url: args.api_url,
        configs: config
            .sources
            .iter()
            .cloned()
            .chain(config.extensions.values().map(|m| m.syntax.clone()))
            .collect(),
        dir: dir.clone(),
        langservers: langservers.clone(),
        logs: args.ai_logs,
        sandbox: args.ai_sandbox,
        events: events.clone(),
        state: tokio::sync::Mutex::new(ai::AiState {
            status: AiStatus::Off,
            session: None,
            notification: None,
        }),
    });
    langserver::langservers_start(&langservers);
    return Ok(Arc::new(Workspace {
        exports: std::sync::Mutex::new(Exports::default()),
        keys: serde_json::to_string(&config.keys).unwrap(),
        theme: serde_json::to_string(&config.theme).unwrap(),
        config: config,
        dir: dir,
        editor_defaults: editor_defaults,
        file: args.file,
        events: events,
        ai: ai,
        history: args.history,
        langservers: langservers,
        locks: locks,
        locations: args.locations,
        plugins: plugins,
        _watcher: watcher,
    }));
}

pub fn workspace_ws(workspace: &Arc<Workspace>, req: &mut Request<Incoming>) -> Response<Body> {
    let (response, websocket) = match hyper_tungstenite::upgrade(req, None) {
        Ok(x) => x,
        Err(e) => return response_400(format!("Bad websocket request: {}", e)),
    };
    let events = workspace.events.clone();
    let locks = workspace.locks.clone();
    tokio::spawn(async move {
        let Ok(mut ws) = websocket.await else {
            return;
        };
        let Some(Ok(Message::Text(first))) = ws.next().await else {
            return;
        };
        let Ok(hello) = serde_json::from_str::<WsClient>(&first) else {
            return;
        };
        locks.locks_refresh(&hello.client);
        let mut rx = events.tx.subscribe();
        let mut last = hello.since.unwrap_or(0);
        let mut send = vec![];
        {
            let buffer = events.buffer.lock().unwrap();
            match hello.since {
                Some(since) => {
                    let first = buffer.1.front().map(|(seq, _)| *seq).unwrap_or(buffer.0 + 1);
                    if first > since + 1 {
                        send.push(WsServer::Gap);
                    }
                    for (seq, event) in buffer.1.iter().filter(|(seq, _)| *seq > since) {
                        send.push(WsServer::Event(WsServerEvent {
                            seq: *seq,
                            event: event.clone(),
                        }));
                        last = *seq;
                    }
                },
                None => {
                    last = buffer.0;
                },
            }
        }
        loop {
            for message in send.drain(..) {
                if ws.send(Message::text(serde_json::to_string(&message).unwrap())).await.is_err() {
                    return;
                }
            }
            tokio::select!{
                received = rx.recv() => match received {
                    Ok((seq, event)) => {
                        if seq <= last {
                            continue;
                        }
                        last = seq;
                        send.push(WsServer::Event(WsServerEvent {
                            seq: seq,
                            event: event,
                        }));
                    },
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        let buffer = events.buffer.lock().unwrap();
                        let from = last;
                        let first = buffer.1.front().map(|(seq, _)| *seq).unwrap_or(buffer.0 + 1);
                        if first > from + 1 {
                            send.push(WsServer::Gap);
                        }
                        for (seq, event,) in buffer.1.iter().filter(|(seq, _)| *seq > from) {
                            send.push(WsServer::Event(WsServerEvent {
                                seq: *seq,
                                event: event.clone(),
                            }));
                            last = *seq;
                        }
                    },
                    Err(broadcast::error::RecvError::Closed) => return,
                },
                incoming = ws.next() => match incoming {
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return,
                    Some(Ok(_)) => locks.locks_refresh(&hello.client),
                },
            }
        }
    });
    return response.map(|body| body.map_err(|e| match e { }).boxed());
}

pub struct WorkspaceArgs {
    pub ai_logs: PathBuf,
    pub ai_sandbox: ai::AiSandbox,
    pub api_url: String,
    pub config: Arc<config::Config>,
    pub dir: PathBuf,
    pub file: Option<PathBuf>,
    pub history: Arc<history::History>,
    pub langserver_logs: PathBuf,
    pub locations: foyer::HybridCache<String, String>,
    pub log: loga::Log,
    pub plugins: WorkspacePlugins,
}

pub enum WorkspacePlugins {
    Own,
    Shared(Arc<Plugins>),
}
