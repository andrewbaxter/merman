mod auth;
mod config;
mod git;
mod handler;
mod registry;
mod settings;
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
            git_clone_bare,
            git_ref_read,
            git_refs_list,
        },
        settings::{
            Settings,
            SpecSettings,
            SpecSettingsProject,
        },
        store::{
            Store,
            now_ms,
            store_name_valid,
        },
        threads::{
            AiTurn,
            THREAD_FILE,
            THREAD_REF,
            ThreadIndex,
            threads_updated,
        },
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
        PluginEnabled,
        THREAD_VERSION,
        Thread,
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
            PluginSettings,
            Plugins,
            plugins_new,
        },
        workspace::Workspace,
    },
    serde::Deserialize,
    std::{
        collections::{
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
    pub settings: Arc<Settings>,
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
        for sub in ["repos", "threads", "ai", "logs", "locations"] {
            let path = store_dir.join(sub);
            std::fs::create_dir_all(
                &path,
            ).context_with("Error creating a store directory", ea!(path = path.display()))?;
        }
        let store = Store { dir: store_dir.clone() };
        let settings = Arc::new({
            let path = store.store_settings();
            let value = match std::fs::read(&path) {
                Ok(bytes) => serde_json::from_slice::<SpecSettings>(
                    &bytes,
                ).context_with("Error parsing the forge settings", ea!(path = path.display()))?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => SpecSettings::default(),
                Err(e) => return Err(
                    loga::err_with("Error reading the forge settings", ea!(path = path.display(), err = e)),
                ),
            };
            Settings {
                path: path,
                value: Mutex::new(value),
            }
        });
        let legacy = {
            struct Legacy {
                sessions: Vec<LegacySession>,
                settings: SpecSettings,
                tokens: Vec<(String, String, i64)>,
            }

            struct LegacySession {
                created_ms: i64,
                email: String,
                expires_ms: i64,
                id: String,
                subject: String,
            }

            let store_dir: &Path = &store_dir;
            (|| -> Result<Option<Legacy>, loga::Error> {
                let path = store_dir.join("forge.sqlite");
                if !path.exists() {
                    return Ok(None);
                }
                let sql = |e: rusqlite::Error| loga::err_with(e.to_string(), ea!(path = path.display()));
                let db = rusqlite::Connection::open(&path).map_err(sql)?;
                let version =
                    db
                        .query_row("select version from __good_version", [], |row| row.get::<_, i64>(0))
                        .map_err(sql)?;
                if version != 4 {
                    return Err(
                        loga::err_with(
                            "The forge database is from a version the forge can't move to the settings file",
                            ea!(path = path.display(), version = version),
                        ),
                    );
                }
                let mut legacy = Legacy {
                    sessions: vec![],
                    settings: SpecSettings::default(),
                    tokens: vec![],
                };
                legacy.settings.github_token =
                    db
                        .query_row("select token from github", [], |row| row.get::<_, String>(0))
                        .map(Some)
                        .or_else(|e| match e {
                            rusqlite::Error::QueryReturnedNoRows => Ok(None),
                            e => Err(e),
                        })
                        .map_err(sql)?;
                let mut statement =
                    db.prepare("select name, public, created_ms, hidden, remote from project").map_err(sql)?;
                for row in statement
                    .query_map(
                        [],
                        |row| Ok(
                            (
                                row.get::<_, String>(0)?,
                                row.get::<_, i64>(1)?,
                                row.get::<_, i64>(2)?,
                                row.get::<_, i64>(3)?,
                                row.get::<_, String>(4)?,
                            ),
                        ),
                    )
                    .map_err(sql)? {
                    let (name, public, created_ms, hidden, remote) = row.map_err(sql)?;
                    let mut project =
                        SpecSettingsProject::settings_project_new(
                            created_ms,
                            Some(remote).filter(|r| !r.is_empty()),
                        );
                    project.hidden = hidden != 0;
                    project.public = public != 0;
                    legacy.settings.projects.insert(name, project);
                }
                drop(statement);
                let mut statement = db.prepare("select project, tag from project_tag").map_err(sql)?;
                for row in statement
                    .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
                    .map_err(sql)? {
                    let (project, tag) = row.map_err(sql)?;
                    if let Some(project) = legacy.settings.projects.get_mut(&project) {
                        project.tags.insert(tag);
                    }
                }
                drop(statement);
                let mut statement =
                    db.prepare("select id, subject, email, created_ms, expires_ms from session").map_err(sql)?;
                for row in statement.query_map([], |row| Ok(LegacySession {
                    created_ms: row.get(3)?,
                    email: row.get(2)?,
                    expires_ms: row.get(4)?,
                    id: row.get(0)?,
                    subject: row.get(1)?,
                })).map_err(sql)? {
                    legacy.sessions.push(row.map_err(sql)?);
                }
                drop(statement);
                let mut statement = db.prepare("select token, thread, created_ms from api_token").map_err(sql)?;
                for row in statement
                    .query_map(
                        [],
                        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?)),
                    )
                    .map_err(sql)? {
                    legacy.tokens.push(row.map_err(sql)?);
                }
                drop(statement);
                let history_path = store_dir.join("history.sqlite");
                let history_sql =
                    |e: rusqlite::Error| loga::err_with(e.to_string(), ea!(path = history_path.display()));
                let history = rusqlite::Connection::open(&history_path).map_err(history_sql)?;
                let history_version =
                    history
                        .query_row("select version from __good_version", [], |row| row.get::<_, i64>(0))
                        .map_err(history_sql)?;
                if history_version == 4 {
                    let registry = store_dir.join("registry");
                    let mut statement = history.prepare("select id from plugin_enabled").map_err(history_sql)?;
                    for row in statement.query_map([], |row| row.get::<_, String>(0)).map_err(history_sql)? {
                        let path = PathBuf::from(row.map_err(history_sql)?);
                        if let Ok(id) = path.strip_prefix(&registry) {
                            legacy.settings.plugins.insert(id.to_string_lossy().into_owned());
                        }
                    }
                }
                return Ok(Some(legacy));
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
                        if settings.settings_read(|s| s.projects.contains_key(&name)) {
                            return Err(loga::err_with("A project with this name already exists", ea!(name = name)));
                        }
                        let repo = store.store_repo(&name);
                        git_clone_bare(git, &source, &repo).await?;
                        settings.settings_write(|s| {
                            s
                                .projects
                                .insert(name.clone(), SpecSettingsProject::settings_project_new(now_ms(), None));
                            return Ok(());
                        })?;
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
        let history = history_open(&store.store_history(), Box::new({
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
        if let Some(legacy) = legacy {
            for session in legacy.sessions {
                history.history_session_insert(
                    &session.id,
                    &session.subject,
                    &session.email,
                    session.created_ms,
                    session.expires_ms,
                )?;
            }
            for (token, thread, created_ms) in legacy.tokens {
                history.history_token_insert(&token, &thread, created_ms)?;
            }
            settings.settings_write(|s| {
                *s = legacy.settings;
                return Ok(());
            })?;
            let path = store.dir.join("forge.sqlite");
            let moved = store.dir.join("forge.sqlite.moved-to-settings");
            std::fs::rename(
                &path,
                &moved,
            ).context_with("Error moving the old forge database aside", ea!(path = path.display()))?;
            log.log(
                loga::INFO,
                format!(
                    "Moved the forge database into {} and {}",
                    store.store_settings().display(),
                    store.store_history().display()
                ),
            );
        }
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
        let events = broadcast::channel(256).0;
        let registry = rt.block_on(async {
            let dir = store.store_registry();
            return plugins_new(
                dir.clone(),
                langservers_new(
                    dir,
                    events_new(),
                    store.dir.join("logs").join("registry"),
                    &editor.language_servers,
                ),
                Box::new({
                    struct RegistrySettings {
                        events: broadcast::Sender<ForgeEvent>,
                        settings: Arc<Settings>,
                    }

                    impl PluginSettings for RegistrySettings {
                        fn plugin_settings_base_set(&self, id: &str, enabled: bool) -> Result<(), loga::Error> {
                            self.settings.settings_write(|s| {
                                if enabled {
                                    s.plugins.insert(id.to_string());
                                } else {
                                    s.plugins.remove(id);
                                }
                                return Ok(());
                            })?;
                            _ =
                                self
                                    .events
                                    .send(
                                        ForgeEvent::Changed(
                                            merman_api::ForgeEventChanged {
                                                path: "forge:/configuration/plugins".to_string(),
                                            },
                                        ),
                                    );
                            return Ok(());
                        }

                        fn plugin_settings_enabled(&self, id: &str) -> PluginEnabled {
                            return self.settings.settings_read(|s| PluginEnabled {
                                base: s.plugins.contains(id),
                                projects: s.projects.iter().filter(|(_, p)| !p.hidden).map(|(name, p)| {
                                    return (
                                        name.clone(),
                                        p.plugins.get(id).copied().unwrap_or_else(|| s.plugins.contains(id)),
                                    );
                                }).collect(),
                            });
                        }
                    }

                    RegistrySettings {
                        events: events.clone(),
                        settings: settings.clone(),
                    }
                }),
            );
        });
        let forge = Arc::new(Forge {
            ai_turns: Mutex::new(HashMap::new()),
            auth: auth,
            build_retries: spec.build_retries.unwrap_or(3),
            building: Mutex::new(HashSet::new()),
            editor: Arc::new(editor),
            editor_path: editor_path,
            events: events,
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
            settings: settings,
            store: store,
            threads: Mutex::new(HashMap::new()),
            threads_lock: tokio::sync::Mutex::new(()),
            workspaces: tokio::sync::Mutex::new(HashMap::new()),
        });
        rt.block_on(async {
            let forge: &Forge = &forge;
            let inlined: Result<(), loga::Error> = async {
                let projects = forge.settings.settings_read(|s| s.projects.keys().cloned().collect::<Vec<_>>());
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
            let inlined: Result<(), loga::Error> = async {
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
