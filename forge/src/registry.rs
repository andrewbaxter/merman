use {
    crate::{
        Forge,
        git::{
            git_head,
            git_line,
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
    std::collections::BTreeSet,
};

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
            let branch = git_line(git_ok(&forge.git, &repo, &["symbolic-ref", "--short", "HEAD"]).await?);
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
