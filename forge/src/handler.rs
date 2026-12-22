use {
    crate::{
        Forge,
        auth::{
            Callback,
            LOGIN_COOKIE,
            SESSION_COOKIE,
            SESSION_MS,
            Who,
            auth_client,
            auth_cookie,
            auth_cookie_set,
            auth_random,
        },
        git::{
            git_blob_read,
            git_branches,
            git_commit_tree_merge,
            git_head,
            git_index_dirty,
            git_init_bare,
            git_init_commit,
            git_is_ancestor,
            git_merge_ff,
            git_merge_in_progress,
            git_rev,
            git_tree_dirty,
            git_tree_list,
            git_update_ref,
            git_worktree_remove,
        },
        store::{
            dbm,
            now_ms,
            store_folder_valid,
            store_name_valid,
        },
        threads::{
            threads_branch,
            threads_checkpoint,
            threads_get,
            threads_events,
            threads_rev,
            threads_worktree_add,
            threads_write,
            ThreadTurns,
        },
    },
    futures::{
        SinkExt,
        StreamExt,
    },
    good_ormning::sqlite::{
        good_query,
        good_query_many,
        good_query_opt,
    },
    http::{
        HeaderMap,
        Method,
        Response,
        header::{
            AUTHORIZATION,
            CONTENT_TYPE,
            LOCATION,
            SET_COOKIE,
        },
    },
    http_body_util::BodyExt,
    htwrap::htserve::responses::{
        Body,
        body_empty,
        body_full,
        response_200_html,
        response_400,
        response_401,
        response_403,
        response_404,
    },
    hyper::{
        Request,
        body::Incoming,
    },
    hyper_tungstenite::tungstenite::Message,
    loga::{
        ResultContext,
        ea,
    },
    merman_api::{
        API_PATH,
        AiStatus,
        BranchInfo,
        EXPORT_PATH,
        FORGE_API_PATH,
        FORGE_WS_PATH,
        ForgeEvent,
        ProjectInfo,
        RespBlobRead,
        RespBranchList,
        RespFolderCreate,
        RespForgeStart,
        RespProjectCreate,
        RespProjectList,
        RespProjectVisibility,
        RespThreadAddProject,
        RespThreadCheckpoint,
        RespThreadCreate,
        RespThreadInfo,
        RespThreadList,
        RespThreadMerge,
        RespThreadRename,
        RespTreeList,
        THREAD_PATH,
        Thread,
        ThreadBase,
        ThreadInfo,
        ThreadMerged,
        ThreadParent,
        ThreadProject,
        ThreadProjectState,
        ThreadState,
        TreeEntry,
        WS_PATH,
        api,
        forge::{
            Req,
            ServerReq,
            ServerResp,
        },
    },
    merman_files::{
        compress::decode_document,
        syntax_load,
    },
    merman_server::{
        ai::{
            AiCredential,
            AiSandbox,
        },
        static_response,
        workspace::{
            Workspace,
            WorkspaceArgs,
            workspace_new,
            workspace_ws,
        },
    },
    openidconnect::{
        AuthorizationCode,
        CsrfToken,
        Nonce,
        PkceCodeChallenge,
        Scope,
        TokenResponse,
        core::CoreAuthenticationFlow,
    },
    std::{
        collections::BTreeMap,
        path::{
            Path,
            PathBuf,
        },
        sync::Arc,
        time::{
            Duration,
            Instant,
        },
    },
    tokio::sync::broadcast,
};

fn handler_visible(forge: &Forge, who: &Who, project: &str) -> Result<(), loga::Error> {
    let row = good_query_opt!(
        dbm,
        "select public from project where name = ${string = project}";
        &mut *forge.store.db.lock().unwrap()
    ).map_err(|e| loga::err(e.to_string()))?;
    match row {
        Some(public) if public != 0 || *who == Who::Operator => return Ok(()),
        _ => return Err(loga::err_with("There's no such project", ea!(project = project))),
    }
}

fn handler_path_valid(path: &str) -> bool {
    return path.is_empty() ||
        path.split('/').all(|c| !c.is_empty() && c != "." && c != ".." && !c.contains('\0'));
}

fn handler_json(body: Vec<u8>) -> Response<Body> {
    return Response::builder()
        .status(200)
        .header(CONTENT_TYPE, "application/json")
        .body(body_full(body))
        .unwrap();
}

pub async fn handler_handle(forge: &Arc<Forge>, mut req: Request<Incoming>) -> Response<Body> {
    let who = {
        let forge: &Forge = forge;
        let headers: &HeaderMap = req.headers();
        (|| -> Who {
            if let Some(token) =
                headers
                    .get(AUTHORIZATION)
                    .and_then(|h| h.to_str().ok())
                    .and_then(|h| h.strip_prefix("Bearer ")) {
                let row = good_query_opt!(
                    dbm,
                    "select thread from api_token where token = ${string = token.trim()}";
                    &mut *forge.store.db.lock().unwrap()
                );
                if let Ok(Some(thread)) = row {
                    return Who::Token(thread);
                }
                return Who::Anonymous;
            }
            let Some(session) = auth_cookie(headers, SESSION_COOKIE) else {
                return Who::Anonymous;
            };
            let row = good_query_opt!(
                dbm,
                "select rowid from session where id = ${string = session} and expires_ms > ${i64 = now_ms()}";
                &mut *forge.store.db.lock().unwrap()
            );
            if let Ok(Some(_)) = row {
                return Who::Operator;
            }
            return Who::Anonymous;
        })()
    };
    let path = req.uri().path().trim_end_matches('/').to_string();
    if path == FORGE_WS_PATH {
        if !hyper_tungstenite::is_upgrade_request(&req) {
            return response_400("Not a websocket request");
        }
        let (response, websocket) = match hyper_tungstenite::upgrade(&mut req, None) {
            Ok(x) => x,
            Err(e) => return response_400(format!("Bad websocket request: {}", e)),
        };
        let mut rx = forge.events.subscribe();
        tokio::spawn(async move {
            let Ok(mut ws) = websocket.await else {
                return;
            };
            loop {
                tokio::select!{
                    received = rx.recv() => match received {
                        Ok(event) => {
                            if ws.send(Message::text(serde_json::to_string(&event).unwrap())).await.is_err() {
                                return;
                            }
                        },
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            let all = merman_api::ForgeEvent::Changed { path: "forge:".to_string() };
                            if ws.send(Message::text(serde_json::to_string(&all).unwrap())).await.is_err() {
                                return;
                            }
                        },
                        Err(broadcast::error::RecvError::Closed) => return,
                    },
                    incoming = ws.next() => match incoming {
                        Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return,
                        Some(Ok(_)) => {
                        },
                    },
                }
            }
        });
        return response.map(|body| body.map_err(|e| match e { }).boxed());
    }
    if path == FORGE_API_PATH {
        let body = match req.into_body().collect().await {
            Ok(b) => b.to_bytes(),
            Err(e) => return response_400(format!("Error reading request body: {}", e)),
        };
        match {
            let forge: &Forge = forge;
            let who: &Who = &who;
            let body: &[u8] = &body;
            let inlined: Result<ServerResp, loga::Error> = async {
                let req =
                    serde_json::from_slice::<Req>(
                        body,
                    ).map_err(|e| loga::err_with("Error parsing the request", ea!(err = e)))?;
                let operator = || -> Result<(), loga::Error> {
                    if *who != Who::Operator {
                        return Err(loga::err("Log in first"));
                    }
                    return Ok(());
                };
                match req.to_server_req() {
                    ServerReq::ForgeStart(respond, _) => return Ok(respond(RespForgeStart {
                        keys: serde_json::to_string(&forge.editor.keys).unwrap(),
                        logged_in: *who == Who::Operator,
                        theme: serde_json::to_string(&forge.editor.theme).unwrap(),
                    })),
                    ServerReq::ProjectList(respond, req) => {
                        if !store_folder_valid(&req.folder) {
                            return Err(loga::err_with("Not a folder", ea!(folder = req.folder)));
                        }
                        let (projects, folders) = {
                            let mut db = forge.store.db.lock().unwrap();
                            let projects = good_query_many!(
                                dbm,
                                "select name, folder, public from project order by name";
                                &mut *db
                            ).map_err(|e| loga::err(e.to_string()))?;
                            let folders = good_query_many!(
                                dbm,
                                "select path from folder";
                                &mut *db
                            ).map_err(|e| loga::err(e.to_string()))?;
                            (projects, folders)
                        };
                        let prefix = if req.folder.is_empty() {
                            String::new()
                        } else {
                            format!("{}/", req.folder)
                        };
                        let mut children = std::collections::BTreeSet::new();
                        let child_of = |path: &str| -> Option<String> {
                            let rest = path.strip_prefix(&prefix)?;
                            if rest.is_empty() {
                                return None;
                            }
                            return Some(rest.split('/').next().unwrap().to_string());
                        };
                        let mut listed = vec![];
                        for project in &projects {
                            let visible = project.public != 0 || *who == Who::Operator;
                            if !visible {
                                continue;
                            }
                            if let Some(child) = child_of(&project.folder) {
                                children.insert(child);
                            }
                            if project.folder == req.folder {
                                listed.push(project);
                            }
                        }
                        if *who == Who::Operator {
                            for folder in &folders {
                                if let Some(child) = child_of(folder) {
                                    children.insert(child);
                                }
                            }
                        }
                        let mut out = vec![];
                        for project in listed {
                            let branches = git_branches(&forge.git, &forge.store.store_repo(&project.name)).await?;
                            out.push(ProjectInfo {
                                name: project.name.clone(),
                                public: project.public != 0,
                                updated_ms: branches.first().map(|b| b.time_ms).unwrap_or(0),
                            });
                        }
                        return Ok(respond(RespProjectList {
                            folders: children.into_iter().collect(),
                            projects: out,
                        }));
                    },
                    ServerReq::BranchList(respond, req) => {
                        handler_visible(forge, who, &req.project)?;
                        let branches = git_branches(&forge.git, &forge.store.store_repo(&req.project)).await?;
                        return Ok(respond(RespBranchList { branches: branches.into_iter().map(|b| BranchInfo {
                            commit: b.commit,
                            name: b.name,
                            time_ms: b.time_ms,
                        }).collect() }));
                    },
                    ServerReq::TreeList(respond, req) => {
                        handler_visible(forge, who, &req.project)?;
                        if !handler_path_valid(&req.dir) {
                            return Err(loga::err_with("Not a directory", ea!(dir = req.dir)));
                        }
                        let entries =
                            git_tree_list(
                                &forge.git,
                                &forge.store.store_repo(&req.project),
                                &threads_rev(forge, &req.project, &req.rev)?,
                                &req.dir,
                            ).await?;
                        return Ok(
                            respond(
                                RespTreeList {
                                    entries: entries
                                        .into_iter()
                                        .filter(
                                            |e| e.dir || forge.editor.config_mapping(Path::new(&e.name)).is_some(),
                                        )
                                        .map(|e| TreeEntry {
                                            dir: e.dir,
                                            name: e.name,
                                        })
                                        .collect(),
                                },
                            ),
                        );
                    },
                    ServerReq::BlobRead(respond, req) => {
                        handler_visible(forge, who, &req.project)?;
                        if !handler_path_valid(&req.path) || req.path.is_empty() {
                            return Err(loga::err_with("Not a file", ea!(path = req.path)));
                        }
                        let (syntax, compression) = syntax_load(&forge.editor, Path::new(&req.path))?;
                        let bytes =
                            git_blob_read(
                                &forge.git,
                                &forge.store.store_repo(&req.project),
                                &threads_rev(forge, &req.project, &req.rev)?,
                                &req.path,
                            ).await?;
                        return Ok(respond(RespBlobRead {
                            source: decode_document(bytes, compression)?,
                            syntax: syntax,
                        }));
                    },
                    ServerReq::ProjectCreate(respond, req) => {
                        operator()?;
                        if !store_name_valid(&req.name) {
                            return Err(loga::err_with("Not a valid project name", ea!(name = req.name)));
                        }
                        if !store_folder_valid(&req.folder) {
                            return Err(loga::err_with("Not a folder", ea!(folder = req.folder)));
                        }
                        let _lock = forge.threads_lock.lock().await;
                        let exists = good_query_opt!(
                            dbm,
                            "select rowid from project where name = ${string = &req.name}";
                            &mut *forge.store.db.lock().unwrap()
                        ).map_err(|e| loga::err(e.to_string()))?;
                        if exists.is_some() {
                            return Err(
                                loga::err_with("A project with this name already exists", ea!(name = req.name)),
                            );
                        }
                        let repo = forge.store.store_repo(&req.name);
                        git_init_bare(&forge.git, &repo).await?;
                        git_init_commit(&forge.git, &repo, "Start").await?;
                        good_query!(
                            dbm,
                            "insert into project (name, folder, public, created_ms) values (${string = &req.name}, ${string = &req.folder}, 0, ${i64 = now_ms()})";
                            &mut *forge.store.db.lock().unwrap()
                        ).map_err(|e| loga::err(e.to_string()))?;
                        _ =
                            forge
                                .events
                                .send(merman_api::ForgeEvent::Changed { path: "forge:/projects".to_string() });
                        return Ok(respond(RespProjectCreate {}));
                    },
                    ServerReq::FolderCreate(respond, req) => {
                        operator()?;
                        if req.folder.is_empty() || !store_folder_valid(&req.folder) {
                            return Err(loga::err_with("Not a valid folder name", ea!(folder = req.folder)));
                        }
                        let mut db = forge.store.db.lock().unwrap();
                        let mut path = String::new();
                        for part in req.folder.split('/') {
                            if !path.is_empty() {
                                path.push('/');
                            }
                            path.push_str(part);
                            good_query!(
                                dbm,
                                "insert into folder (path) values (${string = &path}) on conflict do nothing";
                                &mut *db
                            ).map_err(|e| loga::err(e.to_string()))?;
                        }
                        drop(db);
                        _ =
                            forge
                                .events
                                .send(merman_api::ForgeEvent::Changed { path: "forge:/projects".to_string() });
                        return Ok(respond(RespFolderCreate {}));
                    },
                    ServerReq::ProjectVisibility(respond, req) => {
                        operator()?;
                        good_query!(
                            dbm,
                            "update project set public = ${i64 = req.public as i64} where name = ${string = &req.name}";
                            &mut *forge.store.db.lock().unwrap()
                        ).map_err(|e| loga::err(e.to_string()))?;
                        _ =
                            forge
                                .events
                                .send(merman_api::ForgeEvent::Changed { path: "forge:/projects".to_string() });
                        return Ok(respond(RespProjectVisibility {}));
                    },
                    ServerReq::ThreadList(respond, req) => {
                        operator()?;
                        let mut threads = {
                            let threads = forge.threads.lock().unwrap();
                            threads
                                .values()
                                .filter(|t| t.thread.projects.contains_key(&req.project))
                                .map(|t| (t.thread.clone(), t.updated_ms))
                                .collect::<Vec<_>>()
                        };
                        threads.sort_by(|a, b| {
                            let rank = |t: &Thread| match t.state {
                                ThreadState::Open | ThreadState::Halted => 0,
                                ThreadState::Merged => 1,
                            };
                            return rank(&a.0).cmp(&rank(&b.0)).then_with(|| b.1.cmp(&a.1));
                        });
                        let mut out = vec![];
                        for (thread, updated_ms) in threads {
                            let workspace = forge.workspaces.lock().await.get(&thread.id).cloned();
                            let working = match workspace {
                                Some(workspace) if workspace.ai.state.lock().await.status == AiStatus::Thinking => Some(
                                    "ai".to_string(),
                                ),
                                _ => None,
                            };
                            out.push(ThreadInfo {
                                id: thread.id,
                                projects: thread.projects.into_keys().collect(),
                                state: thread.state,
                                title: thread.title,
                                turns: thread.turns.len() as u64,
                                updated_ms: updated_ms,
                                working: working,
                            });
                        }
                        return Ok(respond(RespThreadList { threads: out }));
                    },
                    ServerReq::ThreadInfo(respond, req) => {
                        operator()?;
                        let thread = threads_get(forge, &req.id)?;
                        let dir = forge.store.store_thread(&req.id);
                        let workspace = forge.workspaces.lock().await.get(&req.id).cloned();
                        let working = match workspace {
                            Some(workspace) if workspace.ai.state.lock().await.status == AiStatus::Thinking => Some(
                                "ai".to_string(),
                            ),
                            _ => None,
                        };
                        let mut projects = vec![];
                        if thread.state == ThreadState::Open {
                            for (name, project) in &thread.projects {
                                let repo = forge.store.store_repo(name);
                                let worktree = dir.join(name);
                                let head = git_head(&forge.git, &worktree).await?;
                                let base = git_rev(&forge.git, &repo, &project.base_branch).await?;
                                let committed =
                                    thread.turns.last().and_then(|t| t.commits.get(name)).unwrap_or(&project.base_commit);
                                projects.push(ThreadProjectState {
                                    base_branch: project.base_branch.clone(),
                                    changed: head != *committed || git_index_dirty(&forge.git, &worktree).await? ||
                                        git_tree_dirty(&forge.git, &worktree).await?,
                                    merging: git_merge_in_progress(&forge.git, &worktree).await?,
                                    name: name.clone(),
                                    updated: git_is_ancestor(&forge.git, &repo, &base, &head).await?,
                                    head: head,
                                });
                            }
                        }
                        return Ok(respond(RespThreadInfo {
                            dir: dir.to_string_lossy().into_owned(),
                            projects: projects,
                            thread: thread,
                            working: working,
                        }));
                    },
                    ServerReq::ThreadCreate(respond, req) => {
                        operator()?;
                        let _lock = forge.threads_lock.lock().await;
                        let mut projects = BTreeMap::new();
                        let parent = match req.base {
                            ThreadBase::Main { branch, project } => {
                                let row = good_query_opt!(
                                    dbm,
                                    "select rowid from project where name = ${string = &project}";
                                    &mut *forge.store.db.lock().unwrap()
                                ).map_err(|e| loga::err(e.to_string()))?;
                                if row.is_none() {
                                    return Err(loga::err_with("There's no such project", ea!(project = project)));
                                }
                                let commit =
                                    git_rev(&forge.git, &forge.store.store_repo(&project), &branch)
                                        .await
                                        .context_with("There's no such branch", ea!(project = project, branch = branch))?;
                                projects.insert(project, ThreadProject {
                                    added_turn: 1,
                                    base_branch: branch,
                                    base_commit: commit,
                                });
                                None
                            },
                            ThreadBase::Turn { thread, turn } => {
                                let parent = threads_get(forge, &thread)?;
                                if turn == 0 || turn as usize > parent.turns.len() {
                                    return Err(loga::err_with("There's no such turn", ea!(thread = thread, turn = turn)));
                                }
                                let at = &parent.turns[turn as usize - 1];
                                for (name, project) in &parent.projects {
                                    if project.added_turn > turn {
                                        continue;
                                    }
                                    projects.insert(name.clone(), ThreadProject {
                                        added_turn: 1,
                                        base_branch: project.base_branch.clone(),
                                        base_commit: at.commits.get(name).unwrap_or(&project.base_commit).clone(),
                                    });
                                }
                                Some(ThreadParent {
                                    thread: thread,
                                    turn: turn,
                                })
                            },
                        };
                        let id = uuid::Uuid::new_v4().to_string();
                        let number = forge.threads.lock().unwrap().len() + 1;
                        let thread = Thread {
                            ai_session: None,
                            created_ms: now_ms(),
                            id: id.clone(),
                            parent: parent,
                            projects: projects,
                            state: ThreadState::Open,
                            title: format!("Change {}", number),
                            title_auto: true,
                            turns: vec![],
                            version: 1,
                        };
                        let dir = forge.store.store_thread(&id);
                        std::fs::create_dir_all(
                            &dir,
                        ).context_with("Error creating the thread directory", ea!(path = dir.display()))?;
                        let mut made = vec![];
                        let result: Result<(), loga::Error> = async {
                            for (name, project) in &thread.projects {
                                threads_worktree_add(forge, &id, name, &project.base_commit).await?;
                                made.push(name.clone());
                            }
                            threads_write(forge, &thread, "Start").await?;
                            return Ok(());
                        }.await;
                        if let Err(e) = result {
                            for name in made {
                                if let Err(e) =
                                    git_worktree_remove(
                                        &forge.git,
                                        &forge.store.store_repo(&name),
                                        &dir.join(&name),
                                        &threads_branch(&id),
                                    ).await {
                                    forge
                                        .log
                                        .log_err(
                                            loga::WARN,
                                            e.context("Error removing a worktree of a thread that failed"),
                                        );
                                }
                            }
                            if let Err(e) = std::fs::remove_dir_all(&dir) {
                                forge.log.log_err(loga::WARN, loga::err_with(e.to_string(), ea!(path = dir.display())));
                            }
                            return Err(e);
                        }
                        return Ok(respond(RespThreadCreate { id: id }));
                    },
                    ServerReq::ThreadAddProject(respond, req) => {
                        operator()?;
                        let _lock = forge.threads_lock.lock().await;
                        let mut thread = threads_get(forge, &req.id)?;
                        if thread.state != ThreadState::Open {
                            return Err(loga::err_with("The thread isn't open", ea!(thread = req.id)));
                        }
                        if thread.projects.contains_key(&req.project) {
                            return Err(
                                loga::err_with("The thread already includes the project", ea!(project = req.project)),
                            );
                        }
                        let row = good_query_opt!(
                            dbm,
                            "select rowid from project where name = ${string = &req.project}";
                            &mut *forge.store.db.lock().unwrap()
                        ).map_err(|e| loga::err(e.to_string()))?;
                        if row.is_none() {
                            return Err(loga::err_with("There's no such project", ea!(project = req.project)));
                        }
                        let commit =
                            git_rev(&forge.git, &forge.store.store_repo(&req.project), &req.base_branch)
                                .await
                                .context_with(
                                    "There's no such branch",
                                    ea!(project = req.project, branch = req.base_branch),
                                )?;
                        let workspace = forge.workspaces.lock().await.remove(&req.id);
                        if let Some(workspace) = workspace {
                            if workspace.ai.state.lock().await.status == AiStatus::Thinking {
                                forge.workspaces.lock().await.insert(req.id.clone(), workspace);
                                return Err(loga::err("Claude is working; wait for it or cancel it first"));
                            }
                            workspace.workspace_shutdown().await;
                        }
                        threads_worktree_add(forge, &req.id, &req.project, &commit).await?;
                        thread.projects.insert(req.project.clone(), ThreadProject {
                            added_turn: thread.turns.len() as u64 + 1,
                            base_branch: req.base_branch,
                            base_commit: commit,
                        });
                        threads_write(forge, &thread, &format!("Add {}", req.project)).await?;
                        return Ok(respond(RespThreadAddProject {}));
                    },
                    ServerReq::ThreadRename(respond, req) => {
                        operator()?;
                        let _lock = forge.threads_lock.lock().await;
                        let mut thread = threads_get(forge, &req.id)?;
                        let title = req.title.trim();
                        if title.is_empty() {
                            return Err(loga::err("A thread needs a title"));
                        }
                        thread.title = title.to_string();
                        thread.title_auto = false;
                        threads_write(forge, &thread, "Rename").await?;
                        return Ok(respond(RespThreadRename {}));
                    },
                    ServerReq::ThreadCheckpoint(respond, req) => {
                        operator()?;
                        let _lock = forge.threads_lock.lock().await;
                        return Ok(respond(RespThreadCheckpoint { turn: threads_checkpoint(forge, &req.id, &req.note).await? }));
                    },
                    ServerReq::ThreadMerge(respond, req) => {
                        operator()?;
                        let _lock = forge.threads_lock.lock().await;
                        let thread = threads_get(forge, &req.id)?;
                        if thread.state != ThreadState::Open {
                            return Err(loga::err_with("The thread isn't open", ea!(thread = req.id)));
                        }
                        if thread.parent.is_some() {
                            return Err(loga::err("Merging into a parent thread isn't supported yet; only root threads merge"));
                        }
                        let workspace = forge.workspaces.lock().await.get(&req.id).cloned();
                        if let Some(workspace) = &workspace {
                            if workspace.ai.state.lock().await.status == AiStatus::Thinking || workspace.locks.locks_any() {
                                return Ok(respond(RespThreadMerge::Busy));
                            }
                        }
                        let dir = forge.store.store_thread(&req.id);
                        for name in thread.projects.keys() {
                            if git_merge_in_progress(&forge.git, &dir.join(name)).await? {
                                return Ok(respond(RespThreadMerge::Merging { project: name.clone() }));
                            }
                        }
                        threads_checkpoint(forge, &req.id, "").await?;
                        let mut thread = threads_get(forge, &req.id)?;
                        let mut bases = vec![];
                        for (name, project) in &thread.projects {
                            let repo = forge.store.store_repo(name);
                            let base = git_rev(&forge.git, &repo, &project.base_branch).await?;
                            let head = git_head(&forge.git, &dir.join(name)).await?;
                            if !git_is_ancestor(&forge.git, &repo, &base, &head).await? {
                                return Ok(respond(RespThreadMerge::NotUpdated { project: name.clone() }));
                            }
                            bases.push((name.clone(), project.base_branch.clone(), base, head));
                        }
                        let message = format!("{}\n\nMerman-Thread: {}\n", thread.title, thread.id);
                        let mut merged = vec![];
                        for (name, base_branch, base, head) in bases {
                            if head == base {
                                continue;
                            }
                            let repo = forge.store.store_repo(&name);
                            let merge = git_commit_tree_merge(&forge.git, &repo, &head, [&base, &head], &message).await?;
                            if git_update_ref(&forge.git, &repo, &base_branch, &merge, &base).await.is_err() {
                                return Ok(respond(RespThreadMerge::Raced {
                                    merged: merged,
                                    project: name,
                                }));
                            }
                            git_merge_ff(&forge.git, &dir.join(&name), &merge).await?;
                            merged.push(ThreadMerged {
                                commit: merge,
                                project: name,
                            });
                        }
                        thread.state = ThreadState::Merged;
                        threads_write(forge, &thread, "Merge").await?;
                        if let Some(workspace) = forge.workspaces.lock().await.remove(&req.id) {
                            workspace.workspace_shutdown().await;
                        }
                        for name in thread.projects.keys() {
                            git_worktree_remove(
                                &forge.git,
                                &forge.store.store_repo(name),
                                &dir.join(name),
                                &threads_branch(&req.id),
                            ).await?;
                        }
                        if let Err(e) = std::fs::remove_dir_all(&dir) {
                            forge.log.log_err(loga::WARN, loga::err_with(e.to_string(), ea!(path = dir.display())));
                        }
                        _ = forge.events.send(ForgeEvent::Changed { path: "forge:/projects".to_string() });
                        return Ok(respond(RespThreadMerge::Merged { merged: merged }));
                    },
                }
            }.await;
            inlined
        } {
            Ok(resp) => return handler_json(resp.0),
            Err(e) => return handler_json(ServerResp::err(e.to_string()).0),
        }
    }
    if let Some(rest) = path.strip_prefix(THREAD_PATH) {
        let (id, rest) = rest.split_once('/').unwrap_or((rest, ""));
        let rest = format!("/{}", rest);
        let allowed = match &who {
            Who::Operator => true,
            Who::Token(thread) => thread == id,
            Who::Anonymous => false,
        };
        if !allowed {
            return response_401();
        }
        let workspace = match {
            let forge: &Arc<Forge> = forge;
            let id: &str = id;
            let inlined: Result<Arc<Workspace>, loga::Error> = async {
                let mut workspaces = forge.workspaces.lock().await;
                if let Some(workspace) = workspaces.get(id) {
                    return Ok(workspace.clone());
                }
                let thread = threads_get(forge, id)?;
                if thread.state != ThreadState::Open {
                    return Err(loga::err_with("The thread isn't open", ea!(thread = id)));
                }
                let mut roots = vec![PathBuf::from("/nix/store")];
                for extra in ["/etc/ssl", "/etc/static", "/etc/passwd", "/etc/group", "/etc/nsswitch.conf"] {
                    roots.push(PathBuf::from(extra));
                }
                if let Ok(resolv) = std::fs::canonicalize("/etc/resolv.conf") {
                    roots.push(resolv);
                }
                roots.push(forge.store.dir.join("gitattributes"));
                let mut writable = vec![PathBuf::from("/nix/var/nix/daemon-socket")];
                writable.extend(thread.projects.keys().map(|p| forge.store.store_repo(p)));
                let names =
                    thread
                        .projects
                        .iter()
                        .map(|(name, p)| format!("`{}/` (from `{}`)", name, p.base_branch))
                        .collect::<Vec<_>>();
                let workspace = workspace_new(WorkspaceArgs {
                    ai_sandbox: AiSandbox {
                        credential: Some(Box::new({
                            let db = forge.store.db.clone();
                            let thread = id.to_string();
                            move || {
                                let token = {
                                    let db: &std::sync::Mutex<dbm::Db<rusqlite::Connection>> = &db;
                                    let thread: &str = &thread;
                                    (|| -> Result<String, loga::Error> {
                                        let token = auth_random();
                                        good_query!(
                                            dbm,
                                            "insert into api_token (token, thread, created_ms) values (${string = &token}, ${string = thread}, ${i64 = now_ms()})";
                                            &mut *db.lock().unwrap()
                                        ).map_err(|e| loga::err(e.to_string()))?;
                                        return Ok(token);
                                    })()
                                }?;
                                return Ok(AiCredential {
                                    revoke: Box::new({
                                        let db = db.clone();
                                        let token = token.clone();
                                        move || {
                                            _ = {
                                                let db: &std::sync::Mutex<dbm::Db<rusqlite::Connection>> = &db;
                                                let token: &str = &token;
                                                (|| -> Result<(), loga::Error> {
                                                    good_query!(
                                                        dbm,
                                                        "delete from api_token where token = ${string = token}";
                                                        &mut *db.lock().unwrap()
                                                    ).map_err(|e| loga::err(e.to_string()))?;
                                                    return Ok(());
                                                })()
                                            };
                                        }
                                    }),
                                    token: token,
                                });
                            }
                        })),
                        env: vec![("MERMAN_CONFIG".to_string(), forge.editor_path.to_string_lossy().into_owned())],
                        notify: false,
                        turns: Some(Arc::new(ThreadTurns {
                            forge: Arc::downgrade(forge),
                            id: id.to_string(),
                        })),
                        prompt: format!(
                            " This directory is a thread of work: one git worktree per project, each named after its \
                project and on its own branch `merman/{}` made from a base branch: {}. Projects refer to each \
                other with relative paths (`../other/...`). Don't commit: the forge commits everything in the \
                worktrees at the end of each turn of work, and the user merges the thread from the forge, which \
                only works once each branch contains its base branch's latest commit. To bring a project up to \
                date, run `git merge BASE` in its directory. Files in a syntax merge structurally: a conflict \
                leaves the file as this branch had it and writes `FILE.merman-conflict.json` listing each \
                conflicting element with its base, ours and theirs; resolve by editing the file with \
                `merman-tool set` and deleting the conflict file. `merman-tool show FILE` prints a file's JSON, \
                and git diffs use it.",
                            id,
                            names.join(", ")
                        ),
                        roots: roots,
                        writable: writable,
                    },
                    ai_logs: forge.store.dir.join("ai").join(id),
                    api_url: format!("{}/thread/{}", forge.local_url, id),
                    config: forge.editor.clone(),
                    dir: forge.store.store_thread(id),
                    file: None,
                    history: forge.history.clone(),
                    langserver_logs: forge.store.dir.join("logs").join(id),
                    locations: forge.locations.clone(),
                    log: forge.log.clone(),
                })?;
                workspaces.insert(id.to_string(), workspace.clone());
                return Ok(workspace);
            }.await;
            inlined
        } {
            Ok(w) => w,
            Err(_) => return response_404(),
        };
        if rest == WS_PATH {
            if !hyper_tungstenite::is_upgrade_request(&req) {
                return response_400("Not a websocket request");
            }
            return workspace_ws(&workspace, &mut req);
        }
        if rest == API_PATH {
            let body = match req.into_body().collect().await {
                Ok(b) => b.to_bytes(),
                Err(e) => return response_400(format!("Error reading request body: {}", e)),
            };
            if let Ok(parsed) = serde_json::from_slice::<api::Req>(&body) {
                match parsed {
                    api::Req::Edit(_) |
                    api::Req::Undo(_) |
                    api::Req::Redo(_) |
                    api::Req::FileWrite(_) |
                    api::Req::DocEdit(_) |
                    api::Req::DocStep(_) |
                    api::Req::DocWrite(_) |
                    api::Req::AiSend(_) => {
                        let now = now_ms();
                        let touched = {
                            let mut threads = forge.threads.lock().unwrap();
                            threads.get_mut(id).and_then(|index| {
                                let before = index.updated_ms;
                                index.updated_ms = now;
                                if now - before < 10_000 {
                                    return None;
                                }
                                return Some(index.thread.clone());
                            })
                        };
                        if let Some(thread) = touched {
                            threads_events(forge, &thread);
                        }
                    },
                    _ => { },
                }
            }
            return workspace.workspace_api(&body).await;
        }
        if let Some(export) = rest.strip_prefix(EXPORT_PATH) {
            return workspace.workspace_export(export).await;
        }
        return response_404();
    }
    match (req.method(), path.as_str()) {
        (&Method::GET, "") => return response_200_html(include_bytes!("../static/forge.html").to_vec()),
        (&Method::GET, "/login") => match {
            let forge: &Forge = forge;
            let inlined: Result<Response<Body>, loga::Error> = async {
                let auth = &forge.auth;
                let client = auth_client(auth).await?;
                let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
                let (url, state, nonce) =
                    client
                        .authorize_url(
                            CoreAuthenticationFlow::AuthorizationCode,
                            CsrfToken::new_random,
                            Nonce::new_random,
                        )
                        .add_scope(Scope::new("email".to_string()))
                        .set_pkce_challenge(challenge)
                        .url();
                {
                    let mut logins = auth.logins.lock().unwrap();
                    logins.retain(|_, (_, _, started)| started.elapsed() < Duration::from_secs(600));
                    logins.insert(state.secret().clone(), (verifier, nonce, Instant::now()));
                }
                return Ok(
                    Response::builder()
                        .status(302)
                        .header(LOCATION, url.to_string())
                        .header(SET_COOKIE, auth_cookie_set(auth, LOGIN_COOKIE, state.secret(), 600))
                        .body(body_empty())
                        .unwrap(),
                );
            }.await;
            inlined
        } {
            Ok(r) => return r,
            Err(e) => return response_400(e.to_string()),
        },
        (&Method::GET, "/oidc/callback") => {
            let query = req.uri().query().unwrap_or_default().to_string();
            match {
                let forge: &Forge = forge;
                let headers: &HeaderMap = req.headers();
                let query: &str = &query;
                let inlined: Result<Callback, loga::Error> = async {
                    let auth = &forge.auth;
                    let mut code = None;
                    let mut state = None;
                    for (key, value) in openidconnect::url::form_urlencoded::parse(query.as_bytes()) {
                        match &*key {
                            "code" => code = Some(value.into_owned()),
                            "state" => state = Some(value.into_owned()),
                            _ => { },
                        }
                    }
                    let (Some(code), Some(state)) = (code, state) else {
                        return Err(loga::err("The login callback has no code or state"));
                    };
                    if auth_cookie(headers, LOGIN_COOKIE) != Some(state.as_str()) {
                        return Err(loga::err("The login callback isn't for the login this browser started"));
                    }
                    let Some((verifier, nonce, _)) = auth.logins.lock().unwrap().remove(&state) else {
                        return Err(loga::err("The login expired"));
                    };
                    let client = auth_client(auth).await?;
                    let token =
                        client
                            .exchange_code(AuthorizationCode::new(code))
                            .context("The oidc provider has no token endpoint")?
                            .set_pkce_verifier(verifier)
                            .request_async(&auth.http)
                            .await
                            .map_err(|e| loga::err_with("Error exchanging the login code", ea!(err = e)))?;
                    let id_token = token.id_token().context("The oidc provider sent no id token")?;
                    let claims =
                        id_token
                            .claims(&client.id_token_verifier(), &nonce)
                            .map_err(|e| loga::err_with("The id token isn't valid", ea!(err = e)))?;
                    let Some(email) = claims.email().map(|e| e.as_str().to_string()) else {
                        return Ok(Callback::Refused);
                    };
                    if claims.email_verified() == Some(false) || !auth.allowed_emails.contains(&email) {
                        return Ok(Callback::Refused);
                    }
                    let session = auth_random();
                    let now = now_ms();
                    good_query!(
                        dbm,
                        "insert into session (id, subject, email, created_ms, expires_ms) values (${string = &session}, ${string = claims.subject().as_str()}, ${string = &email}, ${i64 = now}, ${i64 = now + SESSION_MS})";
                        &mut *forge.store.db.lock().unwrap()
                    ).map_err(|e| loga::err(e.to_string()))?;
                    return Ok(
                        Callback::LoggedIn(
                            Response::builder()
                                .status(302)
                                .header(LOCATION, "/")
                                .header(
                                    SET_COOKIE,
                                    auth_cookie_set(auth, SESSION_COOKIE, &session, SESSION_MS / 1000),
                                )
                                .header(SET_COOKIE, auth_cookie_set(auth, LOGIN_COOKIE, "", 0))
                                .body(body_empty())
                                .unwrap(),
                        ),
                    );
                }.await;
                inlined
            } {
                Ok(Callback::LoggedIn(r)) => return r,
                Ok(Callback::Refused) => return response_403(),
                Err(e) => return response_400(e.to_string()),
            }
        },
        (&Method::POST, "/logout") => match {
            let forge: &Forge = forge;
            let headers: &HeaderMap = req.headers();
            (|| -> Result<Response<Body>, loga::Error> {
                if let Some(session) = auth_cookie(headers, SESSION_COOKIE) {
                    good_query!(
                        dbm,
                        "delete from session where id = ${string = session}";
                        &mut *forge.store.db.lock().unwrap()
                    ).map_err(|e| loga::err(e.to_string()))?;
                }
                return Ok(
                    Response::builder()
                        .status(303)
                        .header(LOCATION, "/")
                        .header(SET_COOKIE, auth_cookie_set(&forge.auth, SESSION_COOKIE, "", 0))
                        .body(body_empty())
                        .unwrap(),
                );
            })()
        } {
            Ok(r) => return r,
            Err(e) => return response_400(e.to_string()),
        },
        _ => { },
    }
    return static_response(&path).unwrap_or_else(response_404);
}
