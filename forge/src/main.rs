mod auth;
mod config;
mod git;
mod handler;
mod registry;
mod store;
mod threads;

use {
    aargvark::{
        Aargvark,
        vark,
    },
    crate::{
        auth::Auth,
        config::{
            SpecForgeGit,
            SpecForgeOidc,
        },
        git::{
            Git,
            git_branch_rename,
            git_clone_bare,
            git_head,
            git_merge_base,
            git_ref_read,
            git_refs_list,
            git_worktree_move,
        },
        store::{
            Store,
            dbm,
            now_ms,
            store_name_valid,
        },
        threads::{
            AiTurn,
            THREAD_FILE,
            THREAD_REF,
            ThreadIndex,
            threads_updated,
            threads_write,
        },
    },
    good_ormning::sqlite::{
        good_query,
        good_query_many,
        good_query_opt,
    },
    hyper::{
        Request,
        body::Incoming,
        service::service_fn,
    },
    hyper_util::rt::TokioIo,
    loga::{
        ResultContext,
        ea,
    },
    merman_api::{
        ForgeEvent,
        THREAD_VERSION,
        Thread,
        ThreadProject,
        ThreadState,
        Turn,
        TurnKind,
    },
    merman_core::keys::Keymap,
    merman_files::config::config_load_file,
    merman_server::{
        events::events_new,
        history::history_open,
        langserver::{
            langservers_new,
            langservers_start,
        },
        locations_open,
        plugins::{
            Plugins,
            plugins_new,
        },
        workspace::Workspace,
    },
    serde::Deserialize,
    std::{
        collections::{
            BTreeMap,
            HashMap,
            HashSet,
        },
        net::SocketAddr,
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

pub struct Forge {
    /// Threads with an ai turn in progress.
    pub ai_turns: Mutex<HashMap<String, AiTurn>>,
    pub auth: auth::Auth,
    pub build_retries: u32,
    /// Threads whose language servers are building a turn right now.
    pub building: Mutex<HashSet<String>>,
    pub editor: Arc<merman_files::config::Config>,
    pub editor_path: PathBuf,
    pub events: broadcast::Sender<ForgeEvent>,
    pub git: git::Git,
    pub history: Arc<merman_server::history::History>,
    pub http: reqwest::Client,
    pub local_url: String,
    pub locations: foyer::HybridCache<String, String>,
    pub log: loga::Log,
    pub public_url: String,
    pub registry: Arc<Plugins>,
    pub registry_compiles: Mutex<registry::RegistryCompiles>,
    pub registry_lock: tokio::sync::Mutex<()>,
    pub store: store::Store,
    pub threads: Mutex<HashMap<String, ThreadIndex>>,
    pub threads_lock: tokio::sync::Mutex<()>,
    pub workspaces: tokio::sync::Mutex<HashMap<String, Arc<Workspace>>>,
}

fn main() {
    match (|| -> Result<(), loga::Error> {
        #[derive(Aargvark)]
        struct Args {
            config: PathBuf,
        }

        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct SpecForge {
            pub build_retries: Option<u32>,
            pub editor: PathBuf,
            pub git: SpecForgeGit,
            pub import: PathBuf,
            pub listen: SocketAddr,
            pub oidc: SpecForgeOidc,
            pub public_url: String,
            pub store: PathBuf,
        }

        /// A build from before threads, read from the database before it's migrated.
        struct OldBuild {
            created_ms: i64,
            id: String,
            projects: Vec<(String, String, String)>,
            updated_ms: i64,
        }

        let args = vark::<Args>();
        let log = loga::Log::new_root(loga::INFO);
        let config_path =
            std::fs::canonicalize(
                &args.config,
            ).context_with("Error resolving the config file", ea!(path = args.config.display()))?;
        let config_dir = config_path.parent().unwrap().to_path_buf();
        let spec =
            serde_json::from_str::<SpecForge>(
                &std::fs::read_to_string(
                    &config_path,
                ).context_with("Error reading the config file", ea!(path = config_path.display()))?,
            ).context_with("Error parsing the config file", ea!(path = config_path.display()))?;
        let editor_path = config_dir.join(&spec.editor);
        let editor = config_load_file(&editor_path)?;
        let editor_path = std::fs::canonicalize(&editor_path).unwrap();
        if let Err(errors) = Keymap::keymap_resolve(&editor.keys) {
            return Err(
                loga::agg_err_with(
                    "Errors in key bindings",
                    errors.0.into_iter().map(|e| loga::err(e.to_string())).collect(),
                    ea!(config_files = editor.config_files()),
                ),
            );
        }
        let store_dir = config_dir.join(&spec.store);
        std::fs::create_dir_all(
            &store_dir,
        ).context_with("Error creating the store", ea!(path = store_dir.display()))?;
        let store_dir = std::fs::canonicalize(&store_dir).unwrap();
        let (store, old_builds) = {
            let dir: &Path = &store_dir;
            (|| -> Result<(Store, Vec<OldBuild>), loga::Error> {
                for sub in ["repos", "threads", "ai", "logs", "locations"] {
                    let path = dir.join(sub);
                    std::fs::create_dir_all(
                        &path,
                    ).context_with("Error creating a store directory", ea!(path = path.display()))?;
                }
                let path = dir.join("forge.sqlite");
                let db =
                    rusqlite::Connection::open(
                        &path,
                    ).context_with("Error opening the forge database", ea!(path = path.display()))?;
                let mut old_builds = vec![];
                let has_builds =
                    db
                        .query_row(
                            "select count(*) from sqlite_master where type = 'table' and name = 'build'",
                            [],
                            |row| row.get::<_, i64>(0),
                        )
                        .map_err(|e| loga::err_with(e.to_string(), ea!(path = path.display())))? >
                        0;
                if has_builds {
                    let mut statement =
                        db
                            .prepare(
                                "select build.id, build.created_ms, build.updated_ms, project.name, build_project.base_branch, build_project.branch from build join build_project on build_project.build = build.rowid join project on project.rowid = build_project.project order by build.rowid, project.name",
                            )
                            .map_err(|e| loga::err_with(e.to_string(), ea!(path = path.display())))?;
                    let rows =
                        statement
                            .query_map(
                                [],
                                |row| Ok(
                                    (
                                        row.get::<_, String>(0)?,
                                        row.get::<_, i64>(1)?,
                                        row.get::<_, i64>(2)?,
                                        row.get::<_, String>(3)?,
                                        row.get::<_, String>(4)?,
                                        row.get::<_, String>(5)?,
                                    ),
                                ),
                            )
                            .map_err(|e| loga::err_with(e.to_string(), ea!(path = path.display())))?;
                    for row in rows {
                        let (id, created_ms, updated_ms, project, base_branch, branch) =
                            row.map_err(|e| loga::err_with(e.to_string(), ea!(path = path.display())))?;
                        if old_builds.last().is_none_or(|b: &OldBuild| b.id != id) {
                            old_builds.push(OldBuild {
                                created_ms: created_ms,
                                id: id,
                                projects: vec![],
                                updated_ms: updated_ms,
                            });
                        }
                        old_builds.last_mut().unwrap().projects.push((project, base_branch, branch));
                    }
                    drop(statement);
                }
                let db =
                    dbm::migrate(
                        db,
                        None,
                    ).map_err(|e| loga::err_with(e.to_string(), ea!(path = path.display())))?;
                return Ok((Store {
                    db: Arc::new(Mutex::new(db)),
                    dir: dir.to_path_buf(),
                }, old_builds));
            })()
        }?;
        let exe_dir =
            std::env::current_exe().context("Error finding the forge's own binary")?.parent().unwrap().to_path_buf();
        let git = git::Git {
            email: spec.git.email.clone(),
            env: vec![
                ("MERMAN_CONFIG".into(), editor_path.clone().into()),
                (
                    "PATH".into(),
                    std::env::join_paths(
                        std::iter::once(
                            exe_dir,
                        ).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())),
                    ).context("Error building the git PATH")?,
                ),
            ],
            name: spec.git.name.clone(),
        };
        let rt =
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .context("Error starting async runtime")?;
        let listener =
            rt
                .block_on(tokio::net::TcpListener::bind(spec.listen))
                .context_with("Error binding", ea!(listen = spec.listen))?;
        let local_url =
            format!("http://127.0.0.1:{}", listener.local_addr().context("Error getting the listen address")?.port());
        rt.block_on(async {
            let store: &Store = &store;
            let editor: &merman_files::config::Config = &editor;
            let inlined: Result<(), loga::Error> = async {
                let mut extensions = editor.extensions.keys().cloned().collect::<Vec<_>>();
                extensions.sort();
                let text =
                    extensions
                        .iter()
                        .map(|ext| format!("*.{} merge=merman diff=merman\n", ext))
                        .collect::<String>();
                let path = store.dir.join("gitattributes");
                std::fs::write(
                    &path,
                    text,
                ).context_with("Error writing the git attributes", ea!(path = path.display()))?;
                return Ok(());
            }.await;
            return inlined;
        })?;
        rt.block_on(async {
            let log: &loga::Log = &log;
            let store: &Store = &store;
            let git: &Git = &git;
            let import: &Path = &config_dir.join(&spec.import);
            let inlined: Result<(), loga::Error> = async {
                std::fs::create_dir_all(
                    import,
                ).context_with("Error creating the import directory", ea!(path = import.display()))?;
                let imported = import.join(".imported");
                let mut entries = vec![];
                for entry in std::fs::read_dir(
                    import,
                ).context_with("Error reading the import directory", ea!(path = import.display()))? {
                    let entry = entry.context("Error reading the import directory")?;
                    if entry.file_name() == ".imported" || !entry.path().is_dir() {
                        continue;
                    }
                    entries.push(entry.path());
                }
                entries.sort();
                for source in entries {
                    let result: Result<(), loga::Error> = async {
                        let file_name = source.file_name().unwrap().to_string_lossy().into_owned();
                        let name = file_name.strip_suffix(".git").unwrap_or(&file_name).to_string();
                        if !store_name_valid(&name) {
                            return Err(loga::err_with("Not a valid project name", ea!(name = name)));
                        }
                        let exists = good_query_opt!(
                            dbm,
                            "select rowid from project where name = ${string = &name}";
                            &mut *store.db.lock().unwrap()
                        ).map_err(|e| loga::err(e.to_string()))?;
                        if exists.is_some() {
                            return Err(loga::err_with("A project with this name already exists", ea!(name = name)));
                        }
                        let repo = store.store_repo(&name);
                        git_clone_bare(git, &source, &repo).await?;
                        good_query!(
                            dbm,
                            "insert into project (name, public, created_ms, hidden, remote) values (${string = &name}, 0, ${i64 = now_ms()}, 0, '')";
                            &mut *store.db.lock().unwrap()
                        ).map_err(|e| loga::err(e.to_string()))?;
                        std::fs::create_dir_all(&imported).context("Error creating the imported directory")?;
                        let dest = imported.join(&name);
                        std::fs::rename(
                            &source,
                            &dest,
                        ).context_with("Error moving the imported repository aside", ea!(dest = dest.display()))?;
                        log.log(loga::INFO, format!("Imported project {} from {}", name, source.display()));
                        return Ok(());
                    }.await;
                    if let Err(e) = result {
                        log.log_err(
                            loga::WARN,
                            e.context_with("Error importing a repository", ea!(source = source.display())),
                        );
                    }
                }
                return Ok(());
            }.await;
            return inlined;
        })?;
        let locations = rt.block_on(locations_open(&store_dir.join("locations")))?;
        let history = history_open(&store_dir.join("history.sqlite"), Box::new({
            let git = git.clone();
            let threads = store_dir.join("threads");
            let log = log.clone();
            move |path| {
                let Some(worktree) = ({
                    let threads: &std::path::Path = &threads;
                    let path: &std::path::Path = path;
                    (|| -> Option<PathBuf> {
                        let rest = path.strip_prefix(threads).ok()?;
                        let mut components = rest.components();
                        let thread = components.next()?;
                        let project = components.next()?;
                        components.next()?;
                        return Some(threads.join(thread).join(project));
                    })()
                }) else {
                    return;
                };
                let staged =
                    tokio::task::block_in_place(
                        || tokio
                        ::runtime
                        ::Handle
                        ::current().block_on(git::git_add(&git, &worktree, &[path.to_path_buf()])),
                    );
                if let Err(e) = staged {
                    log.log_err(
                        loga::WARN,
                        e.context_with("Error staging a written file", ea!(path = path.display())),
                    );
                }
            }
        }))?;
        let auth = {
            let config_dir: &Path = &config_dir;
            let spec: &SpecForge = &spec;
            (|| -> Result<Auth, loga::Error> {
                let secret_path = config_dir.join(&spec.oidc.client_secret_file);
                let client_secret =
                    std::fs::read_to_string(&secret_path)
                        .context_with("Error reading the oidc client secret", ea!(path = secret_path.display()))?
                        .trim()
                        .to_string();
                let public_url = spec.public_url.trim_end_matches('/');
                return Ok(Auth {
                    allowed_emails: spec.oidc.allowed_emails.clone(),
                    client_id: spec.oidc.client_id.clone(),
                    client_secret: client_secret,
                    http: reqwest::Client::builder()
                        .redirect(reqwest::redirect::Policy::none())
                        .build()
                        .context("Error making the oidc http client")?,
                    issuer: spec.oidc.issuer.clone(),
                    logins: std::sync::Mutex::new(HashMap::new()),
                    provider: tokio::sync::Mutex::new(None),
                    redirect: format!("{}/oidc/callback", public_url),
                    secure: public_url.starts_with("https:"),
                });
            })()
        }?;
        let registry = rt.block_on(async {
            let dir = store.store_registry();
            return plugins_new(
                dir.clone(),
                history.clone(),
                langservers_new(
                    dir,
                    events_new(),
                    store.dir.join("logs").join("registry"),
                    &editor.language_servers,
                ),
            );
        });
        let forge = Arc::new(Forge {
            ai_turns: Mutex::new(HashMap::new()),
            auth: auth,
            build_retries: spec.build_retries.unwrap_or(3),
            building: Mutex::new(HashSet::new()),
            editor: Arc::new(editor),
            editor_path: editor_path,
            events: broadcast::channel(256).0,
            git: git,
            history: history,
            http: reqwest::Client::builder()
                .user_agent("merman-forge")
                .build()
                .context("Error making the github http client")?,
            local_url: local_url,
            locations: locations,
            log: log.clone(),
            public_url: spec.public_url.trim_end_matches('/').to_string(),
            registry: registry,
            registry_compiles: Mutex::new(registry::RegistryCompiles::new()),
            registry_lock: tokio::sync::Mutex::new(()),
            store: store,
            threads: Mutex::new(HashMap::new()),
            threads_lock: tokio::sync::Mutex::new(()),
            workspaces: tokio::sync::Mutex::new(HashMap::new()),
        });
        rt.block_on(async {
            let forge: &Forge = &forge;
            let inlined: Result<(), loga::Error> = async {
                let projects = good_query_many!(
                    dbm,
                    "select name from project order by name";
                    &mut *forge.store.db.lock().unwrap()
                ).map_err(|e| loga::err(e.to_string()))?;
                for project in projects {
                    let repo = forge.store.store_repo(&project);
                    for id in git_refs_list(&forge.git, &repo, THREAD_REF).await? {
                        if forge.threads.lock().unwrap().contains_key(&id) {
                            continue;
                        }
                        let Some(json) =
                            git_ref_read(
                                &forge.git,
                                &repo,
                                &format!("{}{}", THREAD_REF, id),
                                THREAD_FILE,
                            ).await? else {
                                continue;
                            };
                        let mut value =
                            serde_json::from_slice::<serde_json::Value>(
                                &json,
                            ).context_with("Error parsing a thread record", ea!(project = project, thread = id))?;
                        if value["version"] == 1 {
                            let record = value.as_object_mut().unwrap();
                            record.remove("ai_fork");
                            record.insert("version".to_string(), THREAD_VERSION.into());
                        }
                        let thread =
                            serde_json::from_value::<Thread>(
                                value,
                            ).context_with("Error parsing a thread record", ea!(project = project, thread = id))?;
                        forge.threads.lock().unwrap().insert(id, ThreadIndex {
                            updated_ms: threads_updated(&thread),
                            thread: thread,
                        });
                    }
                }
                return Ok(());
            }.await;
            return inlined;
        })?;
        rt.block_on(async {
            let forge_arc: &Arc<Forge> = &forge;
            let forge: &Forge = &forge;
            let old_builds: Vec<OldBuild> = old_builds;
            let inlined: Result<(), loga::Error> = async {
                for build in old_builds {
                    let old_dir = forge.store.dir.join("builds").join(&build.id);
                    let dir = forge.store.store_thread(&build.id);
                    std::fs::create_dir_all(
                        &dir,
                    ).context_with("Error creating the thread directory", ea!(path = dir.display()))?;
                    let mut projects = BTreeMap::new();
                    let mut commits = BTreeMap::new();
                    let mut changed = false;
                    for (name, base_branch, branch) in &build.projects {
                        let repo = forge.store.store_repo(name);
                        let worktree = dir.join(name);
                        let old_worktree = old_dir.join(name);
                        if old_worktree.exists() {
                            git_branch_rename(&forge.git, &repo, branch, &format!("merman/{}", build.id)).await?;
                            git_worktree_move(&forge.git, &repo, &old_worktree, &worktree).await?;
                        } else if !worktree.exists() {
                            forge
                                .log
                                .log(
                                    loga::WARN,
                                    format!("Build {} has no worktree for {}; skipping the project", build.id, name),
                                );
                            continue;
                        }
                        let head = git_head(&forge.git, &worktree).await?;
                        let base = git_merge_base(&forge.git, &repo, base_branch, &head).await?;
                        if head != base {
                            changed = true;
                        }
                        commits.insert(name.clone(), head);
                        projects.insert(name.clone(), ThreadProject {
                            added_turn: 1,
                            base_branch: base_branch.clone(),
                            base_commit: base,
                        });
                    }
                    let number = forge.threads.lock().unwrap().len() + 1;
                    let thread = Thread {
                        ai_context_limit: None,
                        ai_session: None,
                        created_ms: build.created_ms,
                        id: build.id.clone(),
                        parent: None,
                        projects: projects,
                        state: ThreadState::Open,
                        title: format!("Change {}", number),
                        title_auto: true,
                        turns: if changed {
                            vec![Turn {
                                build: None,
                                commits: commits,
                                ended_ms: build.updated_ms,
                                kind: TurnKind::Manual,
                                messages: vec![],
                                number: 1,
                                started_ms: build.created_ms,
                            }]
                        } else {
                            vec![]
                        },
                        version: THREAD_VERSION,
                    };
                    threads_write(forge, &thread, "Import").await?;
                    _ = std::fs::remove_dir(&old_dir);
                    log.log(loga::INFO, format!("Imported build {} as a thread", build.id));
                }
                _ = std::fs::remove_dir(forge.store.dir.join("builds"));
                registry::registry_sync(forge).await?;
                registry::registry_observe(forge_arc);
                langservers_start(&forge.registry.langservers);
                tokio::spawn({
                    let mut rx = forge.registry.tx.subscribe();
                    let forge = Arc::downgrade(forge_arc);
                    async move {
                        loop {
                            match rx.recv().await {
                                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => { },
                                Err(broadcast::error::RecvError::Closed) => return,
                            }
                            let Some(forge) = forge.upgrade() else {
                                return;
                            };
                            _ =
                                forge
                                    .events
                                    .send(
                                        ForgeEvent::Changed(
                                            merman_api::ForgeEventChanged {
                                                path: "forge:/configuration/plugins".to_string(),
                                            },
                                        ),
                                    );
                        }
                    }
                });
                return Ok(());
            }.await;
            return inlined;
        })?;
        log.log(loga::INFO, format!("Serving at {} ({})", spec.listen, forge.public_url));
        rt.block_on(async {
            let serve = async {
                loop {
                    let (stream, _) = match listener.accept().await {
                        Ok(x) => x,
                        Err(e) => {
                            log.log(loga::DEBUG, format!("Error accepting connection: {}", e));
                            continue;
                        },
                    };
                    let forge = forge.clone();
                    tokio::spawn(async move {
                        let service = service_fn(|req: Request<Incoming>| {
                            let forge = forge.clone();
                            return async move {
                                return Ok(handler::handler_handle(&forge, req).await) as
                                    Result<_, std::convert::Infallible>;
                            };
                        });
                        if let Err(e) =
                            hyper::server::conn::http1::Builder::new()
                                .serve_connection(TokioIo::new(stream), service)
                                .with_upgrades()
                                .await {
                            forge.log.log(loga::DEBUG, format!("Error serving connection: {}", e));
                        }
                    });
                }
            };
            tokio::select!{
                _ = serve => {
                },
                _ = tokio:: signal:: ctrl_c() => {
                    let workspaces = forge.workspaces.lock().await.values().cloned().collect::<Vec<_>>();
                    for workspace in workspaces {
                        workspace.workspace_shutdown().await;
                    }
                },
            }
        });
        return Ok(());
    })() {
        Ok(_) => (),
        Err(e) => loga::fatal(e),
    }
}
