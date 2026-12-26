use {
    crate::{
        Forge,
        auth::{
            Auth,
            SESSION_MS,
            auth_random,
        },
        git::{
            git_blob_read,
            git_branches,
            git_commit_tree_merge,
            git_conflicts,
            git_diff,
            git_head,
            git_index_dirty,
            git_init_bare,
            git_init_commit,
            git_is_ancestor,
            git_merge,
            git_merge_base,
            git_merge_ff,
            git_merge_in_progress,
            git_ok,
            git_rev,
            git_tree_dirty,
            git_tree_list,
            git_update_ref,
            git_worktree_add,
            git_worktree_configure,
            git_worktree_remove,
        },
        store::{
            dbm,
            now_ms,
            store_name_valid,
        },
        threads::{
            threads_build,
            threads_commit,
            threads_events,
            threads_get,
            threads_turn_messages,
            threads_workspace,
            threads_write,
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
            COOKIE,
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
        AiMessage,
        AiRole,
        AiStatus,
        BranchInfo,
        EXPORT_PATH,
        EditorInfo,
        FORGE_API_PATH,
        FORGE_WS_PATH,
        ForgeEvent,
        ForgeEventChanged,
        GithubRepo,
        ProjectConfig,
        ProjectInfo,
        RespBlobRead,
        RespBranchList,
        RespEditorList,
        RespEditorRemove,
        RespEditorSet,
        RespFolderCreate,
        RespForgeStart,
        RespGithubImport,
        RespGithubInfo,
        RespGithubTokenSet,
        RespProjectAll,
        RespProjectCreate,
        RespProjectHidden,
        RespProjectList,
        RespProjectPush,
        RespProjectTagAdd,
        RespProjectTagRemove,
        RespProjectVisibility,
        RespTagList,
        RespThreadAddProject,
        RespThreadCheckpoint,
        RespThreadCreate,
        RespThreadDiff,
        RespThreadHalt,
        RespThreadInfo,
        RespThreadList,
        RespThreadMerge,
        RespThreadMergeBuildFailed,
        RespThreadMergeConflicts,
        RespThreadMergeMerged,
        RespThreadMergeRaced,
        RespThreadRename,
        RespThreadUnhalt,
        RespTreeList,
        THREAD_PATH,
        Thread,
        ThreadBase,
        ThreadDiff,
        ThreadInfo,
        ThreadMerged,
        ThreadParent,
        ThreadProject,
        ThreadProjectState,
        ThreadState,
        TreeEntry,
        TurnKind,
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
        static_response,
        workspace::workspace_ws,
    },
    openidconnect::{
        AuthorizationCode,
        ClientId,
        ClientSecret,
        CsrfToken,
        IssuerUrl,
        Nonce,
        PkceCodeChallenge,
        RedirectUrl,
        Scope,
        TokenResponse,
        core::{
            CoreAuthenticationFlow,
            CoreClient,
            CoreProviderMetadata,
        },
    },
    std::{
        collections::BTreeMap,
        path::Path,
        sync::Arc,
        time::{
            Duration,
            Instant,
        },
    },
    tokio::sync::broadcast,
};

pub async fn handler_handle(forge: &Arc<Forge>, mut req: Request<Incoming>) -> Response<Body> {
    #[derive(PartialEq, Eq)]
    enum Who {
        Anonymous,
        Operator,
        Token(String),
    }

    const SESSION_COOKIE: &str = "forge_session";
    const LOGIN_COOKIE: &str = "forge_login";

    fn auth_cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
        for header in headers.get_all(COOKIE) {
            let Ok(text) = header.to_str() else {
                continue;
            };
            for pair in text.split(';') {
                if let Some((key, value)) = pair.trim().split_once('=') {
                    if key == name {
                        return Some(value);
                    }
                }
            }
        }
        return None;
    }

    fn auth_cookie_set(auth: &Auth, name: &str, value: &str, max_age_s: i64) -> String {
        return format!("{}={}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{}", name, value, max_age_s, if auth.secure {
            "; Secure"
        } else {
            ""
        });
    }

    async fn auth_client(
        auth: &Auth,
    ) -> Result<
        CoreClient<
            openidconnect::EndpointSet,
            openidconnect::EndpointNotSet,
            openidconnect::EndpointNotSet,
            openidconnect::EndpointNotSet,
            openidconnect::EndpointMaybeSet,
            openidconnect::EndpointMaybeSet,
        >,
        loga::Error,
    > {
        let mut provider = auth.provider.lock().await;
        if provider.is_none() {
            let issuer = IssuerUrl::new(auth.issuer.clone()).context("The oidc issuer isn't a url")?;
            *provider =
                Some(
                    CoreProviderMetadata::discover_async(issuer, &auth.http)
                        .await
                        .map_err(|e| loga::err_with("Error discovering the oidc provider", ea!(err = e)))?,
                );
        }
        return Ok(
            CoreClient::from_provider_metadata(
                provider.clone().unwrap(),
                ClientId::new(auth.client_id.clone()),
                Some(ClientSecret::new(auth.client_secret.clone())),
            ).set_redirect_uri(RedirectUrl::new(auth.redirect.clone()).context("The oidc redirect isn't a url")?),
        );
    }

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
                            let all =
                                merman_api::ForgeEvent::Changed(
                                    merman_api::ForgeEventChanged { path: "forge:".to_string() }
                                );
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
        fn handler_json(body: Vec<u8>) -> Response<Body> {
            return Response::builder()
                .status(200)
                .header(CONTENT_TYPE, "application/json")
                .body(body_full(body))
                .unwrap();
        }

        let body = match req.into_body().collect().await {
            Ok(b) => b.to_bytes(),
            Err(e) => return response_400(format!("Error reading request body: {}", e)),
        };
        match {
            let forge: &Arc<Forge> = forge;
            let who: &Who = &who;
            let body: &[u8] = &body;
            let inlined: Result<ServerResp, loga::Error> = async {
                fn threads_branch(id: &str) -> String {
                    return format!("merman/{}", id);
                }

                fn git_auth_config(token: &str) -> String {
                    use base64::Engine;

                    return format!(
                        "http.extraheader=AUTHORIZATION: basic {}",
                        base64::engine::general_purpose::STANDARD.encode(format!("x-access-token:{}", token))
                    );
                }

                fn handler_github_token(forge: &Forge) -> Result<Option<String>, loga::Error> {
                    return good_query_opt!(
                        dbm,
                        "select token from github";
                        &mut *forge.store.db.lock().unwrap()
                    ).map_err(|e| loga::err(e.to_string()));
                }

                fn store_folder_valid(folder: &str) -> bool {
                    return folder.is_empty() || folder.split('/').all(store_name_valid);
                }

                async fn threads_close(forge: &Forge, thread: &mut Thread) -> Result<Option<u64>, loga::Error> {
                    let ai_turn = forge.ai_turns.lock().unwrap().remove(&thread.id);
                    let (kind, messages) = match ai_turn {
                        Some(ai_turn) => (TurnKind::Ai, threads_turn_messages(&ai_turn.log, ai_turn.skip)?),
                        None => (TurnKind::Manual, vec![]),
                    };
                    return threads_commit(forge, thread, kind, messages, None).await;
                }

                fn threads_target(forge: &Forge, thread: &Thread) -> Option<String> {
                    let threads = forge.threads.lock().unwrap();
                    let mut parent = thread.parent.as_ref().map(|p| p.thread.clone());
                    while let Some(id) = parent {
                        let Some(index) = threads.get(&id) else {
                            return None;
                        };
                        if index.thread.state == ThreadState::Open {
                            return Some(id);
                        }
                        parent = index.thread.parent.as_ref().map(|p| p.thread.clone());
                    }
                    return None;
                }

                async fn threads_working(forge: &Forge, id: &str) -> Option<String> {
                    if forge.building.lock().unwrap().contains(id) {
                        return Some("build".to_string());
                    }
                    let workspace = forge.workspaces.lock().await.get(id).cloned();
                    if let Some(workspace) = workspace {
                        if workspace.ai.state.lock().await.status == AiStatus::Thinking {
                            return Some("ai".to_string());
                        }
                    }
                    return None;
                }

                async fn threads_worktree_add(
                    forge: &Forge,
                    id: &str,
                    project: &str,
                    commit: Option<&str>,
                ) -> Result<(), loga::Error> {
                    let worktree = forge.store.store_thread(id).join(project);
                    git_worktree_add(
                        &forge.git,
                        &forge.store.store_repo(project),
                        &threads_branch(id),
                        commit,
                        &worktree,
                    ).await?;
                    git_worktree_configure(&forge.git, &forge.store.dir, &worktree).await?;
                    return Ok(());
                }

                fn threads_rev(forge: &Forge, project: &str, rev: &str) -> Result<String, loga::Error> {
                    let Some(rest) = rev.strip_prefix("thread:") else {
                        return Ok(rev.to_string());
                    };
                    let (id, turn) = rest.split_once(':').context_with("Not a thread turn", ea!(rev = rev))?;
                    let turn = turn.parse::<usize>().ok().context_with("Not a thread turn", ea!(rev = rev))?;
                    let thread = threads_get(forge, id)?;
                    let Some(base) = thread.projects.get(project) else {
                        return Err(
                            loga::err_with(
                                "The thread doesn't include the project",
                                ea!(thread = id, project = project),
                            ),
                        );
                    };
                    if turn == 0 {
                        return Ok(base.base_commit.clone());
                    }
                    let Some(turn) = thread.turns.get(turn - 1) else {
                        return Err(loga::err_with("There's no such turn", ea!(thread = id, turn = turn)));
                    };
                    return Ok(turn.commits.get(project).unwrap_or(&base.base_commit).clone());
                }

                async fn handler_marks_reload(forge: &Forge) -> Result<(), loga::Error> {
                    let workspaces = forge.workspaces.lock().await.values().cloned().collect::<Vec<_>>();
                    for workspace in workspaces {
                        workspace.workspace_marks_reload()?;
                    }
                    return Ok(());
                }

                fn handler_path_valid(path: &str) -> bool {
                    return path.is_empty() ||
                        path.split('/').all(|c| !c.is_empty() && c != "." && c != ".." && !c.contains('\0'));
                }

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
                        let (projects, folders, project_tags) = {
                            let mut db = forge.store.db.lock().unwrap();
                            let projects = good_query_many!(
                                dbm,
                                "select name, folder, public, hidden from project order by name";
                                &mut *db
                            ).map_err(|e| loga::err(e.to_string()))?;
                            let folders = good_query_many!(
                                dbm,
                                "select path from folder";
                                &mut *db
                            ).map_err(|e| loga::err(e.to_string()))?;
                            let project_tags = good_query_many!(
                                dbm,
                                "select project, tag from project_tag order by tag";
                                &mut *db
                            ).map_err(|e| loga::err(e.to_string()))?;
                            (projects, folders, project_tags)
                        };
                        let mut tags = std::collections::HashMap::<String, Vec<String>>::new();
                        for row in project_tags {
                            tags.entry(row.project).or_default().push(row.tag);
                        }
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
                            let visible = project.hidden == 0 && (project.public != 0 || *who == Who::Operator);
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
                                tags: tags.remove(&project.name).unwrap_or_default(),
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
                        let remote = good_query_opt!(
                            dbm,
                            "select remote from project where name = ${string = &req.project}";
                            &mut *forge.store.db.lock().unwrap()
                        ).map_err(|e| loga::err(e.to_string()))?.filter(|r| !r.is_empty());
                        let tags = good_query_many!(
                            dbm,
                            "select tag from project_tag where project = ${string = &req.project} order by tag";
                            &mut *forge.store.db.lock().unwrap()
                        ).map_err(|e| loga::err(e.to_string()))?;
                        return Ok(respond(RespBranchList {
                            branches: branches.into_iter().map(|b| BranchInfo {
                                commit: b.commit,
                                name: b.name,
                                time_ms: b.time_ms,
                            }).collect(),
                            remote: if *who == Who::Operator {
                                remote
                            } else {
                                None
                            },
                            tags: tags,
                        }));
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
                            "insert into project (name, folder, public, created_ms, hidden, remote) values (${string = &req.name}, ${string = &req.folder}, 0, ${i64 = now_ms()}, 0, '')";
                            &mut *forge.store.db.lock().unwrap()
                        ).map_err(|e| loga::err(e.to_string()))?;
                        _ =
                            forge
                                .events
                                .send(
                                    merman_api::ForgeEvent::Changed(
                                        merman_api::ForgeEventChanged { path: "forge:/projects".to_string() },
                                    ),
                                );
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
                                .send(
                                    merman_api::ForgeEvent::Changed(
                                        merman_api::ForgeEventChanged { path: "forge:/projects".to_string() },
                                    ),
                                );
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
                                .send(
                                    merman_api::ForgeEvent::Changed(
                                        merman_api::ForgeEventChanged { path: "forge:/projects".to_string() },
                                    ),
                                );
                        return Ok(respond(RespProjectVisibility {}));
                    },
                    ServerReq::ProjectHidden(respond, req) => {
                        operator()?;
                        good_query!(
                            dbm,
                            "update project set hidden = ${i64 = req.hidden as i64} where name = ${string = &req.name}";
                            &mut *forge.store.db.lock().unwrap()
                        ).map_err(|e| loga::err(e.to_string()))?;
                        for path in ["forge:/projects", "forge:/configuration/projects"] {
                            _ =
                                forge
                                    .events
                                    .send(
                                        merman_api::ForgeEvent::Changed(
                                            merman_api::ForgeEventChanged { path: path.to_string() },
                                        ),
                                    );
                        }
                        return Ok(respond(RespProjectHidden {}));
                    },
                    ServerReq::ProjectAll(respond, _) => {
                        operator()?;
                        let projects = good_query_many!(
                            dbm,
                            "select name, hidden, remote from project order by name";
                            &mut *forge.store.db.lock().unwrap()
                        ).map_err(|e| loga::err(e.to_string()))?;
                        return Ok(respond(RespProjectAll { projects: projects.into_iter().map(|p| ProjectConfig {
                            hidden: p.hidden != 0,
                            name: p.name,
                            remote: Some(p.remote).filter(|r| !r.is_empty()),
                        }).collect() }));
                    },
                    ServerReq::ProjectPush(respond, req) => {
                        operator()?;
                        let remote = good_query_opt!(
                            dbm,
                            "select remote from project where name = ${string = &req.project}";
                            &mut *forge.store.db.lock().unwrap()
                        ).map_err(|e| loga::err(e.to_string()))?;
                        match remote {
                            Some(remote) if !remote.is_empty() => { },
                            Some(_) => return Err(
                                loga::err_with(
                                    "The project wasn't imported from github, there's nowhere to push",
                                    ea!(project = req.project),
                                ),
                            ),
                            None => return Err(
                                loga::err_with("There's no such project", ea!(project = req.project)),
                            ),
                        }
                        let token = handler_github_token(forge)?;
                        let mut args = vec![];
                        let auth = token.as_deref().map(git_auth_config);
                        if let Some(auth) = &auth {
                            args.push("-c");
                            args.push(auth);
                        }
                        let refspec = format!("refs/heads/{}:refs/heads/{}", req.branch, req.branch);
                        args.extend(["push", "-q", "origin", &refspec]);
                        git_ok(&forge.git, &forge.store.store_repo(&req.project), &args).await?;
                        return Ok(respond(RespProjectPush {}));
                    },
                    ServerReq::ProjectTagAdd(respond, req) => {
                        operator()?;
                        handler_visible(forge, who, &req.project)?;
                        if req.tag.is_empty() || req.tag.len() > 100 || req.tag.trim() != req.tag ||
                            req.tag.chars().any(char::is_control) {
                            return Err(loga::err_with("Not a valid tag", ea!(tag = req.tag)));
                        }
                        good_query!(
                            dbm,
                            "insert into project_tag (project, tag) values (${string = &req.project}, ${string = &req.tag}) on conflict do nothing";
                            &mut *forge.store.db.lock().unwrap()
                        ).map_err(|e| loga::err(e.to_string()))?;
                        for path in [
                            "forge:/projects".to_string(),
                            "forge:/tags".to_string(),
                            format!("forge:/tags/project/{}", req.project),
                        ] {
                            _ =
                                forge
                                    .events
                                    .send(
                                        merman_api::ForgeEvent::Changed(merman_api::ForgeEventChanged { path: path }),
                                    );
                        }
                        return Ok(respond(RespProjectTagAdd {}));
                    },
                    ServerReq::ProjectTagRemove(respond, req) => {
                        operator()?;
                        good_query!(
                            dbm,
                            "delete from project_tag where project = ${string = &req.project} and tag = ${string = &req.tag}";
                            &mut *forge.store.db.lock().unwrap()
                        ).map_err(|e| loga::err(e.to_string()))?;
                        for path in [
                            "forge:/projects".to_string(),
                            "forge:/tags".to_string(),
                            format!("forge:/tags/project/{}", req.project),
                        ] {
                            _ =
                                forge
                                    .events
                                    .send(
                                        merman_api::ForgeEvent::Changed(merman_api::ForgeEventChanged { path: path }),
                                    );
                        }
                        return Ok(respond(RespProjectTagRemove {}));
                    },
                    ServerReq::TagList(respond, _) => {
                        let (projects, project_tags) = {
                            let mut db = forge.store.db.lock().unwrap();
                            let projects = good_query_many!(
                                dbm,
                                "select name, public, hidden from project";
                                &mut *db
                            ).map_err(|e| loga::err(e.to_string()))?;
                            let project_tags = good_query_many!(
                                dbm,
                                "select project, tag from project_tag";
                                &mut *db
                            ).map_err(|e| loga::err(e.to_string()))?;
                            (projects, project_tags)
                        };
                        let visible =
                            projects
                                .into_iter()
                                .filter(|p| p.hidden == 0 && (p.public != 0 || *who == Who::Operator))
                                .map(|p| p.name)
                                .collect::<std::collections::HashSet<_>>();
                        let tags =
                            project_tags
                                .into_iter()
                                .filter(|t| visible.contains(&t.project))
                                .map(|t| t.tag)
                                .collect::<std::collections::BTreeSet<_>>();
                        return Ok(respond(RespTagList { tags: tags.into_iter().collect() }));
                    },
                    ServerReq::EditorList(respond, _) => {
                        operator()?;
                        let editors = forge.history.history_editors()?;
                        let threads_dir = forge.store.dir.join("threads");
                        let threads = forge.threads.lock().unwrap();
                        return Ok(respond(RespEditorList { editors: editors.into_iter().map(|e| EditorInfo {
                            disabled: e.disabled,
                            display: match Path::new(&e.path).strip_prefix(&threads_dir) {
                                Ok(rest) => {
                                    let rest = rest.to_string_lossy();
                                    match rest.split_once('/') {
                                        Some((id, file)) => format!("{}: {}", match threads.get(id) {
                                            Some(t) => t.thread.title.clone(),
                                            None => format!("gone thread {}", id),
                                        }, file),
                                        None => rest.into_owned(),
                                    }
                                },
                                Err(_) => e.path.clone(),
                            },
                            path: e.path,
                        }).collect() }));
                    },
                    ServerReq::EditorSet(respond, req) => {
                        operator()?;
                        forge.history.history_editor_disable(&req.path, req.disabled)?;
                        handler_marks_reload(forge).await?;
                        _ =
                            forge
                                .events
                                .send(
                                    merman_api::ForgeEvent::Changed(
                                        merman_api::ForgeEventChanged {
                                            path: "forge:/configuration/editors".to_string(),
                                        },
                                    ),
                                );
                        return Ok(respond(RespEditorSet {}));
                    },
                    ServerReq::EditorRemove(respond, req) => {
                        operator()?;
                        forge.history.history_editor_remove(&req.path)?;
                        handler_marks_reload(forge).await?;
                        _ =
                            forge
                                .events
                                .send(
                                    merman_api::ForgeEvent::Changed(
                                        merman_api::ForgeEventChanged {
                                            path: "forge:/configuration/editors".to_string(),
                                        },
                                    ),
                                );
                        return Ok(respond(RespEditorRemove {}));
                    },
                    ServerReq::GithubInfo(respond, _) => {
                        operator()?;
                        let token = handler_github_token(forge)?;
                        let mut repos = vec![];
                        if let Some(token) = &token {
                            let imported =
                                good_query_many!(
                                    dbm,
                                    "select remote from project where remote != ''";
                                    &mut *forge.store.db.lock().unwrap()
                                )
                                    .map_err(|e| loga::err(e.to_string()))?
                                    .into_iter()
                                    .collect::<std::collections::BTreeSet<_>>();
                            let mut page = 1;
                            loop {
                                #[derive(serde::Deserialize)]
                                struct GithubRepoJson {
                                    full_name: String,
                                }

                                let response =
                                    forge
                                        .http
                                        .get("https://api.github.com/user/repos")
                                        .query(
                                            &[
                                                ("per_page", "100"),
                                                ("page", &page.to_string()),
                                                ("sort", "full_name"),
                                            ],
                                        )
                                        .header("Accept", "application/vnd.github+json")
                                        .header("X-GitHub-Api-Version", "2022-11-28")
                                        .bearer_auth(token)
                                        .send()
                                        .await
                                        .context("Error listing github repositories")?;
                                let status = response.status();
                                let body = response.bytes().await.context("Error reading github's repository list")?;
                                if !status.is_success() {
                                    return Err(
                                        loga::err_with(
                                            "Github refused to list repositories",
                                            ea!(status = status, body = String::from_utf8_lossy(&body)),
                                        ),
                                    );
                                }
                                let listed =
                                    serde_json::from_slice::<Vec<GithubRepoJson>>(
                                        &body,
                                    ).context("Error parsing github's repository list")?;
                                let count = listed.len();
                                for repo in listed {
                                    repos.push(GithubRepo {
                                        imported: imported.contains(&repo.full_name),
                                        full_name: repo.full_name,
                                    });
                                }
                                if count < 100 {
                                    break;
                                }
                                page += 1;
                            }
                        }
                        return Ok(respond(RespGithubInfo {
                            repos: repos,
                            token: token.is_some(),
                        }));
                    },
                    ServerReq::GithubTokenSet(respond, req) => {
                        operator()?;
                        let mut db = forge.store.db.lock().unwrap();
                        good_query!(
                            dbm,
                            "delete from github";
                            &mut *db
                        ).map_err(|e| loga::err(e.to_string()))?;
                        if let Some(token) = req.token.as_deref().map(|t| t.trim()).filter(|t| !t.is_empty()) {
                            good_query!(
                                dbm,
                                "insert into github (token) values (${string = token})";
                                &mut *db
                            ).map_err(|e| loga::err(e.to_string()))?;
                        }
                        drop(db);
                        _ =
                            forge
                                .events
                                .send(
                                    merman_api::ForgeEvent::Changed(
                                        merman_api::ForgeEventChanged {
                                            path: "forge:/configuration/github".to_string(),
                                        },
                                    ),
                                );
                        return Ok(respond(RespGithubTokenSet {}));
                    },
                    ServerReq::GithubImport(respond, req) => {
                        operator()?;
                        let repo = req.repo.trim().trim_end_matches(".git");
                        let Some((owner, name)) = repo.split_once('/') else {
                            return Err(loga::err_with("Name the repository as owner/name", ea!(repo = req.repo)));
                        };
                        if owner.is_empty() || !owner.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') ||
                            !store_name_valid(name) {
                            return Err(loga::err_with("Not a github repository name", ea!(repo = req.repo)));
                        }
                        let _lock = forge.threads_lock.lock().await;
                        let exists = good_query_opt!(
                            dbm,
                            "select rowid from project where name = ${string = name}";
                            &mut *forge.store.db.lock().unwrap()
                        ).map_err(|e| loga::err(e.to_string()))?;
                        if exists.is_some() {
                            return Err(loga::err_with("A project with this name already exists", ea!(name = name)));
                        }
                        let token = handler_github_token(forge)?;
                        let repo_path = forge.store.store_repo(name);
                        let url = format!("https://github.com/{}.git", repo);
                        let mut args = vec![];
                        let auth = token.as_deref().map(git_auth_config);
                        if let Some(auth) = &auth {
                            args.push("-c");
                            args.push(auth);
                        }
                        args.extend(["clone", "-q", "--bare", &url]);
                        let dest = repo_path.to_string_lossy().into_owned();
                        args.push(&dest);
                        git_ok(&forge.git, repo_path.parent().unwrap(), &args).await?;
                        good_query!(
                            dbm,
                            "insert into project (name, folder, public, created_ms, hidden, remote) values (${string = name}, '', 0, ${i64 = now_ms()}, 0, ${string = repo})";
                            &mut *forge.store.db.lock().unwrap()
                        ).map_err(|e| loga::err(e.to_string()))?;
                        for path in ["forge:/projects", "forge:/configuration/github"] {
                            _ =
                                forge
                                    .events
                                    .send(
                                        merman_api::ForgeEvent::Changed(
                                            merman_api::ForgeEventChanged { path: path.to_string() },
                                        ),
                                    );
                        }
                        return Ok(respond(RespGithubImport { name: name.to_string() }));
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
                            let working = threads_working(forge, &thread.id).await;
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
                        let working = threads_working(forge, &req.id).await;
                        let mut projects = vec![];
                        if thread.state == ThreadState::Open {
                            for (name, project) in &thread.projects {
                                let repo = forge.store.store_repo(name);
                                let worktree = dir.join(name);
                                let head = git_head(&forge.git, &worktree).await?;
                                let base = git_rev(&forge.git, &repo, &project.base_branch).await?;
                                let committed =
                                    thread
                                        .turns
                                        .last()
                                        .and_then(|t| t.commits.get(name))
                                        .unwrap_or(&project.base_commit);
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
                        let (parent, ai_fork) = match req.base {
                            ThreadBase::Main(main) => {
                                let row = good_query_opt!(
                                    dbm,
                                    "select rowid from project where name = ${string = &main.project}";
                                    &mut *forge.store.db.lock().unwrap()
                                ).map_err(|e| loga::err(e.to_string()))?;
                                if row.is_none() {
                                    return Err(
                                        loga::err_with("There's no such project", ea!(project = main.project)),
                                    );
                                }
                                let commit =
                                    git_rev(&forge.git, &forge.store.store_repo(&main.project), &main.branch)
                                        .await
                                        .context_with(
                                            "There's no such branch",
                                            ea!(project = main.project, branch = main.branch),
                                        )?;
                                projects.insert(main.project, ThreadProject {
                                    added_turn: 1,
                                    base_branch: main.branch,
                                    base_commit: commit,
                                });
                                (None, None)
                            },
                            ThreadBase::Turn(base) => {
                                let parent = threads_get(forge, &base.thread)?;
                                if base.turn == 0 || base.turn as usize > parent.turns.len() {
                                    return Err(
                                        loga::err_with(
                                            "There's no such turn",
                                            ea!(thread = base.thread, turn = base.turn),
                                        ),
                                    );
                                }
                                let at = &parent.turns[base.turn as usize - 1];
                                for (name, project) in &parent.projects {
                                    if project.added_turn > base.turn {
                                        continue;
                                    }
                                    projects.insert(name.clone(), ThreadProject {
                                        added_turn: 1,
                                        base_branch: project.base_branch.clone(),
                                        base_commit: at.commits.get(name).unwrap_or(&project.base_commit).clone(),
                                    });
                                }
                                (Some(ThreadParent {
                                    thread: base.thread,
                                    turn: base.turn,
                                }), parent.ai_session.clone())
                            },
                        };
                        let id = uuid::Uuid::new_v4().to_string();
                        let number = forge.threads.lock().unwrap().len() + 1;
                        let thread = Thread {
                            ai_fork: ai_fork,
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
                                threads_worktree_add(forge, &id, name, Some(&project.base_commit)).await?;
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
                                        Some(&threads_branch(&id)),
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
                                forge
                                    .log
                                    .log_err(loga::WARN, loga::err_with(e.to_string(), ea!(path = dir.display())));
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
                        threads_worktree_add(forge, &req.id, &req.project, Some(&commit)).await?;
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
                        let mut thread = threads_get(forge, &req.id)?;
                        let workspace = forge.workspaces.lock().await.get(req.id.as_str()).cloned();
                        if let Some(workspace) = &workspace {
                            if workspace.ai.state.lock().await.status == AiStatus::Thinking {
                                return Err(loga::err("Claude is working; wait for it or cancel it first"));
                            }
                        }
                        let note = req.note.trim();
                        let messages = if note.is_empty() {
                            vec![]
                        } else {
                            vec![AiMessage {
                                role: AiRole::User,
                                text: note.to_string(),
                                time: now_ms() as u64,
                            }]
                        };
                        return Ok(
                            respond(
                                RespThreadCheckpoint {
                                    turn: threads_commit(forge, &mut thread, TurnKind::Manual, messages, None).await?,
                                },
                            ),
                        );
                    },
                    ServerReq::ThreadMerge(respond, req) => {
                        operator()?;
                        let _lock = forge.threads_lock.lock().await;
                        let mut thread = threads_get(forge, &req.id)?;
                        if thread.state != ThreadState::Open {
                            return Err(loga::err_with("The thread isn't open", ea!(thread = req.id)));
                        }
                        let target = threads_target(forge, &thread);
                        let mut target_thread = match &target {
                            Some(id) => Some(threads_get(forge, id)?),
                            None => None,
                        };
                        for id in std::iter::once(&req.id).chain(target.iter()) {
                            let workspace = forge.workspaces.lock().await.get(id).cloned();
                            if let Some(workspace) = workspace {
                                if workspace.ai.state.lock().await.status == AiStatus::Thinking ||
                                    workspace.locks.locks_any() {
                                    return Ok(respond(RespThreadMerge::Busy));
                                }
                            }
                        }
                        let dir = forge.store.store_thread(&req.id);
                        threads_close(forge, &mut thread).await?;
                        if let Some(t) = &mut target_thread {
                            threads_close(forge, t).await?;
                        }
                        let target_name = match &target_thread {
                            Some(t) => format!("thread {}", t.title),
                            None => "main".to_string(),
                        };
                        let mut targets = vec![];
                        let mut updated = vec![];
                        for (name, project) in &thread.projects {
                            let repo = forge.store.store_repo(name);
                            let target_commit = match &target_thread {
                                Some(t) if t.projects.contains_key(name) => git_head(
                                    &forge.git,
                                    &forge.store.store_thread(&t.id).join(name),
                                ).await?,
                                Some(_) => project.base_commit.clone(),
                                None => git_rev(&forge.git, &repo, &project.base_branch).await?,
                            };
                            let head = git_head(&forge.git, &dir.join(name)).await?;
                            if !git_is_ancestor(&forge.git, &repo, &target_commit, &head).await? {
                                let message =
                                    format!("Merge {} into {}\n\nMerman-Thread: {}\n", target_name, name, req.id);
                                if !git_merge(&forge.git, &dir.join(name), &target_commit, &message).await? {
                                    return Ok(respond(RespThreadMerge::Conflicts(RespThreadMergeConflicts {
                                        files: git_conflicts(&forge.git, &dir.join(name)).await?,
                                        project: name.clone(),
                                    })));
                                }
                                updated.push(name.clone());
                            }
                            targets.push((name.clone(), target_commit));
                        }
                        if updated.is_empty() {
                            if let Some(build) = thread.turns.last().and_then(|t| t.build.as_ref()) {
                                if !build.passed {
                                    return Ok(
                                        respond(
                                            RespThreadMerge::BuildFailed(
                                                RespThreadMergeBuildFailed { errors: build.errors.clone() },
                                            ),
                                        ),
                                    );
                                }
                            }
                        }
                        let workspace = threads_workspace(forge, &req.id).await?;
                        let build = threads_build(forge, &thread, &workspace).await;
                        let messages = if updated.is_empty() {
                            vec![]
                        } else {
                            vec![AiMessage {
                                role: AiRole::System,
                                text: format!("Merged {} into {}", target_name, updated.join(", ")),
                                time: now_ms() as u64,
                            }]
                        };
                        let passed = build.passed;
                        let errors = build.errors.clone();
                        threads_commit(forge, &mut thread, TurnKind::Merge, messages, Some(build)).await?;
                        if !passed {
                            return Ok(
                                respond(RespThreadMerge::BuildFailed(RespThreadMergeBuildFailed { errors: errors })),
                            );
                        }
                        let message = format!("{}\n\nMerman-Thread: {}\n", thread.title, thread.id);
                        let mut merged = vec![];
                        match &mut target_thread {
                            Some(t) => {
                                let tdir = forge.store.store_thread(&t.id);
                                let mut added = false;
                                for (name, target_commit) in &targets {
                                    let head = git_head(&forge.git, &dir.join(name)).await?;
                                    if !t.projects.contains_key(name) {
                                        t.projects.insert(name.clone(), ThreadProject {
                                            added_turn: t.turns.len() as u64 + 1,
                                            base_branch: thread.projects[name].base_branch.clone(),
                                            base_commit: thread.projects[name].base_commit.clone(),
                                        });
                                        threads_worktree_add(forge, &t.id, name, Some(&head)).await?;
                                        added = true;
                                        merged.push(ThreadMerged {
                                            commit: head,
                                            project: name.clone(),
                                        });
                                        continue;
                                    }
                                    if head == *target_commit {
                                        continue;
                                    }
                                    let merge =
                                        git_commit_tree_merge(
                                            &forge.git,
                                            &forge.store.store_repo(name),
                                            &head,
                                            [target_commit, &head],
                                            &message,
                                        ).await?;
                                    git_merge_ff(&forge.git, &tdir.join(name), &merge).await?;
                                    merged.push(ThreadMerged {
                                        commit: merge,
                                        project: name.clone(),
                                    });
                                }
                                if added {
                                    if let Some(workspace) = forge.workspaces.lock().await.remove(&t.id) {
                                        workspace.workspace_shutdown().await;
                                    }
                                }
                                threads_commit(forge, t, TurnKind::Merge, vec![AiMessage {
                                    role: AiRole::System,
                                    text: format!("Merged thread {} ({})", thread.title, thread.id),
                                    time: now_ms() as u64,
                                }], None).await?;
                            },
                            None => {
                                for (name, target_commit) in &targets {
                                    let head = git_head(&forge.git, &dir.join(name)).await?;
                                    if head == *target_commit {
                                        continue;
                                    }
                                    let repo = forge.store.store_repo(name);
                                    let merge =
                                        git_commit_tree_merge(
                                            &forge.git,
                                            &repo,
                                            &head,
                                            [target_commit, &head],
                                            &message,
                                        ).await?;
                                    if git_update_ref(
                                        &forge.git,
                                        &repo,
                                        &thread.projects[name].base_branch,
                                        &merge,
                                        target_commit,
                                    )
                                        .await
                                        .is_err() {
                                        return Ok(respond(RespThreadMerge::Raced(RespThreadMergeRaced {
                                            merged: merged,
                                            project: name.clone(),
                                        })));
                                    }
                                    merged.push(ThreadMerged {
                                        commit: merge,
                                        project: name.clone(),
                                    });
                                }
                            },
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
                                Some(&threads_branch(&req.id)),
                            ).await?;
                        }
                        if let Err(e) = std::fs::remove_dir_all(&dir) {
                            forge.log.log_err(loga::WARN, loga::err_with(e.to_string(), ea!(path = dir.display())));
                        }
                        _ =
                            forge
                                .events
                                .send(
                                    ForgeEvent::Changed(ForgeEventChanged { path: "forge:/projects".to_string() }),
                                );
                        return Ok(respond(RespThreadMerge::Merged(RespThreadMergeMerged {
                            merged: merged,
                            target: target,
                        })));
                    },
                    ServerReq::ThreadHalt(respond, req) => {
                        operator()?;
                        let _lock = forge.threads_lock.lock().await;
                        let mut thread = threads_get(forge, &req.id)?;
                        if thread.state != ThreadState::Open {
                            return Err(loga::err_with("The thread isn't open", ea!(thread = req.id)));
                        }
                        let dir = forge.store.store_thread(&req.id);
                        for name in thread.projects.keys() {
                            let conflicts = git_conflicts(&forge.git, &dir.join(name)).await?;
                            if !conflicts.is_empty() {
                                return Err(
                                    loga::err_with(
                                        "Resolve the project's merge conflicts before halting",
                                        ea!(project = name, files = conflicts.join(", ")),
                                    ),
                                );
                            }
                        }
                        if let Some(workspace) = forge.workspaces.lock().await.remove(&req.id) {
                            workspace.workspace_shutdown().await;
                        }
                        threads_close(forge, &mut thread).await?;
                        thread.state = ThreadState::Halted;
                        threads_write(forge, &thread, "Halt").await?;
                        for name in thread.projects.keys() {
                            git_worktree_remove(
                                &forge.git,
                                &forge.store.store_repo(name),
                                &dir.join(name),
                                None,
                            ).await?;
                        }
                        if let Err(e) = std::fs::remove_dir_all(&dir) {
                            forge.log.log_err(loga::WARN, loga::err_with(e.to_string(), ea!(path = dir.display())));
                        }
                        return Ok(respond(RespThreadHalt {}));
                    },
                    ServerReq::ThreadUnhalt(respond, req) => {
                        operator()?;
                        let _lock = forge.threads_lock.lock().await;
                        let mut thread = threads_get(forge, &req.id)?;
                        if thread.state != ThreadState::Halted {
                            return Err(loga::err_with("The thread isn't halted", ea!(thread = req.id)));
                        }
                        let dir = forge.store.store_thread(&req.id);
                        std::fs::create_dir_all(
                            &dir,
                        ).context_with("Error creating the thread directory", ea!(path = dir.display()))?;
                        for name in thread.projects.keys() {
                            threads_worktree_add(forge, &req.id, name, None).await?;
                        }
                        thread.state = ThreadState::Open;
                        threads_write(forge, &thread, "Unhalt").await?;
                        return Ok(respond(RespThreadUnhalt {}));
                    },
                    ServerReq::ThreadDiff(respond, req) => {
                        operator()?;
                        let thread = threads_get(forge, &req.id)?;
                        let dir = forge.store.store_thread(&req.id);
                        let mut projects = vec![];
                        match req.turn {
                            None => {
                                let target = match threads_target(forge, &thread) {
                                    Some(id) => Some(threads_get(forge, &id)?),
                                    None => None,
                                };
                                for (name, project) in &thread.projects {
                                    let repo = forge.store.store_repo(name);
                                    let head = match thread.state {
                                        ThreadState::Open => git_head(&forge.git, &dir.join(name)).await?,
                                        ThreadState::Halted => git_rev(
                                            &forge.git,
                                            &repo,
                                            &threads_branch(&req.id),
                                        ).await?,
                                        ThreadState::Merged => thread
                                            .turns
                                            .last()
                                            .and_then(|t| t.commits.get(name))
                                            .unwrap_or(&project.base_commit)
                                            .clone(),
                                    };
                                    let from = if thread.state == ThreadState::Merged {
                                        project.base_commit.clone()
                                    } else {
                                        let target_commit = match &target {
                                            Some(t) if t.projects.contains_key(name) => git_head(
                                                &forge.git,
                                                &forge.store.store_thread(&t.id).join(name),
                                            ).await?,
                                            Some(_) => project.base_commit.clone(),
                                            None => git_rev(&forge.git, &repo, &project.base_branch).await?,
                                        };
                                        git_merge_base(&forge.git, &repo, &target_commit, &head).await?
                                    };
                                    projects.push(ThreadDiff {
                                        project: name.clone(),
                                        text: git_diff(&forge.git, &repo, &forge.store.dir, &from, &head).await?,
                                    });
                                }
                            },
                            Some(turn) => {
                                if turn == 0 || turn as usize > thread.turns.len() {
                                    return Err(
                                        loga::err_with("There's no such turn", ea!(thread = req.id, turn = turn)),
                                    );
                                }
                                let at = &thread.turns[turn as usize - 1];
                                for (name, project) in &thread.projects {
                                    if project.added_turn > turn {
                                        continue;
                                    }
                                    let from = if project.added_turn == turn {
                                        &project.base_commit
                                    } else {
                                        thread.turns[turn as usize - 2]
                                            .commits
                                            .get(name)
                                            .unwrap_or(&project.base_commit)
                                    };
                                    let to = at.commits.get(name).unwrap_or(&project.base_commit);
                                    projects.push(ThreadDiff {
                                        project: name.clone(),
                                        text: git_diff(
                                            &forge.git,
                                            &forge.store.store_repo(name),
                                            &forge.store.dir,
                                            from,
                                            to,
                                        ).await?,
                                    });
                                }
                            },
                        }
                        return Ok(respond(RespThreadDiff { projects: projects }));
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
        let workspace = match threads_workspace(forge, id).await {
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
            enum Callback {
                LoggedIn(Response<Body>),
                Refused,
            }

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
