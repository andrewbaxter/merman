mod auth;
mod builds;
mod config;
mod git;
mod handler;
mod store;

use {
    aargvark::{
        Aargvark,
        vark,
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
    merman_api::ForgeEvent,
    merman_core::keys::Keymap,
    crate::{
        auth::Auth,
        config::SpecForge,
        git::{
            Git,
            git_clone_bare,
        },
        store::{
            Store,
            dbm,
            now_ms,
            store_name_valid,
        },
    },
    good_ormning::sqlite::{
        good_query,
        good_query_opt,
    },
    merman_files::config::config_load_file,
    merman_server::{
        history::history_open,
        locations_open,
        workspace::Workspace,
    },
    std::{
        collections::HashMap,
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

#[derive(Aargvark)]
struct Args {
    config: PathBuf,
}

pub struct Forge {
    pub auth: auth::Auth,
    pub editor: Arc<merman_files::config::Config>,
    pub editor_path: PathBuf,
    pub events: broadcast::Sender<ForgeEvent>,
    pub git: git::Git,
    pub history: Arc<merman_server::history::History>,
    pub land: tokio::sync::Mutex<()>,
    pub local_url: String,
    pub locations: foyer::HybridCache<String, String>,
    pub log: loga::Log,
    pub public_url: String,
    pub store: store::Store,
    pub workspaces: tokio::sync::Mutex<HashMap<String, Arc<Workspace>>>,
}

fn main() {
    match (|| -> Result<(), loga::Error> {
        let args = vark::<Args>();
        let log = loga::Log::new_root(loga::INFO);
        let config_path =
            std::fs::canonicalize(
                &args.config,
            ).context_with("Error resolving the config file", ea!(path = args.config.display()))?;
        let config_dir = config_path.parent().unwrap().to_path_buf();
        let spec =
            serde_json::from_str::<config::SpecForge>(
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
        let store = {
            let dir: &Path = &store_dir;
            (|| -> Result<Store, loga::Error> {
                for sub in ["repos", "builds", "ai", "logs", "locations"] {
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
                let db =
                    dbm::migrate(
                        db,
                        None,
                    ).map_err(|e| loga::err_with(e.to_string(), ea!(path = path.display())))?;
                return Ok(Store {
                    db: Arc::new(Mutex::new(db)),
                    dir: dir.to_path_buf(),
                });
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
                            "insert into project (name, folder, public, created_ms) values (${string = &name}, '', 0, ${i64 = now_ms()})";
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
            let builds = store_dir.join("builds");
            let log = log.clone();
            move |path| {
                let Some(worktree) = ({
                    let builds: &std::path::Path = &builds;
                    let path: &std::path::Path = path;
                    (|| -> Option<PathBuf> {
                        let rest = path.strip_prefix(builds).ok()?;
                        let mut components = rest.components();
                        let build = components.next()?;
                        let project = components.next()?;
                        components.next()?;
                        return Some(builds.join(build).join(project));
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
        let forge = Arc::new(Forge {
            auth: auth,
            editor: Arc::new(editor),
            editor_path: editor_path,
            events: broadcast::channel(256).0,
            git: git,
            history: history,
            land: tokio::sync::Mutex::new(()),
            local_url: local_url,
            locations: locations,
            log: log.clone(),
            public_url: spec.public_url.trim_end_matches('/').to_string(),
            store: store,
            workspaces: tokio::sync::Mutex::new(HashMap::new()),
        });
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
