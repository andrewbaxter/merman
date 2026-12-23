use {
    crate::{
        Forge,
        auth::auth_random,
        git::{
            git_add_all,
            git_commit,
            git_head,
            git_index_dirty,
            git_conflicts,
            git_ref_write,
            git_worktree_add,
            git_worktree_configure,
        },
        store::{
            dbm,
            now_ms,
        },
    },
    futures::future::BoxFuture,
    loga::{
        ResultContext,
        ea,
    },
    merman_api::{
        AiMessage,
        AiRole,
        AiStatus,
        ForgeEvent,
        Thread,
        ThreadState,
        Turn,
        TurnBuild,
        TurnError,
        TurnKind,
    },
    merman_server::{
        ai::{
            AiCredential,
            AiResume,
            AiSandbox,
            AiTurns,
            ai_message,
        },
        langserver::langserver_request,
        workspace::{
            Workspace,
            WorkspaceArgs,
            workspace_new,
        },
    },
    good_ormning::sqlite::good_query,
    std::{
        collections::BTreeMap,
        path::{
            Path,
            PathBuf,
        },
        sync::{
            Arc,
            Weak,
        },
    },
};

pub const THREAD_FILE: &str = "thread.json";
pub const THREAD_REF: &str = "refs/merman/threads/";

pub struct ThreadIndex {
    pub thread: Thread,
    pub updated_ms: i64,
}

/// An ai turn in progress: the transcript it's recorded in, how many times a
/// failing build has been sent back to claude, and how many lines the transcript
/// had before the prompt.
pub struct AiTurn {
    pub log: PathBuf,
    pub retries: u32,
    pub skip: usize,
}

/// The messages of an ai turn: what the user and claude said from the prompt on.
pub fn threads_turn_messages(log: &Path, skip: usize) -> Result<Vec<AiMessage>, loga::Error> {
    let text =
        std::fs::read_to_string(log).context_with("Error reading the transcript", ea!(path = log.display()))?;
    let mut messages = vec![];
    for line in text.lines().skip(skip) {
        let message =
            serde_json::from_str::<AiMessage>(
                line,
            ).context_with("Error parsing the transcript", ea!(path = log.display()))?;
        if message.role == AiRole::User || message.role == AiRole::Assistant {
            messages.push(message);
        }
    }
    return Ok(messages);
}

/// Closes a thread's open turn: an ai turn whose claude session is gone (or has been
/// killed) with what it said so far, else a manual turn with whatever changed.
pub async fn threads_close(forge: &Forge, thread: &mut Thread) -> Result<Option<u64>, loga::Error> {
    let ai_turn = forge.ai_turns.lock().unwrap().remove(&thread.id);
    let (kind, messages) = match ai_turn {
        Some(AiTurn { log, skip, .. }) => (TurnKind::Ai, threads_turn_messages(&log, skip)?),
        None => (TurnKind::Manual, vec![]),
    };
    return threads_commit(forge, thread, kind, messages, None).await;
}

/// The thread a thread merges into: its nearest open ancestor, or none for main.
pub fn threads_target(forge: &Forge, thread: &Thread) -> Option<String> {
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

/// Stages every project's changes and says whether any project has something to
/// commit.
pub async fn threads_dirty(forge: &Forge, thread: &Thread) -> Result<bool, loga::Error> {
    let dir = forge.store.store_thread(&thread.id);
    let mut dirty = false;
    for name in thread.projects.keys() {
        let worktree = dir.join(name);
        git_add_all(&forge.git, &worktree).await?;
        if git_index_dirty(&forge.git, &worktree).await? {
            dirty = true;
        }
    }
    return Ok(dirty);
}

/// Builds the thread's roots by flushing its workspace's language servers; the
/// build passes when every server answered and every root compiled with no errors.
pub async fn threads_build(forge: &Forge, thread: &Thread, workspace: &Workspace) -> TurnBuild {
    forge.building.lock().unwrap().insert(thread.id.clone());
    threads_events(forge, thread);
    let dir = forge.store.store_thread(&thread.id);
    let mut errors = vec![];
    for name in workspace.langservers.servers.keys() {
        match langserver_request(&workspace.langservers, name, merman_langserver::Request::Flush).await {
            Ok(merman_langserver::Response::Flush(flush)) => {
                for unit in flush.compiled {
                    for error in unit.errors {
                        let source = match error.location.source {
                            merman_langserver::Source::Local(local) => Path::new(&local.path)
                                .strip_prefix(&dir)
                                .map(|p| p.to_string_lossy().into_owned())
                                .unwrap_or(local.path),
                            merman_langserver::Source::Remote(remote) => remote.spec,
                        };
                        errors.push(TurnError {
                            message: error.message,
                            server: name.clone(),
                            source: match error.location.expr {
                                Some(expr) => format!("{}#{}", source, expr),
                                None => source,
                            },
                        });
                    }
                }
            },
            Ok(merman_langserver::Response::Failed(failed)) => errors.push(TurnError {
                message: failed.message,
                server: name.clone(),
                source: String::new(),
            }),
            Ok(_) => errors.push(TurnError {
                message: "The language server answered with the wrong response".to_string(),
                server: name.clone(),
                source: String::new(),
            }),
            Err(e) => errors.push(TurnError {
                message: e.to_string(),
                server: name.clone(),
                source: String::new(),
            }),
        }
    }
    forge.building.lock().unwrap().remove(&thread.id);
    threads_events(forge, thread);
    return TurnBuild {
        passed: errors.is_empty(),
        errors: errors,
    };
}

/// What a thread is waiting on other than the user: its build or its claude
/// session.
pub async fn threads_working(forge: &Forge, id: &str) -> Option<String> {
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

pub fn threads_branch(id: &str) -> String {
    return format!("merman/{}", id);
}

pub fn threads_events(forge: &Forge, thread: &Thread) {
    _ = forge.events.send(ForgeEvent::Changed { path: format!("forge:/thread/{}", thread.id) });
    for project in thread.projects.keys() {
        _ = forge.events.send(ForgeEvent::Changed { path: format!("forge:/project/{}/threads", project) });
    }
    return;
}

pub fn threads_get(forge: &Forge, id: &str) -> Result<Thread, loga::Error> {
    return Ok(
        forge
            .threads
            .lock()
            .unwrap()
            .get(id)
            .context_with("There's no such thread", ea!(thread = id))?
            .thread
            .clone(),
    );
}

pub fn threads_updated(thread: &Thread) -> i64 {
    return thread.turns.last().map(|t| t.ended_ms).unwrap_or(thread.created_ms);
}

pub async fn threads_write(forge: &Forge, thread: &Thread, message: &str) -> Result<(), loga::Error> {
    let json = serde_json::to_vec_pretty(thread).unwrap();
    for project in thread.projects.keys() {
        git_ref_write(
            &forge.git,
            &forge.store.store_repo(project),
            &format!("{}{}", THREAD_REF, thread.id),
            THREAD_FILE,
            &json,
            message,
        ).await?;
    }
    forge.threads.lock().unwrap().insert(thread.id.clone(), ThreadIndex {
        thread: thread.clone(),
        updated_ms: now_ms(),
    });
    threads_events(forge, thread);
    return Ok(());
}

/// Adds a project's worktree to a thread, starting its branch at `commit` or, when
/// unset, checking out the branch it already has.
pub async fn threads_worktree_add(
    forge: &Forge,
    id: &str,
    project: &str,
    commit: Option<&str>,
) -> Result<(), loga::Error> {
    let worktree = forge.store.store_thread(id).join(project);
    git_worktree_add(&forge.git, &forge.store.store_repo(project), &threads_branch(id), commit, &worktree).await?;
    git_worktree_configure(&forge.git, &forge.store.dir, &worktree).await?;
    return Ok(());
}

/// Closes the open turn: commits every project's changes and appends the turn to the
/// thread, or does nothing when nothing changed and there's nothing to say. The
/// first message is the turn's subject; the rest go in the commit body.
pub async fn threads_commit(
    forge: &Forge,
    thread: &mut Thread,
    kind: TurnKind,
    messages: Vec<AiMessage>,
    build: Option<TurnBuild>,
) -> Result<Option<u64>, loga::Error> {
    if thread.state != ThreadState::Open {
        return Err(loga::err_with("The thread isn't open", ea!(thread = thread.id)));
    }
    let workspace = forge.workspaces.lock().await.get(&thread.id).cloned();
    if let Some(workspace) = &workspace {
        workspace.workspace_flush();
    }
    let build = match (build, &workspace) {
        (Some(build), _) => Some(build),
        (None, Some(workspace)) if threads_dirty(forge, thread).await? => Some(
            threads_build(forge, thread, workspace).await,
        ),
        (None, _) => None,
    };
    let dir = forge.store.store_thread(&thread.id);
    let number = thread.turns.len() as u64 + 1;
    let mut message = match messages.first() {
        Some(first) => first.text.lines().next().unwrap_or_default().trim().to_string(),
        None => thread.title.clone(),
    };
    let body = match kind {
        TurnKind::Manual => messages.first().map(|m| m.text.trim().to_string()).unwrap_or_default(),
        TurnKind::Ai | TurnKind::Merge => messages.iter().map(|m| format!("{}: {}", match m.role {
            AiRole::Assistant => "Assistant",
            AiRole::System => "System",
            AiRole::Tool => "Tool",
            AiRole::User => "User",
        }, m.text.trim())).collect::<Vec<_>>().join("\n\n"),
    };
    if !body.is_empty() && body != message {
        message.push_str("\n\n");
        message.push_str(&body);
    }
    message.push_str(&format!("\n\nMerman-Thread: {}\nMerman-Turn: {}\n", thread.id, number));
    let mut changed = false;
    let mut commits = BTreeMap::new();
    for (name, project) in &thread.projects {
        let worktree = dir.join(name);
        let conflicts = git_conflicts(&forge.git, &worktree).await?;
        if !conflicts.is_empty() {
            return Err(
                loga::err_with(
                    "The project has unresolved merge conflicts",
                    ea!(project = name, files = conflicts.join(", ")),
                ),
            );
        }
        git_add_all(&forge.git, &worktree).await?;
        if git_index_dirty(&forge.git, &worktree).await? {
            git_commit(&forge.git, &worktree, &message).await?;
        }
        let head = git_head(&forge.git, &worktree).await?;
        let before =
            thread.turns.last().and_then(|t| t.commits.get(name)).unwrap_or(&project.base_commit);
        if head != *before {
            changed = true;
        }
        commits.insert(name.clone(), head);
    }
    if !changed && messages.is_empty() {
        return Ok(None);
    }
    thread.turns.push(Turn {
        build: build,
        commits: commits,
        ended_ms: now_ms(),
        kind: kind,
        messages: messages,
        number: number,
        started_ms: threads_updated(thread),
    });
    threads_write(forge, thread, &format!("Turn {}", number)).await?;
    return Ok(Some(number));
}

pub async fn threads_checkpoint(forge: &Forge, id: &str, note: &str) -> Result<Option<u64>, loga::Error> {
    let mut thread = threads_get(forge, id)?;
    let workspace = forge.workspaces.lock().await.get(id).cloned();
    if let Some(workspace) = &workspace {
        if workspace.ai.state.lock().await.status == AiStatus::Thinking {
            return Err(loga::err("Claude is working; wait for it or cancel it first"));
        }
    }
    let note = note.trim();
    let messages = if note.is_empty() {
        vec![]
    } else {
        vec![AiMessage {
            role: AiRole::User,
            text: note.to_string(),
            time: now_ms() as u64,
        }]
    };
    return threads_commit(forge, &mut thread, TurnKind::Manual, messages, None).await;
}

pub fn threads_rev(forge: &Forge, project: &str, rev: &str) -> Result<String, loga::Error> {
    let Some(rest) = rev.strip_prefix("thread:") else {
        return Ok(rev.to_string());
    };
    let (id, turn) = rest.split_once(':').context_with("Not a thread turn", ea!(rev = rev))?;
    let turn = turn.parse::<usize>().ok().context_with("Not a thread turn", ea!(rev = rev))?;
    let thread = threads_get(forge, id)?;
    let Some(base) = thread.projects.get(project) else {
        return Err(loga::err_with("The thread doesn't include the project", ea!(thread = id, project = project)));
    };
    if turn == 0 {
        return Ok(base.base_commit.clone());
    }
    let Some(turn) = thread.turns.get(turn - 1) else {
        return Err(loga::err_with("There's no such turn", ea!(thread = id, turn = turn)));
    };
    return Ok(turn.commits.get(project).unwrap_or(&base.base_commit).clone());
}

/// The thread's workspace: its editor over the worktrees, with a claude sandbox
/// that can write them and talk to the forge as the thread.
pub async fn threads_workspace(forge: &Arc<Forge>, id: &str) -> Result<Arc<Workspace>, loga::Error> {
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
    first merges the thread's target into it. Files in a syntax merge structurally: a conflict \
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
}

/// A thread's side of its workspace's claude session: the manual turn closes when a
/// prompt is sent, and the prompt and answer become an ai turn when claude finishes.
pub struct ThreadTurns {
    pub forge: Weak<Forge>,
    pub id: String,
}

impl AiTurns for ThreadTurns {
    fn session(&self) -> Option<AiResume> {
        let forge = self.forge.upgrade()?;
        let threads = forge.threads.lock().unwrap();
        let thread = &threads.get(&self.id)?.thread;
        if let Some(id) = &thread.ai_session {
            return Some(AiResume {
                fork_from: None,
                id: id.clone(),
            });
        }
        return Some(AiResume {
            fork_from: Some(thread.ai_fork.clone()?),
            id: uuid::Uuid::new_v4().to_string(),
        });
    }

    fn before_send(&self, session: &str, log: &Path, prompt: &str) -> BoxFuture<'_, Result<(), loga::Error>> {
        let session = session.to_string();
        let log = log.to_path_buf();
        let prompt = prompt.to_string();
        return Box::pin(async move {
            let Some(forge) = self.forge.upgrade() else {
                return Err(loga::err("The forge is shutting down"));
            };
            let _lock = forge.threads_lock.lock().await;
            if forge.ai_turns.lock().unwrap().contains_key(&self.id) {
                return Ok(());
            }
            if prompt.trim_start().starts_with('/') {
                return Ok(());
            }
            let mut thread = threads_get(&forge, &self.id)?;
            let lines = match std::fs::read_to_string(&log) {
                Ok(text) => text.lines().count(),
                Err(_) => 0,
            };
            if thread.ai_session.as_deref() != Some(&session) {
                thread.ai_session = Some(session.clone());
                thread.ai_fork = None;
                threads_write(&forge, &thread, "Session").await?;
            }
            threads_commit(&forge, &mut thread, TurnKind::Manual, vec![], None).await?;
            forge.ai_turns.lock().unwrap().insert(self.id.clone(), AiTurn {
                log: log,
                retries: 0,
                skip: lines,
            });
            return Ok(());
        });
    }

    fn after_result(&self, _session: &str, log: &Path) -> BoxFuture<'_, Option<String>> {
        let log = log.to_path_buf();
        return Box::pin(async move {
            let Some(forge) = self.forge.upgrade() else {
                return None;
            };
            let result: Result<Option<String>, loga::Error> = async {
                let _lock = forge.threads_lock.lock().await;
                let Some(retries) = forge.ai_turns.lock().unwrap().get(&self.id).map(|t| t.retries) else {
                    return Ok(None);
                };
                let mut thread = threads_get(&forge, &self.id)?;
                let workspace = forge.workspaces.lock().await.get(&self.id).cloned();
                let build = match &workspace {
                    Some(workspace) if threads_dirty(&forge, &thread).await? => Some(
                        threads_build(&forge, &thread, workspace).await,
                    ),
                    _ => None,
                };
                if let Some(build) = &build {
                    if !build.passed && retries < forge.build_retries {
                        if let Some(turn) = forge.ai_turns.lock().unwrap().get_mut(&self.id) {
                            turn.retries += 1;
                        }
                        let mut prompt =
                            "The build failed. Fix these errors, then run `merman-tool compile` to check again:"
                                .to_string();
                        for error in &build.errors {
                            prompt.push_str(&format!("\n- {} {}: {}", error.server, error.source, error.message));
                        }
                        return Ok(Some(prompt));
                    }
                }
                let Some(AiTurn { skip, .. }) = forge.ai_turns.lock().unwrap().remove(&self.id) else {
                    return Ok(None);
                };
                let messages = threads_turn_messages(&log, skip)?;
                if thread.title_auto && !thread.turns.iter().any(|t| t.kind == TurnKind::Ai) {
                    if let Some(first) = messages.iter().find(|m| m.role == AiRole::User) {
                        let line = first.text.lines().next().unwrap_or_default().trim();
                        let mut title = line.chars().take(80).collect::<String>();
                        if title.len() < line.len() {
                            title.push('\u{2026}');
                        }
                        if !title.is_empty() {
                            thread.title = title;
                        }
                    }
                }
                let built = match &build {
                    Some(build) if build.passed => "build passed".to_string(),
                    Some(build) => format!("build failed with {} errors", build.errors.len()),
                    None => "no changes".to_string(),
                };
                let turn = threads_commit(&forge, &mut thread, TurnKind::Ai, messages, build).await?;
                if let (Some(turn), Some(workspace)) = (turn, workspace) {
                    let commits =
                        thread
                            .turns
                            .last()
                            .map(|t| t.commits.iter().map(|(p, c)| format!("{} {}", p, &c[..c.len().min(10)])).collect::<Vec<_>>().join(", "))
                            .unwrap_or_default();
                    ai_message(
                        &log,
                        &workspace.ai.events,
                        AiRole::System,
                        format!("Turn {} recorded, {}: {}", turn, built, commits),
                    )?;
                }
                return Ok(None);
            }.await;
            match result {
                Ok(prompt) => return prompt,
                Err(e) => {
                    forge.log.log_err(loga::WARN, e.context_with("Error recording an ai turn", ea!(thread = self.id)));
                    return None;
                },
            }
        });
    }
}
