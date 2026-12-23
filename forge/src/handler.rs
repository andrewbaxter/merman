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
        builds::{
            builds_exists,
            builds_projects,
            builds_touch,
        },
        git::{
            Git,
            git_blob_read,
            git_branches,
            git_commit,
            git_commit_tree_merge,
            git_head,
            git_index_dirty,
            git_init_bare,
            git_init_commit,
            git_is_ancestor,
            git_merge_ff,
            git_merge_in_progress,
            git_ok,
            git_rev,
            git_tree_dirty,
            git_tree_list,
            git_update_ref,
            git_worktree_add,
        },
        store::{
            dbm,
            now_ms,
            store_folder_valid,
            store_name_valid,
        },
    },
    futures::{
        SinkExt,
        StreamExt,
    },
    good_ormning::sqlite::{
        good_query,
        good_query_many,
        good_query_one,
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
        BUILD_PATH,
        BranchInfo,
        BuildInfo,
        BuildProject,
        BuildProjectState,
        EXPORT_PATH,
        FORGE_API_PATH,
        FORGE_WS_PATH,
        ForgeEvent,
        Landed,
        ProjectInfo,
        RespBlobRead,
        RespBranchList,
        RespBuildCreate,
        RespBuildInfo,
        RespBuildLand,
        RespBuildList,
        RespFolderCreate,
        RespForgeStart,
        RespProjectCreate,
        RespProjectList,
        RespProjectVisibility,
        RespTreeList,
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

pub async fn handler_handle(forge: &Forge, mut req: Request<Incoming>) -> Response<Body> {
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
                    "select build from api_token where token = ${string = token.trim()}";
                    &mut *forge.store.db.lock().unwrap()
                );
                if let Ok(Some(build)) = row {
                    return Who::Token(build);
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
                                &req.rev,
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
                                &req.rev,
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
                        let _land = forge.land.lock().await;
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
                    ServerReq::BuildList(respond, _) => {
                        operator()?;
                        return Ok(respond(RespBuildList { builds: {
                            let forge: &Forge = forge;
                            (|| -> Result<Vec<BuildInfo>, loga::Error> {
                                let rows = good_query_many!(
                                    dbm,
                                    "select id, updated_ms from build order by updated_ms desc";
                                    &mut *forge.store.db.lock().unwrap()
                                ).map_err(|e| loga::err(e.to_string()))?;
                                let mut builds = vec![];
                                for row in rows {
                                    builds.push(BuildInfo {
                                        projects: builds_projects(forge, &row.id)?,
                                        id: row.id,
                                        updated_ms: row.updated_ms,
                                    });
                                }
                                return Ok(builds);
                            })()
                        }? }));
                    },
                    ServerReq::BuildCreate(respond, req) => {
                        operator()?;
                        return Ok(respond(RespBuildCreate { id: {
                            let forge: &Forge = forge;
                            let projects: Vec<BuildProject> = req.projects;
                            let inlined: Result<String, loga::Error> = async {
                                let _land = forge.land.lock().await;
                                if projects.is_empty() {
                                    return Err(loga::err("A build needs at least one project"));
                                }
                                let mut rows = vec![];
                                for project in &projects {
                                    if projects.iter().filter(|p| p.name == project.name).count() > 1 {
                                        return Err(
                                            loga::err_with(
                                                "A project can only be in a build once",
                                                ea!(project = project.name),
                                            ),
                                        );
                                    }
                                    let row = good_query_opt!(
                                        dbm,
                                        "select rowid from project where name = ${string = &project.name}";
                                        &mut *forge.store.db.lock().unwrap()
                                    ).map_err(|e| loga::err(e.to_string()))?;
                                    let Some(row) = row else {
                                        return Err(
                                            loga::err_with("There's no such project", ea!(project = project.name)),
                                        );
                                    };
                                    git_rev(&forge.git, &forge.store.store_repo(&project.name), &project.base_branch)
                                        .await
                                        .context_with(
                                            "There's no such branch",
                                            ea!(project = project.name, branch = project.base_branch),
                                        )?;
                                    rows.push(row);
                                }
                                let id = uuid::Uuid::new_v4().to_string();
                                let branch = format!("forge/{}", id);
                                let dir = forge.store.store_build(&id);
                                std::fs::create_dir_all(
                                    &dir,
                                ).context_with("Error creating the build directory", ea!(path = dir.display()))?;
                                let mut made = vec![];
                                let result: Result<(), loga::Error> = async {
                                    for project in &projects {
                                        let repo = forge.store.store_repo(&project.name);
                                        let worktree = dir.join(&project.name);
                                        git_worktree_add(
                                            &forge.git,
                                            &repo,
                                            &project.base_branch,
                                            &branch,
                                            &worktree,
                                        ).await?;
                                        made.push((repo, worktree.clone()));
                                        for (
                                            key,
                                            value,
                                        ) in [
                                            (
                                                "core.attributesFile",
                                                forge.store.dir.join("gitattributes").to_string_lossy().into_owned(),
                                            ),
                                            ("merge.merman.name", "merman structural merge".to_string()),
                                            ("merge.merman.driver", "merman-tool merge %O %A %B %P".to_string()),
                                            ("diff.merman.textconv", "merman-tool show".to_string()),
                                        ] {
                                            {
                                                let git: &Git = &forge.git;
                                                let worktree: &Path = &worktree;
                                                let key: &str = key;
                                                let value: &str = &value;
                                                let inlined: Result<(), loga::Error> = async {
                                                    git_ok(git, worktree, &["config", key, value]).await?;
                                                    return Ok(());
                                                }.await;
                                                inlined
                                            }?;
                                        }
                                    }
                                    let now = now_ms();
                                    let mut db = forge.store.db.lock().unwrap();
                                    let build_row = good_query_one!(
                                        dbm,
                                        "insert into build (id, created_ms, updated_ms) values (${string = &id}, ${i64 = now}, ${i64 = now}) returning rowid";
                                        &mut *db
                                    ).map_err(|e| loga::err(e.to_string()))?;
                                    for (project, row) in projects.iter().zip(&rows) {
                                        good_query!(
                                            dbm,
                                            "insert into build_project (build, project, base_branch, branch) values (${i64 = build_row}, ${i64 = *row}, ${string = &project.base_branch}, ${string = &branch})";
                                            &mut *db
                                        ).map_err(|e| loga::err(e.to_string()))?;
                                    }
                                    return Ok(());
                                }.await;
                                if let Err(e) = result {
                                    for (repo, worktree) in made {
                                        if let Err(e) = {
                                            let git: &Git = &forge.git;
                                            let repo: &Path = &repo;
                                            let branch: &str = &branch;
                                            let dest: &Path = &worktree;
                                            let inlined: Result<(), loga::Error> = async {
                                                git_ok(
                                                    git,
                                                    repo,
                                                    &["worktree", "remove", "--force", &dest.to_string_lossy()],
                                                ).await?;
                                                git_ok(git, repo, &["branch", "-q", "-D", branch]).await?;
                                                return Ok(());
                                            }.await;
                                            inlined
                                        } {
                                            forge
                                                .log
                                                .log_err(
                                                    loga::WARN,
                                                    e.context("Error removing a worktree of a build that failed"),
                                                );
                                        }
                                    }
                                    if let Err(e) = std::fs::remove_dir_all(&dir) {
                                        forge
                                            .log
                                            .log_err(
                                                loga::WARN,
                                                loga::err_with(e.to_string(), ea!(path = dir.display())),
                                            );
                                    }
                                    return Err(e);
                                }
                                _ = forge.events.send(ForgeEvent::Changed { path: "forge:/builds".to_string() });
                                return Ok(id);
                            }.await;
                            inlined
                        }? }));
                    },
                    ServerReq::BuildInfo(respond, req) => {
                        operator()?;
                        return Ok(respond({
                            let forge: &Forge = forge;
                            let id: &str = &req.id;
                            let inlined: Result<RespBuildInfo, loga::Error> = async {
                                let Some(updated_ms) = builds_exists(forge, id)? else {
                                    return Err(loga::err_with("There's no such build", ea!(build = id)));
                                };
                                let dir = forge.store.store_build(id);
                                let mut projects = vec![];
                                for project in builds_projects(forge, id)? {
                                    let repo = forge.store.store_repo(&project.name);
                                    let worktree = dir.join(&project.name);
                                    let head = git_head(&forge.git, &worktree).await?;
                                    let base_commit = git_rev(&forge.git, &repo, &project.base_branch).await?;
                                    projects.push(BuildProjectState {
                                        updated: git_is_ancestor(&forge.git, &repo, &base_commit, &head).await?,
                                        merging: git_merge_in_progress(&forge.git, &worktree).await?,
                                        staged: git_index_dirty(&forge.git, &worktree).await?,
                                        unstaged: git_tree_dirty(&forge.git, &worktree).await?,
                                        base_branch: project.base_branch,
                                        base_commit: base_commit,
                                        head: head,
                                        name: project.name,
                                    });
                                }
                                return Ok(RespBuildInfo {
                                    dir: dir.to_string_lossy().into_owned(),
                                    id: id.to_string(),
                                    projects: projects,
                                    updated_ms: updated_ms,
                                });
                            }.await;
                            inlined
                        }?));
                    },
                    ServerReq::BuildLand(respond, req) => {
                        operator()?;
                        return Ok(respond({
                            let forge: &Forge = forge;
                            let id: &str = &req.id;
                            let message: &str = &req.message;
                            let inlined: Result<RespBuildLand, loga::Error> = async {
                                let _land = forge.land.lock().await;
                                if builds_exists(forge, id)?.is_none() {
                                    return Err(loga::err_with("There's no such build", ea!(build = id)));
                                }
                                if message.trim().is_empty() {
                                    return Err(loga::err("Landing needs a message"));
                                }
                                let workspace = forge.workspaces.lock().await.get(id).cloned();
                                if let Some(workspace) = &workspace {
                                    if workspace.ai.state.lock().await.status != AiStatus::Off ||
                                        workspace.locks.locks_any() {
                                        return Ok(RespBuildLand::Busy);
                                    }
                                    workspace.workspace_flush();
                                }
                                let dir = forge.store.store_build(id);
                                let projects = builds_projects(forge, id)?;
                                let mut bases = vec![];
                                for project in &projects {
                                    let repo = forge.store.store_repo(&project.name);
                                    let worktree = dir.join(&project.name);
                                    if git_merge_in_progress(&forge.git, &worktree).await? {
                                        return Ok(RespBuildLand::Merging { project: project.name.clone() });
                                    }
                                    if git_tree_dirty(&forge.git, &worktree).await? {
                                        return Ok(RespBuildLand::Unstaged { project: project.name.clone() });
                                    }
                                    let base = git_rev(&forge.git, &repo, &project.base_branch).await?;
                                    let head = git_head(&forge.git, &worktree).await?;
                                    if !git_is_ancestor(&forge.git, &repo, &base, &head).await? {
                                        return Ok(RespBuildLand::NotUpdated { project: project.name.clone() });
                                    }
                                    bases.push(base);
                                }
                                let mut landed = vec![];
                                for (project, base) in projects.iter().zip(bases) {
                                    let repo = forge.store.store_repo(&project.name);
                                    let worktree = dir.join(&project.name);
                                    if git_index_dirty(&forge.git, &worktree).await? {
                                        git_commit(&forge.git, &worktree, message).await?;
                                    }
                                    let head = git_head(&forge.git, &worktree).await?;
                                    if head == base {
                                        continue;
                                    }
                                    let merge =
                                        git_commit_tree_merge(
                                            &forge.git,
                                            &repo,
                                            &head,
                                            [&base, &head],
                                            message,
                                        ).await?;
                                    if git_update_ref(&forge.git, &repo, &project.base_branch, &merge, &base)
                                        .await
                                        .is_err() {
                                        return Ok(RespBuildLand::Raced {
                                            landed: landed,
                                            project: project.name.clone(),
                                        });
                                    }
                                    git_merge_ff(&forge.git, &worktree, &merge).await?;
                                    landed.push(Landed {
                                        project: project.name.clone(),
                                        commit: merge,
                                    });
                                }
                                builds_touch(forge, id);
                                _ = forge.events.send(ForgeEvent::Changed { path: "forge:/projects".to_string() });
                                _ = forge.events.send(ForgeEvent::Changed { path: format!("forge:/build/{}", id) });
                                return Ok(RespBuildLand::Landed { landed: landed });
                            }.await;
                            inlined
                        }?));
                    },
                }
            }.await;
            inlined
        } {
            Ok(resp) => return handler_json(resp.0),
            Err(e) => return handler_json(ServerResp::err(e.to_string()).0),
        }
    }
    if let Some(rest) = path.strip_prefix(BUILD_PATH) {
        let (id, rest) = rest.split_once('/').unwrap_or((rest, ""));
        let rest = format!("/{}", rest);
        let allowed = match &who {
            Who::Operator => true,
            Who::Token(build) => build == id,
            Who::Anonymous => false,
        };
        if !allowed {
            return response_401();
        }
        let workspace = match {
            let forge: &Forge = forge;
            let id: &str = id;
            let inlined: Result<Arc<Workspace>, loga::Error> = async {
                let mut workspaces = forge.workspaces.lock().await;
                if let Some(workspace) = workspaces.get(id) {
                    return Ok(workspace.clone());
                }
                if builds_exists(forge, id)?.is_none() {
                    return Err(loga::err_with("There's no such build", ea!(build = id)));
                }
                let mut roots = vec![PathBuf::from("/nix/store")];
                for extra in ["/etc/ssl", "/etc/static", "/etc/passwd", "/etc/group", "/etc/nsswitch.conf"] {
                    roots.push(PathBuf::from(extra));
                }
                if let Ok(resolv) = std::fs::canonicalize("/etc/resolv.conf") {
                    roots.push(resolv);
                }
                roots.push(forge.store.dir.join("gitattributes"));
                let projects = builds_projects(forge, id)?;
                let mut writable = vec![PathBuf::from("/nix/var/nix/daemon-socket")];
                writable.extend(projects.iter().map(|p| forge.store.store_repo(&p.name)));
                let names =
                    projects
                        .into_iter()
                        .map(|p| format!("`{}/` (from `{}`)", p.name, p.base_branch))
                        .collect::<Vec<_>>();
                let workspace = workspace_new(WorkspaceArgs {
                    ai_sandbox: AiSandbox {
                        credential: Some(Box::new({
                            let db = forge.store.db.clone();
                            let build = id.to_string();
                            move || {
                                let token = {
                                    let db: &std::sync::Mutex<dbm::Db<rusqlite::Connection>> = &db;
                                    let build: &str = &build;
                                    (|| -> Result<String, loga::Error> {
                                        let token = auth_random();
                                        good_query!(
                                            dbm,
                                            "insert into api_token (token, build, created_ms) values (${string = &token}, ${string = build}, ${i64 = now_ms()})";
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
                        prompt: format!(
                            " This directory is a build: one git worktree per project, each named after its project and on \
                its own branch `forge/{}` made from a base branch: {}. Projects refer to each other with relative \
                paths (`../other/...`). Commit your work with git in each project when it reaches a good state; \
                the user lands the build (merges every build branch into its base branch) from the forge, which \
                only works once a build branch contains its base branch's latest commit. To bring a project up \
                to date, run `git merge BASE` in its directory. Files in a syntax merge structurally: a conflict \
                leaves the file as this branch had it and writes `FILE.merman-conflict.json` listing each \
                conflicting element with its base, ours and theirs; resolve by editing the file with \
                `merman-tool set`, deleting the conflict file, then `git add` and `git commit`. `merman-tool \
                show FILE` prints a file's JSON, and git diffs use it.",
                            id,
                            names.join(", ")
                        ),
                        roots: roots,
                        writable: writable,
                    },
                    ai_logs: forge.store.dir.join("ai").join(id),
                    api_url: format!("{}/build/{}", forge.local_url, id),
                    config: forge.editor.clone(),
                    dir: forge.store.store_build(id),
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
                    api::Req::AiSend(_) => builds_touch(
                        forge,
                        id,
                    ),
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
