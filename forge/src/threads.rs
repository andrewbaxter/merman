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
    std::collections::BTreeMap,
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

pub async fn threads_checkpoint(forge: &Forge, id: &str, note: &str) -> Result<Option<u64>, loga::Error> {
    let mut thread = threads_get(forge, id)?;
    if thread.state != ThreadState::Open {
        return Err(loga::err_with("The thread isn't open", ea!(thread = id)));
    }
    let workspace = forge.workspaces.lock().await.get(id).cloned();
    if let Some(workspace) = &workspace {
        if workspace.ai.state.lock().await.status != AiStatus::Off {
            return Err(loga::err("An ai session is running; wait for it or cancel it first"));
        }
        workspace.workspace_flush();
    }
    let dir = forge.store.store_thread(id);
    let number = thread.turns.len() as u64 + 1;
    let note = note.trim();
    let (subject, body) = match note.split_once('\n') {
        Some((subject, body)) => (subject.trim(), body.trim()),
        None if note.is_empty() => (thread.title.as_str(), ""),
        None => (note, ""),
    };
    let mut message = subject.to_string();
    if !body.is_empty() {
        message.push_str("\n\n");
        message.push_str(body);
    }
    message.push_str(&format!("\n\nMerman-Thread: {}\nMerman-Turn: {}\n", id, number));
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
    if !changed && note.is_empty() {
        return Ok(None);
    }
    let now = now_ms();
    thread.turns.push(Turn {
        build: None,
        commits: commits,
        ended_ms: now,
        kind: TurnKind::Manual,
        messages: if note.is_empty() {
            vec![]
        } else {
            vec![AiMessage {
                role: AiRole::User,
                text: note.to_string(),
                time: now as u64,
            }]
        },
        number: number,
        started_ms: threads_updated(&thread),
    });
    threads_write(forge, &thread, &format!("Turn {}", number)).await?;
    return Ok(Some(number));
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
