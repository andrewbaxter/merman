use {
    base64::Engine,
    crate::events::Events,
    loga::{
        ResultContext,
        ea,
    },
    merman_files::config::LanguageServer,
    merman_langserver::{
        Announce,
        ClientMessage,
        Project,
        Request,
        RequestPauseData,
        Response,
        Source,
    },
    std::{
        collections::{
            BTreeMap,
            HashMap,
        },
        io::Write,
        path::PathBuf,
        sync::{
            Arc,
            atomic::{
                AtomicBool,
                Ordering,
            },
        },
        time::Duration,
    },
    tokio::{
        io::AsyncWriteExt,
        process::{
            Child,
            ChildStdin,
        },
        sync::{
            Mutex,
            mpsc,
            oneshot,
        },
    },
};

pub enum LangNote {
    Announce(LangNoteAnnounce),
    Stopped(String),
}

pub struct LangNoteAnnounce {
    pub announce: Announce,
    pub server: String,
}

pub struct LangServer {
    pub command: Vec<String>,
    pub extensions: Vec<String>,
    pub state: Mutex<LangServerState>,
}

pub fn langserver_claims(server: &LangServer, path: &str) -> bool {
    return std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| server.extensions.iter().any(|e| e == &ext.to_lowercase()));
}

pub async fn langserver_export_list(
    ls: &LangServers,
    server: &str,
    source: &Source,
    import_state: i64,
    path: Vec<String>,
) -> Result<Vec<String>, loga::Error> {
    match langserver_request(ls, server, Request::ExportList(merman_langserver::RequestExportListData {
        source: source.clone(),
        import_state: import_state,
        path: path,
    })).await? {
        Response::ExportList(list) => return Ok(list.entries),
        Response::Failed(failed) => return Err(loga::err(failed.message)),
        _ => return Err(loga::err("The language server answered with the wrong response")),
    }
}

pub async fn langserver_export_read(
    ls: &LangServers,
    server: &str,
    source: &Source,
    import_state: i64,
    path: Vec<String>,
) -> Result<Vec<u8>, loga::Error> {
    let bytes_base64 =
        match langserver_request(ls, server, Request::ExportRead(merman_langserver::RequestExportReadData {
            source: source.clone(),
            import_state: import_state,
            path: path,
        })).await? {
            Response::ExportRead(read) => read.bytes_base64,
            Response::Failed(failed) => return Err(loga::err(failed.message)),
            _ => return Err(loga::err("The language server answered with the wrong response")),
        };
    return Ok(
        base64::engine::general_purpose::STANDARD
            .decode(bytes_base64)
            .context("Error decoding the export file's base64")?,
    );
}

pub async fn langserver_export_text(
    ls: &LangServers,
    server: &str,
    source: &Source,
    import_state: i64,
    path: Vec<String>,
) -> Result<String, loga::Error> {
    let bytes = langserver_export_read(ls, server, source, import_state, path).await?;
    return Ok(String::from_utf8(bytes).context("The export's text is not utf-8")?);
}

pub fn langserver_log(ls: &LangServers, name: &str, line: &str) {
    _ = (|| -> Result<(), loga::Error> {
        std::fs::create_dir_all(&ls.logs).context("Error creating the language server log directory")?;
        let path = ls.logs.join(format!("{}.log", name));
        let mut file =
            std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(&path)
                .context_with("Error opening the language server log", ea!(path = path.display()))?;
        writeln!(file, "{}", line).context_with("Error writing the language server log", ea!(path = path.display()))?;
        return Ok(());
    })();
}

pub async fn langserver_request(ls: &LangServers, name: &str, req: Request) -> Result<Response, loga::Error> {
    let server = ls.servers.get(name).context_with("No such language server", ea!(server = name))?;
    let rx = {
        let mut state = server.state.lock().await;
        let id = state.next_id;
        state.next_id += 1;
        let line = serde_json::to_string(&ClientMessage {
            id: id,
            req: req,
        }).unwrap();
        let Some(stdin) = state.stdin.as_mut() else {
            return Err(loga::err_with("The language server isn't running", ea!(server = name)));
        };
        stdin
            .write_all(format!("{}\n", line).as_bytes())
            .await
            .context_with("Error writing to the language server", ea!(server = name))?;
        let (tx, rx) = oneshot::channel();
        state.pending.insert(id, tx);
        rx
    };
    match tokio::time::timeout(Duration::from_secs(600), rx).await {
        Ok(Ok(res)) => return Ok(res),
        Ok(Err(_)) => return Err(
            loga::err_with("The language server exited before answering", ea!(server = name)),
        ),
        Err(_) => return Err(loga::err_with("The language server didn't answer in time", ea!(server = name))),
    }
}

pub struct LangServers {
    pub dir: PathBuf,
    pub events: Arc<Events>,
    pub logs: PathBuf,
    observers: std::sync::Mutex<Vec<mpsc::UnboundedSender<LangNote>>>,
    pub paused: AtomicBool,
    pub projects: std::sync::Mutex<BTreeMap<String, Project>>,
    pub servers: BTreeMap<String, LangServer>,
}

pub async fn langservers_kill(ls: &LangServers) {
    for server in ls.servers.values() {
        let mut state = server.state.lock().await;
        if let Some(mut child) = state.child.take() {
            _ = child.kill().await;
        }
    }
    return;
}

pub fn langservers_new(
    dir: PathBuf,
    events: Arc<Events>,
    logs: PathBuf,
    servers: &BTreeMap<String, LanguageServer>,
) -> Arc<LangServers> {
    return Arc::new(LangServers {
        dir: dir,
        events: events,
        logs: logs,
        observers: std::sync::Mutex::new(vec![]),
        paused: AtomicBool::new(false),
        projects: std::sync::Mutex::new(BTreeMap::new()),
        servers: servers.iter().map(|(name, server)| (name.clone(), LangServer {
            command: server.command.clone(),
            extensions: server.extensions.clone(),
            state: Mutex::new(LangServerState::default()),
        })).collect(),
    });
}

pub fn langservers_observe(ls: &LangServers) -> mpsc::UnboundedReceiver<LangNote> {
    let (tx, rx) = mpsc::unbounded_channel();
    ls.observers.lock().unwrap().push(tx);
    return rx;
}

pub async fn langservers_pause(ls: &LangServers, paused: bool) {
    ls.paused.store(paused, Ordering::SeqCst);
    for name in ls.servers.keys() {
        _ = langserver_request(ls, name, Request::Pause(RequestPauseData { paused: paused })).await;
    }
    return;
}

pub fn langservers_start(ls: &Arc<LangServers>) {
    for name in ls.servers.keys() {
        tokio::spawn({
            let ls = ls.clone();
            let name = name.clone();
            async move {
                use tokio::io::AsyncBufReadExt;

                let server = &ls.servers[&name];
                let mut backoff = Duration::from_secs(1);
                loop {
                    fn langservers_note(ls: &LangServers, note: impl Fn() -> LangNote) {
                        ls.observers.lock().unwrap().retain(|observer| observer.send(note()).is_ok());
                        return;
                    }

                    let started = std::time::Instant::now();
                    let ran: Result<(), loga::Error> = async {
                        let (program, args) =
                            server.command.split_first().context("The language server command is empty")?;
                        let mut child =
                            tokio::process::Command::new(program)
                                .args(args)
                                .current_dir(&ls.dir)
                                .stdin(std::process::Stdio::piped())
                                .stdout(std::process::Stdio::piped())
                                .stderr(std::process::Stdio::piped())
                                .kill_on_drop(true)
                                .spawn()
                                .context_with(
                                    "Error starting the language server",
                                    ea!(command = server.command.join(" ")),
                                )?;
                        let stdin = child.stdin.take().unwrap();
                        let stdout = child.stdout.take().unwrap();
                        let stderr = child.stderr.take().unwrap();
                        tokio::spawn({
                            let ls = ls.clone();
                            let name = name.clone();
                            async move {
                                let mut lines = tokio::io::BufReader::new(stderr).lines();
                                while let Ok(Some(line)) = lines.next_line().await {
                                    langserver_log(&ls, &name, &line);
                                }
                            }
                        });
                        {
                            let mut state = server.state.lock().await;
                            state.child = Some(child);
                            state.stdin = Some(stdin);
                        }
                        ls
                            .events
                            .events_publish(merman_api::Event::LangServerStatus(merman_api::EventLangServerStatus {
                                server: name.clone(),
                                running: true,
                            }));
                        if ls.paused.load(Ordering::SeqCst) {
                            tokio::spawn({
                                let ls = ls.clone();
                                let name = name.clone();
                                async move {
                                    _ =
                                        langserver_request(
                                            &ls,
                                            &name,
                                            Request::Pause(RequestPauseData { paused: true }),
                                        ).await;
                                }
                            });
                        }
                        let mut lines = tokio::io::BufReader::new(stdout).lines();
                        while let Ok(Some(line)) = lines.next_line().await {
                            let message = match serde_json::from_str::<merman_langserver::ServerMessage>(&line) {
                                Ok(m) => m,
                                Err(e) => {
                                    langserver_log(
                                        &ls,
                                        &name,
                                        &format!("merman: unreadable message ({}): {}", e, line),
                                    );
                                    continue;
                                },
                            };
                            match message {
                                merman_langserver::ServerMessage::Ev(ev) => {
                                    if let Announce::Project(project) = &ev.ev {
                                        ls.projects.lock().unwrap().insert(name.clone(), project.clone());
                                    }
                                    langservers_note(&ls, || LangNote::Announce(LangNoteAnnounce {
                                        announce: ev.ev.clone(),
                                        server: name.clone(),
                                    }));
                                    ls
                                        .events
                                        .events_publish(merman_api::Event::LangServer(merman_api::EventLangServer {
                                            server: name.clone(),
                                            announce: ev.ev,
                                        }));
                                },
                                merman_langserver::ServerMessage::Res(res) => {
                                    let sender = server.state.lock().await.pending.remove(&res.id);
                                    match sender {
                                        Some(sender) => _ = sender.send(res.res),
                                        None => langserver_log(
                                            &ls,
                                            &name,
                                            &format!("merman: reply to unknown request {}", res.id),
                                        ),
                                    }
                                },
                            }
                        }
                        let mut state = server.state.lock().await;
                        state.stdin = None;
                        state.pending.clear();
                        if let Some(mut child) = state.child.take() {
                            if tokio::time::timeout(Duration::from_secs(2), child.wait()).await.is_err() {
                                _ = child.kill().await;
                            }
                        }
                        return Ok(());
                    }.await;
                    if let Err(e) = ran {
                        langserver_log(&ls, &name, &format!("merman: {}", e));
                    }
                    ls.projects.lock().unwrap().remove(&name);
                    langservers_note(&ls, || LangNote::Stopped(name.clone()));
                    ls.events.events_publish(merman_api::Event::LangServerStatus(merman_api::EventLangServerStatus {
                        server: name.clone(),
                        running: false,
                    }));
                    if started.elapsed() > Duration::from_secs(60) {
                        backoff = Duration::from_secs(1);
                    }
                    tokio::time::sleep(backoff).await;
                    backoff = (backoff * 2).min(Duration::from_secs(30));
                }
            }
        });
    }
    return;
}

#[derive(Default)]
pub struct LangServerState {
    pub child: Option<Child>,
    pub next_id: u64,
    pub pending: HashMap<u64, oneshot::Sender<Response>>,
    pub stdin: Option<ChildStdin>,
}
