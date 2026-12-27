use {
    crate::{
        Forge,
        git::{
            git_default_branch,
            git_head,
            git_ok,
            git_rev,
            git_worktree_add,
            git_worktree_remove,
        },
        store::dbm,
    },
    good_ormning::sqlite::good_query_many,
    loga::{
        ResultContext,
        ea,
    },
    merman_api::{
        ForgeEvent,
        ForgeEventChanged,
        forge_rev_encode,
    },
    merman_langserver::{
        Announce,
        Compiled,
        Source,
    },
    merman_server::langserver::{
        LangNote,
        langservers_observe,
    },
    std::{
        collections::BTreeSet,
        path::PathBuf,
        sync::Arc,
    },
};

pub fn registry_observe(forge: &Arc<Forge>) {
    let mut notes = langservers_observe(&forge.registry.langservers);
    tokio::spawn({
        let forge = Arc::downgrade(forge);
        async move {
            while let Some(note) = notes.recv().await {
                let Some(forge) = forge.upgrade() else {
                    return;
                };
                let mut gone = vec![];
                let mut added = None;
                {
                    let mut compiles = forge.registry_compiles.lock().unwrap();
                    match note {
                        LangNote::Announce(note) => match note.announce {
                            Announce::Compiled(compiled) => {
                                let source = match &compiled.source {
                                    Source::Local(local) => local.path.clone(),
                                    Source::Remote(remote) => remote.spec.clone(),
                                };
                                let key = (note.server, source, compiled.import_state);
                                gone.extend(compiles.remove(&key));
                                added = Some(compiled.clone());
                                compiles.insert(key, compiled);
                            },
                            Announce::Dirty(dirty) => {
                                compiles.retain(|(server, source, _), compiled| {
                                    let keep = *server != note.server || *source != dirty.path;
                                    if !keep {
                                        gone.push(compiled.clone());
                                    }
                                    return keep;
                                });
                            },
                            Announce::Removed(removed) => {
                                compiles.retain(|(server, source, _), compiled| {
                                    let keep = *server != note.server || *source != removed.path;
                                    if !keep {
                                        gone.push(compiled.clone());
                                    }
                                    return keep;
                                });
                            },
                            Announce::Project(_) | Announce::Settled(_) => { },
                        },
                        LangNote::Stopped(stopped) => {
                            compiles.retain(|(server, _, _), compiled| {
                                let keep = *server != stopped;
                                if !keep {
                                    gone.push(compiled.clone());
                                }
                                return keep;
                            });
                        },
                    }
                }
                let mut touched = BTreeSet::new();
                for compiled in gone.iter().chain(added.iter()) {
                    for error in &compiled.errors {
                        if let Source::Local(local) = &error.location.source {
                            touched.insert(PathBuf::from(&local.path));
                        }
                    }
                }
                let dir = forge.store.store_registry();
                for path in touched {
                    let Ok(inner) = path.strip_prefix(&dir) else {
                        continue;
                    };
                    let mut components = inner.components();
                    let Some(project) = components.next() else {
                        continue;
                    };
                    let project = project.as_os_str().to_string_lossy().into_owned();
                    let file = components.as_path().to_string_lossy().into_owned();
                    match git_default_branch(&forge.git, &forge.store.store_repo(&project)).await {
                        Ok(branch) => _ =
                            forge
                                .events
                                .send(
                                    ForgeEvent::Changed(
                                        ForgeEventChanged {
                                            path: format!(
                                                "forge:/project/{}/code/{}/{}",
                                                project,
                                                forge_rev_encode(&branch),
                                                file
                                            ),
                                        },
                                    ),
                                ),
                        Err(e) => forge
                            .log
                            .log_err(
                                loga::WARN,
                                e.context_with(
                                    "Error finding the default branch for a registry compile",
                                    ea!(project = project),
                                ),
                            ),
                    }
                }
            }
        }
    });
    return;
}

pub async fn registry_sync(forge: &Forge) -> Result<(), loga::Error> {
    let _lock = forge.registry_lock.lock().await;
    let dir = forge.store.store_registry();
    std::fs::create_dir_all(&dir).context_with("Error creating the plugin registry", ea!(dir = dir.display()))?;
    let visible =
        good_query_many!(
            dbm,
            "select name, hidden from project";
            &mut *forge.store.db.lock().unwrap()
        )
            .map_err(|e| loga::err(e.to_string()))?
            .into_iter()
            .filter(|p| p.hidden == 0)
            .map(|p| p.name)
            .collect::<BTreeSet<_>>();
    let mut errors = vec![];
    for entry in std::fs::read_dir(
        &dir,
    ).context_with("Error listing the plugin registry", ea!(dir = dir.display()))? {
        let entry = entry.context_with("Error listing the plugin registry", ea!(dir = dir.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if visible.contains(&name) {
            continue;
        }
        let repo = forge.store.store_repo(&name);
        let removed = if repo.exists() {
            git_worktree_remove(&forge.git, &repo, &entry.path(), None).await
        } else {
            std::fs::remove_dir_all(entry.path()).context("Error removing a gone project's registry worktree")
        };
        if let Err(e) = removed {
            errors.push(e.context_with("Error removing a project from the plugin registry", ea!(project = name)));
        }
    }
    for name in visible {
        let repo = forge.store.store_repo(&name);
        let worktree = dir.join(&name);
        let synced: Result<(), loga::Error> = async {
            let branch = git_default_branch(&forge.git, &repo).await?;
            let commit = git_rev(&forge.git, &repo, &branch).await?;
            if !worktree.exists() {
                git_worktree_add(&forge.git, &repo, &commit, None, &worktree).await?;
            } else if git_head(&forge.git, &worktree).await? != commit {
                git_ok(&forge.git, &worktree, &["checkout", "-q", "-f", "--detach", &commit]).await?;
            }
            return Ok(());
        }.await;
        if let Err(e) = synced {
            errors.push(e.context_with("Error updating a project in the plugin registry", ea!(project = name)));
        }
    }
    if !errors.is_empty() {
        return Err(loga::agg_err("Error syncing the plugin registry", errors));
    }
    return Ok(());
}

pub type RegistryCompiles = std::collections::BTreeMap<(String, String, i64), Compiled>;
