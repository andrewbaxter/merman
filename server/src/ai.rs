use {
    crate::{
        events::Events,
        langserver::{
            LangServers,
            langservers_pause,
        },
    },
    futures::future::BoxFuture,
    loga::{
        ErrContext,
        ResultContext,
        ea,
    },
    merman_api::{
        AiMessage,
        AiRole,
        AiStatus,
        Event,
        EventAi,
        EventAiStatus,
    },
    notify_rust::{
        Notification,
        NotificationHandle,
        Timeout,
        Urgency,
    },
    std::{
        io::Write,
        path::{
            Path,
            PathBuf,
        },
        process::Stdio,
        sync::Arc,
        time::{
            Duration,
            SystemTime,
            UNIX_EPOCH,
        },
    },
    tokio::{
        io::{
            AsyncBufReadExt,
            AsyncReadExt,
            AsyncWriteExt,
            BufReader,
        },
        process::{
            Child,
            ChildStdin,
            Command,
        },
        sync::Mutex,
    },
};

/// How a host that records the conversation as turns of work takes part in it: a
/// workspace with these has exactly one claude session, which it resumes.
pub trait AiTurns: Send + Sync {
    /// Called when claude has finished answering, before the workspace reports it as
    /// waiting. A returned prompt is sent to claude as the user's next message and the
    /// session stays thinking.
    fn after_result(&self, session: &str, log: &Path) -> BoxFuture<'_, Option<String>>;

    /// Called before a prompt goes to claude, with the session's id and transcript. An
    /// error refuses the prompt.
    fn before_send(&self, session: &str, log: &Path, prompt: &str) -> BoxFuture<'_, Result<(), loga::Error>>;

    /// The claude session to start, if the workspace has one to resume or fork; else a
    /// fresh one is started.
    fn session(&self) -> Option<AiResume>;
}

pub struct Ai {
    pub api_url: String,
    pub configs: Vec<PathBuf>,
    pub dir: PathBuf,
    pub events: Arc<Events>,
    pub langservers: Arc<LangServers>,
    pub logs: PathBuf,
    pub sandbox: AiSandbox,
    pub state: Mutex<AiState>,
}

pub async fn ai_control(session: &mut AiSession, request: serde_json::Value) -> Result<(), loga::Error> {
    let line = serde_json::json!({
        "type": "control_request",
        "request_id": format !("{}-{}", request["subtype"].as_str().unwrap_or_default(), now_ms()),
        "request": request
    });
    session
        .stdin
        .write_all(format!("{}\n", line).as_bytes())
        .await
        .context("Error sending a control request to claude")?;
    return Ok(());
}

pub fn ai_message(log: &Path, events: &Events, role: AiRole, text: String) -> Result<(), loga::Error> {
    let message = AiMessage {
        role: role,
        text: text,
        time: now_ms(),
    };
    let mut file =
        std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(log)
            .context_with("Error opening the transcript", ea!(path = log.display()))?;
    writeln!(
        file,
        "{}",
        serde_json::to_string(&message).unwrap()
    ).context_with("Error writing the transcript", ea!(path = log.display()))?;
    events.events_publish(Event::Ai(EventAi { message: message }));
    return Ok(());
}

pub fn ai_notify(ai: &Arc<Ai>, status: AiStatus, summary: &str, body: String) {
    if !ai.sandbox.notify {
        return;
    }
    let mut notification = Notification::new();
    notification
        .appname("merman")
        .summary(summary)
        .body(&body.chars().take(300).collect::<String>())
        .timeout(Timeout::Never)
        .urgency(Urgency::Critical);
    tokio::spawn({
        let ai = ai.clone();
        async move {
            let Ok(handle) = notification.show_async().await else {
                return;
            };
            let mut state = ai.state.lock().await;
            if state.status != status {
                handle.close_async().await;
                return;
            }
            if let Some(old) = state.notification.replace(handle) {
                old.close_async().await;
            }
        }
    });
    return;
}

pub fn ai_spawn(ai: &Arc<Ai>, id: String, from: AiFrom) -> Result<AiSession, loga::Error> {
    std::fs::create_dir_all(
        &ai.logs,
    ).context_with("Error creating the transcript directory", ea!(path = ai.logs.display()))?;
    let log = ai.logs.join(format!("{}.jsonl", id));
    let home = directories::BaseDirs::new().context("Error finding the home directory")?.home_dir().to_path_buf();
    let mut cmd = Command::new("bwrap");
    cmd.args(
        [
            "--unshare-all",
            "--share-net",
            "--die-with-parent",
            "--bind",
            "/proc",
            "/proc",
            "--dev",
            "/dev",
            "--tmpfs",
            "/tmp",
        ],
    );
    let mut bound: Vec<PathBuf> = vec![];
    let mut bind = |cmd: &mut Command, path: &Path, writable: bool| {
        if bound.iter().any(|b| path.starts_with(b)) || !path.exists() {
            return;
        }
        cmd.arg(if writable {
            "--bind"
        } else {
            "--ro-bind"
        }).arg(path).arg(path);
        bound.push(path.to_path_buf());
    };
    for root in &ai.sandbox.roots {
        bind(&mut cmd, root, false);
    }
    if let Ok(resolv) = std::fs::canonicalize("/etc/resolv.conf") {
        bind(&mut cmd, &resolv, false);
    }
    for extra in std::env::split_paths(&std::env::var_os("MERMAN_SANDBOX_RO").unwrap_or_default()) {
        bind(&mut cmd, &extra, false);
    }
    let exe_dir =
        std::env::current_exe()
            .context("Error finding the editor's own binary")?
            .parent()
            .context("The editor's own binary has no directory")?
            .to_path_buf();
    let mut path_dirs = vec![exe_dir];
    path_dirs.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    for dir in path_dirs.iter().filter(|d| d.is_absolute()) {
        bind(&mut cmd, dir, false);
    }
    cmd.arg("--dir").arg(&home);
    bind(&mut cmd, &home.join(".claude"), true);
    bind(&mut cmd, &home.join(".claude.json"), true);
    bind(&mut cmd, &ai.dir, true);
    for path in &ai.sandbox.writable {
        bind(&mut cmd, path, true);
    }
    cmd.arg("--chdir").arg(&ai.dir);
    for config in &ai.configs {
        bind(&mut cmd, config, false);
    }
    cmd.arg("--setenv").arg("HOME").arg(&home);
    cmd
        .arg("--setenv")
        .arg("PATH")
        .arg(std::env::join_paths(&path_dirs).context("Error building the sandbox PATH")?);
    cmd.arg("--setenv").arg("TERM").arg("dumb");
    cmd.arg("--setenv").arg("MERMAN_API_URL").arg(&ai.api_url);
    for (key, value) in &ai.sandbox.env {
        cmd.arg("--setenv").arg(key).arg(value);
    }
    let credential = match &ai.sandbox.credential {
        Some(mint) => {
            let credential = mint()?;
            cmd.arg("--setenv").arg("MERMAN_API_TOKEN").arg(&credential.token);
            Some(credential.revoke)
        },
        None => None,
    };
    let mut prompt =
        "The user is editing this project's syntax tree files in the merman editor and refers to \
            places in them as FILE#REF. REF is an id, naming the JSON object whose `id` it is, then a jq path \
            below that object, e.g. `a.atz#16.variant.bind.value`; without an id the jq path starts from the \
            file's root, e.g. `a.atz#.v1[0]`. A trailing jq slice selects a range: `#16.variant.seq[1:3]` is \
            elements 1 and 2, `#17.variant.literal.str[0:3]` the first three characters. The files are \
            single-line JSON, zstd-compressed when the syntax says so, so use `merman-tool` (REF is from the `#` \
            on) rather than text tools; every command prints JSON. Reading: `merman-tool get FILE REF [--up N] \
            [--depth N]` prints the canonical reference, the id and the JSON there (`--up` goes N jq levels up, \
            `--depth` elides deeper nesting); `context FILE REF` lists the enclosing elements from the root down \
            (reference, syntax type, field, the names each holds); `defs FILE` the top-level expressions; \
            `names FILE REF` the strings under REF with counts; `imports FILE|DIR` (alligatorus files only; a \
            directory gives its alligatorus files) one line per entry of each import: `file`, `reference`, \
            `kind`, `name` (null for a computed key, which is then given as `name_expression`) and `source`, \
            either `{local, path, exists}` for `local \"...\"` (path resolved lexically against the file's \
            directory) or `{expression}`; `find FILE PATTERN \
            [--within REF] [--regex] [--depth N]` every value matching a JSON pattern (an object matches objects \
            having at least its keys, e.g. `'{\"bind\":{\"name\":{\"variant\":{\"literal\":{\"str\":\"x\"}}}}}'`; \
            syntactic, so it can over-match); `check FILE|DIR...` the root and every element match types of the \
            syntax, ids unique and assigned; `dups FILE|DIR... [--min N] [--top N] [--budget]` repeated subtrees \
            (ids ignored; an import counts as one node, equal to imports of the same target), two numbers per \
            file: `copies_share` counts subtrees equal within the file, \
            `copies_alpha_share` counts subtrees equal up to renaming the names bound inside them (a bound name \
            hashes as its binding index, free names as written), with alpha classes taken across all files of \
            the run and the first occurrence in run order (files as given, directories sorted) the original, so \
            a file checked alone can report less than in a directory run; `--budget` prints only files over \
            budget and fails on them, judged on the alpha numbers: more than 15% of nodes alpha copies, an \
            alpha-repeated subtree of 200 nodes or more, or a top-level expression of more than 20000 nodes; \
            `check`/`dups` print a line with `error` for a file they can't read and carry on; \
            `diff A B [--expect-same]` an id-insensitive structural diff (elements paired by id first, so a \
            moved element shows as moved, with its own changes inside). Editing (each checks the \
            result against the syntax before writing, `--out OTHER` writes a copy instead): `set FILE REF` \
            replaces the JSON at REF with the JSON on stdin (a slice takes an array or string to splice in); \
            `delete FILE REF`; `insert FILE REF before|after|into [--index N]` (stdin; `into` takes an array \
            reference); `replace FILE PATTERN TEMPLATE [--within REF] [--all]` (`{\"$hole\":\"name\"}` in the \
            pattern binds whatever is there and is substituted in the template, so `{\"id\":{\"$hole\":\"i\"}}` \
            keeps an id; `{\"$literal\":V}` is V uninterpreted; every other JSON is structural and no other `$` \
            key is allowed, the same in `find`); \
            `delete-matching FILE PATTERN [--within REF] [--all]`; `copy FILE FROM REF before|after|into \
            [--from-file F]`; `move FILE FROM REF before|after|into [--index N]` (FROM and REF are both resolved in the file as it \
            was before the move, so the element lands before/after the element REF named, or at index N of \
            that array as numbered before the move; moving an element into itself fails); `extract FILE REF NAME \
            [--all]` (alligatorus files only) binds the expression to NAME before its statement and uses the \
            name (with `--all` also at its equal copies later in that statement list); `batch FILE` applies a JSON array of operations from stdin in order, each to the result of \
            the ones before, in memory, and writes once, all or nothing; each operation is an object with `op` and \
            its fields (unknown keys are errors, `?` marks optional ones, R is a REF, PLACE is \
            `\"before\"|\"after\"|\"into\"`): `{\"op\":\"set\",\"reference\":R,\"value\":V}`, \
            `{\"op\":\"delete\",\"reference\":R}`, \
            `{\"op\":\"insert\",\"reference\":R,\"place\":PLACE,\"index\"?:N,\"value\":V}`, \
            `{\"op\":\"replace\",\"pattern\":P,\"template\":T,\"within\"?:R,\"all\"?:BOOL}`, \
            `{\"op\":\"delete_matching\",\"pattern\":P,\"within\"?:R,\"all\"?:BOOL}`, \
            `{\"op\":\"copy\",\"from\":R,\"reference\":R,\"place\":PLACE,\"from_file\"?:PATH,\"index\"?:N}`, \
            `{\"op\":\"move\",\"from\":R,\"reference\":R,\"place\":PLACE,\"index\"?:N}`, \
            `{\"op\":\"extract\",\"reference\":R,\"name\":NAME,\"all\"?:BOOL}` (`index` is only used by \
            `into`, default the end; `all` defaults to false; P and T are patterns as in `replace`). An edit \
            matching more than once fails unless `--all`. Give new elements an id of -1 and it is assigned; \
            ids copied from elsewhere in the file are reassigned too. The editor's language servers don't \
            compile on their own while you run: after editing, run `merman-tool compile` to compile everything \
            that changed and see the errors (each with FILE#REF locations). `merman-tool tools FILE` lists the \
            refactoring tools the language servers offer for FILE with their argument schemas; `merman-tool tool \
            FILE REF NAME [ARGS_JSON]` runs one at the element REF (source, import_state and expr are filled in \
            from FILE and REF), applies its edits to the files and prints its report.".to_string();
    prompt.push_str(&ai.sandbox.prompt);
    cmd.args(
        [
            "--",
            "claude",
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--permission-mode",
            "bypassPermissions",
        ],
    );
    match &from {
        AiFrom::Fork(parent) => {
            cmd.args(["--resume", parent, "--fork-session", "--session-id", &id]);
        },
        AiFrom::New => {
            cmd.args(["--session-id", &id]);
        },
        AiFrom::Resume => {
            cmd.args(["--resume", &id]);
        },
    }
    cmd.args(["--append-system-prompt", &prompt]);
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            if let Some(revoke) = credential {
                revoke();
            }
            return Err(e.context("Error starting claude in the sandbox"));
        },
    };
    let revoke = credential;
    let stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let reader = tokio::spawn({
        let ai = ai.clone();
        let log = log.clone();
        let mut id = id.clone();
        async move {
            let stderr_task = tokio::spawn(async move {
                let mut out = String::new();
                _ = stderr.read_to_string(&mut out).await;
                return out;
            });
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let value = match serde_json::from_str::<serde_json::Value>(&line) {
                    Ok(v) => v,
                    Err(e) => {
                        _ =
                            ai_message(
                                &log,
                                &ai.events,
                                AiRole::System,
                                format!("Unreadable output from claude ({}): {}", e, line),
                            );
                        continue;
                    },
                };
                match value["type"].as_str() {
                    Some("system") if value["subtype"].as_str() == Some("init") => {
                        let Some(actual) = value["session_id"].as_str() else {
                            continue;
                        };
                        if actual != id {
                            id = actual.to_string();
                            if let Some(session) = ai.state.lock().await.session.as_mut() {
                                session.id = id.clone();
                            }
                        }
                    },
                    Some("assistant") => {
                        let Some(blocks) = value["message"]["content"].as_array() else {
                            continue;
                        };
                        for block in blocks {
                            match block["type"].as_str() {
                                Some("text") => {
                                    let text = block["text"].as_str().unwrap_or_default();
                                    if text.is_empty() {
                                        continue;
                                    }
                                    _ = ai_message(&log, &ai.events, AiRole::Assistant, text.to_string());
                                },
                                Some("tool_use") => {
                                    _ =
                                        ai_message(
                                            &log,
                                            &ai.events,
                                            AiRole::Tool,
                                            format!(
                                                "{} {}",
                                                block["name"].as_str().unwrap_or_default(),
                                                serde_json::to_string_pretty(&block["input"]).unwrap()
                                            ),
                                        );
                                },
                                _ => { },
                            }
                        }
                    },
                    Some("control_response") => {
                        let response = &value["response"];
                        if response["subtype"].as_str() == Some("error") {
                            _ =
                                ai_message(
                                    &log,
                                    &ai.events,
                                    AiRole::System,
                                    format!(
                                        "Claude rejected the request: {}",
                                        response["error"].as_str().unwrap_or_default()
                                    ),
                                );
                        }
                    },
                    Some("result") => {
                        if value["is_error"].as_bool() == Some(true) {
                            _ =
                                ai_message(
                                    &log,
                                    &ai.events,
                                    AiRole::System,
                                    value["result"].as_str().unwrap_or("Claude reported an error").to_string(),
                                );
                        }
                        if let Some(turns) = &ai.sandbox.turns {
                            if let Some(prompt) = turns.after_result(&id, &log).await {
                                let mut state = ai.state.lock().await;
                                let Some(session) = state.session.as_mut() else {
                                    return;
                                };
                                _ = ai_message(&log, &ai.events, AiRole::User, prompt.clone());
                                let line = serde_json::json!({
                                    "type": "user",
                                    "message": {
                                        "role": "user",
                                        "content": prompt
                                    }
                                });
                                if session.stdin.write_all(format!("{}\n", line).as_bytes()).await.is_ok() {
                                    continue;
                                }
                            }
                        }
                        let mut state = ai.state.lock().await;
                        ai_status_set(&mut state, &ai.events, AiStatus::Waiting);
                        ai_notify(
                            &ai,
                            AiStatus::Waiting,
                            "Claude is waiting for you",
                            value["result"].as_str().unwrap_or_default().to_string(),
                        );
                    },
                    _ => { },
                }
            }
            let stderr = stderr_task.await.unwrap_or_default();
            let mut state = ai.state.lock().await;
            let Some(mut session) = state.session.take() else {
                return;
            };
            let status = match tokio::time::timeout(Duration::from_secs(2), session.child.wait()).await {
                Ok(Ok(status)) => status.to_string(),
                _ => {
                    _ = session.child.kill().await;
                    "killed".to_string()
                },
            };
            let stderr = stderr.trim();
            let text = if stderr.is_empty() {
                format!("Claude exited ({})", status)
            } else {
                format!("Claude exited ({}):\n{}", status, stderr)
            };
            _ = ai_message(&log, &ai.events, AiRole::System, text.clone());
            ai_status_set(&mut state, &ai.events, AiStatus::Off);
            drop(state);
            langservers_pause(&ai.langservers, false).await;
            ai_notify(&ai, AiStatus::Off, "Claude exited", text);
        }
    });
    return Ok(AiSession {
        child: child,
        id: id,
        stdin: stdin,
        log: log,
        reader: reader,
        revoke: revoke,
    });
}

pub fn ai_status_set(state: &mut AiState, events: &Events, status: AiStatus) {
    state.status = status;
    if let Some(notification) = state.notification.take() {
        tokio::spawn(async move {
            notification.close_async().await;
        });
    }
    events.events_publish(Event::AiStatus(EventAiStatus { status: status }));
    return;
}

pub struct AiCredential {
    pub revoke: Box<dyn FnOnce() + Send>,
    pub token: String,
}

/// Where a claude session starts from: fresh, resuming the session with its id, or
/// resuming another session as a new one with this id.
pub enum AiFrom {
    Fork(String),
    New,
    Resume,
}

pub struct AiResume {
    /// Another session to fork into `id` rather than resuming `id` itself.
    pub fork_from: Option<String>,
    pub id: String,
}

pub struct AiSandbox {
    pub credential: Option<Box<dyn Fn() -> Result<AiCredential, loga::Error> + Send + Sync>>,
    pub env: Vec<(String, String)>,
    pub notify: bool,
    pub prompt: String,
    pub roots: Vec<PathBuf>,
    pub turns: Option<Arc<dyn AiTurns>>,
    pub writable: Vec<PathBuf>,
}

impl AiSandbox {
    pub fn ai_sandbox_host() -> AiSandbox {
        return AiSandbox {
            credential: None,
            env: vec![],
            notify: true,
            prompt: String::new(),
            roots: ["/usr", "/lib", "/lib64", "/bin", "/sbin", "/etc", "/opt", "/run/current-system"]
                .into_iter()
                .map(PathBuf::from)
                .collect(),
            turns: None,
            writable: vec![],
        };
    }
}

pub struct AiSession {
    pub child: Child,
    pub id: String,
    pub log: PathBuf,
    pub reader: tokio::task::JoinHandle<()>,
    revoke: Option<Box<dyn FnOnce() + Send>>,
    pub stdin: ChildStdin,
}

impl Drop for AiSession {
    fn drop(&mut self) {
        if let Some(revoke) = self.revoke.take() {
            revoke();
        }
        return;
    }
}

pub struct AiState {
    pub notification: Option<NotificationHandle>,
    pub session: Option<AiSession>,
    pub status: AiStatus,
}

pub fn now_ms() -> u64 {
    return SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;
}
