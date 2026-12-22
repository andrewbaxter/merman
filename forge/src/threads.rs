use {
    crate::{
        Forge,
        git::{
            git_add_all,
            git_commit,
            git_head,
            git_index_dirty,
            git_merge_in_progress,
            git_ref_write,
            git_worktree_add,
            git_worktree_configure,
        },
        store::now_ms,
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
        TurnKind,
    },
    merman_server::ai::{
        AiTurns,
        ai_message,
    },
    std::{
        collections::BTreeMap,
        sync::Weak,
    },
};

pub const THREAD_FILE: &str = "thread.json";
pub const THREAD_REF: &str = "refs/merman/threads/";

pub struct ThreadIndex {
    pub thread: Thread,
    pub updated_ms: i64,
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

pub async fn threads_worktree_add(forge: &Forge, id: &str, project: &str, commit: &str) -> Result<(), loga::Error> {
    let worktree = forge.store.store_thread(id).join(project);
    git_worktree_add(&forge.git, &forge.store.store_repo(project), commit, &threads_branch(id), &worktree).await?;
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
) -> Result<Option<u64>, loga::Error> {
    if thread.state != ThreadState::Open {
        return Err(loga::err_with("The thread isn't open", ea!(thread = thread.id)));
    }
    let workspace = forge.workspaces.lock().await.get(&thread.id).cloned();
    if let Some(workspace) = &workspace {
        workspace.workspace_flush();
    }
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
        if git_merge_in_progress(&forge.git, &worktree).await? {
            return Err(loga::err_with("The project is in the middle of a merge", ea!(project = name)));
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
        build: None,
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
    return threads_commit(forge, &mut thread, TurnKind::Manual, messages).await;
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

/// A thread's side of its workspace's claude session: the manual turn closes when a
/// prompt is sent, and the prompt and answer become an ai turn when claude finishes.
pub struct ThreadTurns {
    pub forge: Weak<Forge>,
    pub id: String,
}

impl AiTurns for ThreadTurns {
    fn session(&self) -> Option<String> {
        let forge = self.forge.upgrade()?;
        let threads = forge.threads.lock().unwrap();
        return threads.get(&self.id)?.thread.ai_session.clone();
    }

    fn before_send(&self, session: &str, prompt: &str) -> BoxFuture<'_, Result<(), loga::Error>> {
        let session = session.to_string();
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
            let log = forge.store.dir.join("ai").join(&self.id).join(format!("{}.jsonl", session));
            let lines = match std::fs::read_to_string(&log) {
                Ok(text) => text.lines().count(),
                Err(_) => 0,
            };
            if thread.ai_session.as_deref() != Some(&session) {
                thread.ai_session = Some(session.clone());
                threads_write(&forge, &thread, "Session").await?;
            }
            threads_commit(&forge, &mut thread, TurnKind::Manual, vec![]).await?;
            forge.ai_turns.lock().unwrap().insert(self.id.clone(), lines);
            return Ok(());
        });
    }

    fn after_result(&self, session: &str) -> BoxFuture<'_, ()> {
        let session = session.to_string();
        return Box::pin(async move {
            let Some(forge) = self.forge.upgrade() else {
                return;
            };
            let result: Result<(), loga::Error> = async {
                let _lock = forge.threads_lock.lock().await;
                let Some(skip) = forge.ai_turns.lock().unwrap().remove(&self.id) else {
                    return Ok(());
                };
                let log = forge.store.dir.join("ai").join(&self.id).join(format!("{}.jsonl", session));
                let text =
                    std::fs::read_to_string(
                        &log,
                    ).context_with("Error reading the transcript", ea!(path = log.display()))?;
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
                let mut thread = threads_get(&forge, &self.id)?;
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
                let turn = threads_commit(&forge, &mut thread, TurnKind::Ai, messages).await?;
                let workspace = forge.workspaces.lock().await.get(&self.id).cloned();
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
                        format!("Turn {} recorded: {}", turn, commits),
                    )?;
                }
                return Ok(());
            }.await;
            if let Err(e) = result {
                forge.log.log_err(loga::WARN, e.context_with("Error recording an ai turn", ea!(thread = self.id)));
            }
        });
    }
}
