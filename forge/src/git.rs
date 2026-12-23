#[cfg(test)]
mod tests {
    use {
        std::path::PathBuf,
        super::*,
    };

    fn git() -> Git {
        return Git {
            email: "test@example.com".to_string(),
            env: vec![],
            name: "Test".to_string(),
        };
    }

    #[tokio::test]
    async fn git_flow() {
        let git = git();
        let dir = scratch();
        let repo = dir.join("p.git");
        git_init_bare(&git, &repo).await.unwrap();
        git_init_commit(&git, &repo, "start").await.unwrap();
        let branches = git_branches(&git, &repo).await.unwrap();
        assert_eq!(branches.len(), 1);
        assert_eq!(branches[0].name, "master");
        let base = git_rev(&git, &repo, "master").await.unwrap();
        assert_eq!(base, branches[0].commit);
        let worktree = dir.join("build").join("p");
        git_worktree_add(&git, &repo, "forge/b", Some("master"), &worktree).await.unwrap();
        assert!(!git_tree_dirty(&git, &worktree).await.unwrap());
        std::fs::create_dir_all(worktree.join("sub")).unwrap();
        std::fs::write(worktree.join("sub").join("a.txt"), "hello").unwrap();
        std::fs::write(worktree.join("b.txt"), "b").unwrap();
        assert!(git_tree_dirty(&git, &worktree).await.unwrap());
        assert!(!git_index_dirty(&git, &worktree).await.unwrap());
        git_add(&git, &worktree, &[worktree.join("sub").join("a.txt"), worktree.join("b.txt")]).await.unwrap();
        assert!(!git_tree_dirty(&git, &worktree).await.unwrap());
        assert!(git_index_dirty(&git, &worktree).await.unwrap());
        git_commit(&git, &worktree, "add files").await.unwrap();
        assert!(!git_index_dirty(&git, &worktree).await.unwrap());
        assert!(!git_merge_in_progress(&git, &worktree).await.unwrap());
        let head = git_head(&git, &worktree).await.unwrap();
        assert!(git_is_ancestor(&git, &repo, &base, &head).await.unwrap());
        assert!(!git_is_ancestor(&git, &repo, &head, &base).await.unwrap());
        let entries = git_tree_list(&git, &repo, "forge/b", "").await.unwrap();
        assert_eq!(
            entries.iter().map(|e| (e.name.as_str(), e.dir)).collect::<Vec<_>>(),
            vec![("sub", true), ("b.txt", false)]
        );
        let entries = git_tree_list(&git, &repo, &head, "sub").await.unwrap();
        assert_eq!(entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["a.txt"]);
        assert_eq!(git_blob_read(&git, &repo, "forge/b", "sub/a.txt").await.unwrap(), b"hello");
        assert!(git_tree_list(&git, &repo, "--output=x", "").await.is_err());
        let merge = git_commit_tree_merge(&git, &repo, &head, [&base, &head], "land").await.unwrap();
        assert!(git_update_ref(&git, &repo, "master", &merge, &head).await.is_err());
        git_update_ref(&git, &repo, "master", &merge, &base).await.unwrap();
        assert_eq!(git_rev(&git, &repo, "master").await.unwrap(), merge);
        git_merge_ff(&git, &worktree, &merge).await.unwrap();
        assert_eq!(git_head(&git, &worktree).await.unwrap(), merge);
        git_ref_write(&git, &repo, "refs/merman/threads/t", "thread.json", b"{\"a\":1}", "turn 1").await.unwrap();
        assert_eq!(
            git_ref_read(&git, &repo, "refs/merman/threads/t", "thread.json").await.unwrap(),
            Some(b"{\"a\":1}".to_vec())
        );
        git_ref_write(&git, &repo, "refs/merman/threads/t", "thread.json", b"{\"a\":2}", "turn 2").await.unwrap();
        assert_eq!(
            git_ref_read(&git, &repo, "refs/merman/threads/t", "thread.json").await.unwrap(),
            Some(b"{\"a\":2}".to_vec())
        );
        assert_eq!(git_ref_read(&git, &repo, "refs/merman/threads/u", "thread.json").await.unwrap(), None);
        assert_eq!(git_refs_list(&git, &repo, "refs/merman/threads/").await.unwrap(), vec!["t".to_string()]);
        assert_eq!(git_merge_base(&git, &repo, &base, &head).await.unwrap(), base);
        let branches = git_branches(&git, &repo).await.unwrap();
        assert!(branches.iter().all(|b| b.name != "t"));
        std::fs::write(worktree.join("c.txt"), "c").unwrap();
        git_add_all(&git, &worktree).await.unwrap();
        assert!(git_index_dirty(&git, &worktree).await.unwrap());
        git_commit(&git, &worktree, "add c").await.unwrap();
        git_branch_rename(&git, &repo, "forge/b", "merman/b").await.unwrap();
        let moved = dir.join("thread").join("p");
        std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
        git_worktree_move(&git, &repo, &worktree, &moved).await.unwrap();
        assert_eq!(git_line(git_ok(&git, &moved, &["rev-parse", "--abbrev-ref", "HEAD"]).await.unwrap()), "merman/b");
        let worktree = moved;
        git_worktree_configure(&git, &dir, &worktree).await.unwrap();
        assert_eq!(
            git_line(git_ok(&git, &worktree, &["config", "merge.merman.driver"]).await.unwrap()),
            "merman-tool merge %O %A %B %P"
        );
        let clone = dir.join("clone.git");
        git_clone_bare(&git, &repo, &clone).await.unwrap();
        let names = git_branches(&git, &clone).await.unwrap().into_iter().map(|b| b.name).collect::<Vec<_>>();
        assert!(names.contains(&"master".to_string()) && names.contains(&"merman/b".to_string()));
        assert!(git_conflicts(&git, &worktree).await.unwrap().is_empty());
        let diff = git_diff(&git, &repo, &dir, &base, &head).await.unwrap();
        assert!(diff.contains("+hello"), "{}", diff);
        git_worktree_remove(&git, &repo, &worktree, None).await.unwrap();
        assert!(!worktree.exists());
        git_worktree_add(&git, &repo, "merman/b", None, &worktree).await.unwrap();
        assert_eq!(
            git_line(git_ok(&git, &worktree, &["rev-parse", "--abbrev-ref", "HEAD"]).await.unwrap()),
            "merman/b"
        );
        let other = dir.join("other");
        git_worktree_add(&git, &repo, "merman/c", Some("master"), &other).await.unwrap();
        std::fs::write(other.join("d.txt"), "d").unwrap();
        git_add_all(&git, &other).await.unwrap();
        git_commit(&git, &other, "add d").await.unwrap();
        let d = git_head(&git, &other).await.unwrap();
        assert!(git_merge(&git, &worktree, &d, "merge d").await.unwrap());
        assert!(git_is_ancestor(&git, &repo, &d, &git_head(&git, &worktree).await.unwrap()).await.unwrap());
        std::fs::write(other.join("c.txt"), "theirs").unwrap();
        git_add_all(&git, &other).await.unwrap();
        git_commit(&git, &other, "change c").await.unwrap();
        std::fs::write(worktree.join("c.txt"), "ours").unwrap();
        git_add_all(&git, &worktree).await.unwrap();
        git_commit(&git, &worktree, "change c too").await.unwrap();
        assert!(!git_merge(&git, &worktree, &git_head(&git, &other).await.unwrap(), "merge c").await.unwrap());
        assert!(git_merge_in_progress(&git, &worktree).await.unwrap());
        assert_eq!(git_conflicts(&git, &worktree).await.unwrap(), vec!["c.txt".to_string()]);
        std::fs::write(worktree.join("c.txt"), "both").unwrap();
        git_add_all(&git, &worktree).await.unwrap();
        assert!(git_conflicts(&git, &worktree).await.unwrap().is_empty());
        assert!(git_index_dirty(&git, &worktree).await.unwrap());
        git_commit(&git, &worktree, "resolved").await.unwrap();
        assert!(!git_merge_in_progress(&git, &worktree).await.unwrap());
        git_worktree_remove(&git, &repo, &other, Some("merman/c")).await.unwrap();
        git_worktree_remove(&git, &repo, &worktree, Some("merman/b")).await.unwrap();
        assert!(git_branches(&git, &repo).await.unwrap().iter().all(|b| b.name == "master"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("merman-forge-git-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        return dir;
    }
}

use {
    loga::{
        ResultContext,
        ea,
    },
    std::{
        ffi::OsString,
        path::{
            Path,
            PathBuf,
        },
    },
    tokio::process::Command,
};

pub struct Branch {
    pub commit: String,
    pub name: String,
    pub time_ms: i64,
}

#[derive(Clone)]
pub struct Git {
    pub email: String,
    pub env: Vec<(OsString, OsString)>,
    pub name: String,
}

pub async fn git_add(git: &Git, worktree: &Path, paths: &[PathBuf]) -> Result<(), loga::Error> {
    let mut args = vec!["add".to_string(), "--".to_string()];
    args.extend(paths.iter().map(|p| p.to_string_lossy().into_owned()));
    git_ok(git, worktree, &args.iter().map(|a| a.as_str()).collect::<Vec<_>>()).await?;
    return Ok(());
}

pub async fn git_add_all(git: &Git, worktree: &Path) -> Result<(), loga::Error> {
    git_ok(git, worktree, &["add", "-A"]).await?;
    return Ok(());
}

pub fn git_auth_config(token: &str) -> String {
    use base64::Engine;

    return format!(
        "http.extraheader=AUTHORIZATION: basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("x-access-token:{}", token))
    );
}

pub async fn git_blob_read(git: &Git, repo: &Path, rev: &str, path: &str) -> Result<Vec<u8>, loga::Error> {
    let commit = git_rev(git, repo, rev).await?;
    return git_ok(git, repo, &["cat-file", "blob", &format!("{}:{}", commit, path)]).await;
}

pub async fn git_branch_rename(git: &Git, repo: &Path, from: &str, to: &str) -> Result<(), loga::Error> {
    git_ok(git, repo, &["branch", "-q", "-m", from, to]).await?;
    return Ok(());
}

pub async fn git_branches(git: &Git, repo: &Path) -> Result<Vec<Branch>, loga::Error> {
    let out =
        git_ok(
            git,
            repo,
            &["for-each-ref", "--format=%(refname:short)%00%(objectname)%00%(committerdate:unix)", "refs/heads"],
        ).await?;
    let mut branches = vec![];
    for line in String::from_utf8_lossy(&out).lines() {
        let mut parts = line.split('\0');
        let (Some(name), Some(commit), Some(time)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        branches.push(Branch {
            name: name.to_string(),
            commit: commit.to_string(),
            time_ms: time.parse::<i64>().unwrap_or(0) * 1000,
        });
    }
    branches.sort_by(|a, b| b.time_ms.cmp(&a.time_ms).then_with(|| a.name.cmp(&b.name)));
    return Ok(branches);
}

pub async fn git_clone_bare(git: &Git, from: &Path, repo: &Path) -> Result<(), loga::Error> {
    let parent = repo.parent().unwrap();
    git_ok(
        git,
        parent,
        &["clone", "-q", "--bare", "--no-local", &from.to_string_lossy(), &repo.to_string_lossy()],
    ).await?;
    return Ok(());
}

pub async fn git_clone_github(git: &Git, remote: &str, repo: &Path, token: Option<&str>) -> Result<(), loga::Error> {
    let parent = repo.parent().unwrap();
    let url = format!("https://github.com/{}.git", remote);
    let mut args = vec![];
    let auth = token.map(git_auth_config);
    if let Some(auth) = &auth {
        args.push("-c");
        args.push(auth);
    }
    args.extend(["clone", "-q", "--bare", &url]);
    let dest = repo.to_string_lossy().into_owned();
    args.push(&dest);
    git_ok(git, parent, &args).await?;
    return Ok(());
}

pub async fn git_commit(git: &Git, worktree: &Path, message: &str) -> Result<(), loga::Error> {
    git_ok(git, worktree, &["commit", "-q", "--no-verify", "-m", message]).await?;
    return Ok(());
}

pub async fn git_commit_tree_merge(
    git: &Git,
    repo: &Path,
    tree_of: &str,
    parents: [&str; 2],
    message: &str,
) -> Result<String, loga::Error> {
    return Ok(
        git_line(
            git_ok(
                git,
                repo,
                &["commit-tree", &format!("{}^{{tree}}", tree_of), "-p", parents[0], "-p", parents[1], "-m", message],
            ).await?,
        ),
    );
}

/// The files of an in-progress merge that still need resolving: paths git marks as
/// unmerged, and the conflict files the structural merge writes.
pub async fn git_conflicts(git: &Git, worktree: &Path) -> Result<Vec<String>, loga::Error> {
    let mut files = vec![];
    for path in git_ok(git, worktree, &["diff", "--name-only", "--diff-filter=U", "-z"]).await?.split(|b| *b == 0) {
        if !path.is_empty() {
            files.push(String::from_utf8_lossy(path).into_owned());
        }
    }
    let out = git_ok(git, worktree, &["status", "--porcelain=v1", "-z", "--untracked-files=all"]).await?;
    let mut records = out.split(|b| *b == 0);
    while let Some(record) = records.next() {
        if record.len() < 4 {
            continue;
        }
        let path = String::from_utf8_lossy(&record[3..]).into_owned();
        if path.ends_with(".merman-conflict.json") && !files.contains(&path) {
            files.push(path);
        }
        if record[0] == b'R' || record[0] == b'C' {
            records.next();
        }
    }
    return Ok(files);
}

/// The unified diff between two commits, with the store's attributes so syntax
/// files show as their JSON.
pub async fn git_diff(git: &Git, repo: &Path, store_dir: &Path, from: &str, to: &str) -> Result<String, loga::Error> {
    let attributes = format!("core.attributesFile={}", store_dir.join("gitattributes").to_string_lossy());
    let out =
        git_ok(
            git,
            repo,
            &["-c", &attributes, "-c", "diff.merman.textconv=merman-tool show", "diff", "--no-color", from, to],
        ).await?;
    return Ok(String::from_utf8_lossy(&out).into_owned());
}

pub async fn git_head(git: &Git, worktree: &Path) -> Result<String, loga::Error> {
    return Ok(git_line(git_ok(git, worktree, &["rev-parse", "HEAD"]).await?));
}

pub async fn git_index_dirty(git: &Git, worktree: &Path) -> Result<bool, loga::Error> {
    return Ok(!git_yes(git, worktree, &["diff", "--cached", "--quiet"]).await?);
}

pub async fn git_init_bare(git: &Git, repo: &Path) -> Result<(), loga::Error> {
    let parent = repo.parent().unwrap();
    git_ok(git, parent, &["init", "-q", "--bare", "-b", "master", &repo.to_string_lossy()]).await?;
    return Ok(());
}

pub async fn git_init_commit(git: &Git, repo: &Path, message: &str) -> Result<(), loga::Error> {
    let ran = git_run(git, repo, &["mktree"], Some(b"")).await?;
    if ran.code != Some(0) {
        return Err(loga::err_with("git mktree failed", ea!(repo = repo.display(), stderr = ran.stderr)));
    }
    let tree = git_line(ran.stdout);
    let commit = git_line(git_ok(git, repo, &["commit-tree", &tree, "-m", message]).await?);
    git_ok(git, repo, &["update-ref", "refs/heads/master", &commit, ""]).await?;
    return Ok(());
}

pub async fn git_is_ancestor(git: &Git, repo: &Path, ancestor: &str, descendant: &str) -> Result<bool, loga::Error> {
    return git_yes(git, repo, &["merge-base", "--is-ancestor", ancestor, descendant]).await;
}

pub fn git_line(stdout: Vec<u8>) -> String {
    return String::from_utf8_lossy(&stdout).trim().to_string();
}

/// Merges `commit` into the worktree's branch; false means it conflicted and the
/// merge is left in progress for someone to resolve.
pub async fn git_merge(git: &Git, worktree: &Path, commit: &str, message: &str) -> Result<bool, loga::Error> {
    return git_yes(git, worktree, &["merge", "-q", "--no-ff", "--no-edit", "-m", message, commit]).await;
}

pub async fn git_merge_base(git: &Git, repo: &Path, a: &str, b: &str) -> Result<String, loga::Error> {
    return Ok(git_line(git_ok(git, repo, &["merge-base", a, b]).await?));
}

pub async fn git_merge_ff(git: &Git, worktree: &Path, commit: &str) -> Result<(), loga::Error> {
    git_ok(git, worktree, &["merge", "-q", "--ff-only", commit]).await?;
    return Ok(());
}

pub async fn git_merge_in_progress(git: &Git, worktree: &Path) -> Result<bool, loga::Error> {
    return git_yes(git, worktree, &["rev-parse", "-q", "--verify", "MERGE_HEAD"]).await;
}

pub async fn git_ok(git: &Git, dir: &Path, args: &[&str]) -> Result<Vec<u8>, loga::Error> {
    let ran = git_run(git, dir, args, None).await?;
    if ran.code != Some(0) {
        return Err(
            loga::err_with(
                "git failed",
                ea!(dir = dir.display(), args = args.join(" "), code = format!("{:?}", ran.code), stderr = ran.stderr),
            ),
        );
    }
    return Ok(ran.stdout);
}

pub async fn git_push(git: &Git, repo: &Path, branch: &str, token: Option<&str>) -> Result<(), loga::Error> {
    let mut args = vec![];
    let auth = token.map(git_auth_config);
    if let Some(auth) = &auth {
        args.push("-c");
        args.push(auth);
    }
    let refspec = format!("refs/heads/{}:refs/heads/{}", branch, branch);
    args.extend(["push", "-q", "origin", &refspec]);
    git_ok(git, repo, &args).await?;
    return Ok(());
}

pub async fn git_ref_read(
    git: &Git,
    repo: &Path,
    refname: &str,
    file: &str,
) -> Result<Option<Vec<u8>>, loga::Error> {
    if !git_yes(git, repo, &["rev-parse", "-q", "--verify", refname]).await? {
        return Ok(None);
    }
    return Ok(Some(git_ok(git, repo, &["cat-file", "blob", &format!("{}:{}", refname, file)]).await?));
}

pub async fn git_ref_write(
    git: &Git,
    repo: &Path,
    refname: &str,
    file: &str,
    contents: &[u8],
    message: &str,
) -> Result<(), loga::Error> {
    let ran = git_run(git, repo, &["hash-object", "-w", "--stdin"], Some(contents)).await?;
    if ran.code != Some(0) {
        return Err(loga::err_with("git hash-object failed", ea!(repo = repo.display(), stderr = ran.stderr)));
    }
    let blob = git_line(ran.stdout);
    let ran = git_run(git, repo, &["mktree"], Some(format!("100644 blob {}\t{}\n", blob, file).as_bytes())).await?;
    if ran.code != Some(0) {
        return Err(loga::err_with("git mktree failed", ea!(repo = repo.display(), stderr = ran.stderr)));
    }
    let tree = git_line(ran.stdout);
    let old = if git_yes(git, repo, &["rev-parse", "-q", "--verify", refname]).await? {
        Some(git_line(git_ok(git, repo, &["rev-parse", refname]).await?))
    } else {
        None
    };
    let mut args = vec!["commit-tree", &tree];
    if let Some(old) = &old {
        args.extend(["-p", old]);
    }
    args.extend(["-m", message]);
    let commit = git_line(git_ok(git, repo, &args).await?);
    git_ok(git, repo, &["update-ref", refname, &commit, old.as_deref().unwrap_or("")]).await?;
    return Ok(());
}

pub async fn git_refs_list(git: &Git, repo: &Path, prefix: &str) -> Result<Vec<String>, loga::Error> {
    let out = git_ok(git, repo, &["for-each-ref", "--format=%(refname)", prefix]).await?;
    return Ok(
        String::from_utf8_lossy(&out)
            .lines()
            .filter_map(|l| l.strip_prefix(prefix))
            .map(|l| l.to_string())
            .collect(),
    );
}

pub async fn git_rev(git: &Git, repo: &Path, rev: &str) -> Result<String, loga::Error> {
    if !{
        let rev: &str = rev;
        (|| -> bool {
            return !rev.is_empty() && !rev.starts_with('-') && !rev.contains(':') && !rev.contains("..") &&
                !rev.chars().any(|c| c.is_whitespace() || c.is_control() || "~^?*[\\".contains(c));
        })()
    } {
        return Err(loga::err_with("Not a branch or commit", ea!(rev = rev)));
    }
    return Ok(
        git_line(git_ok(git, repo, &["rev-parse", "--verify", "-q", &format!("{}^{{commit}}", rev)]).await?),
    );
}

async fn git_run(git: &Git, dir: &Path, args: &[&str], stdin: Option<&[u8]>) -> Result<Ran, loga::Error> {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", &git.name)
        .env("GIT_AUTHOR_EMAIL", &git.email)
        .env("GIT_COMMITTER_NAME", &git.name)
        .env("GIT_COMMITTER_EMAIL", &git.email)
        .env("GIT_TERMINAL_PROMPT", "0")
        .envs(git.env.iter().map(|(k, v)| (k, v)))
        .stdin(if stdin.is_some() {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child =
        command.spawn().context_with("Error starting git", ea!(dir = dir.display(), args = args.join(" ")))?;
    if let Some(input) = stdin {
        use tokio::io::AsyncWriteExt;

        let mut pipe = child.stdin.take().unwrap();
        pipe.write_all(input).await.context("Error writing to git")?;
        drop(pipe);
    }
    let output =
        child
            .wait_with_output()
            .await
            .context_with("Error running git", ea!(dir = dir.display(), args = args.join(" ")))?;
    return Ok(Ran {
        code: output.status.code(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        stdout: output.stdout,
    });
}

pub async fn git_tree_dirty(git: &Git, worktree: &Path) -> Result<bool, loga::Error> {
    let out = git_ok(git, worktree, &["status", "--porcelain=v1", "-z"]).await?;
    let mut records = out.split(|b| *b == 0);
    while let Some(record) = records.next() {
        if record.len() < 4 {
            continue;
        }
        if record[1] != b' ' {
            return Ok(true);
        }
        if record[0] == b'R' || record[0] == b'C' {
            records.next();
        }
    }
    return Ok(false);
}

pub async fn git_tree_list(git: &Git, repo: &Path, rev: &str, dir: &str) -> Result<Vec<TreeEntry>, loga::Error> {
    let commit = git_rev(git, repo, rev).await?;
    let spec = if dir.is_empty() {
        format!("{}^{{tree}}", commit)
    } else {
        format!("{}:{}", commit, dir)
    };
    let out = git_ok(git, repo, &["ls-tree", "-z", &spec]).await?;
    let mut dirs = vec![];
    let mut files = vec![];
    for record in out.split(|b| *b == 0) {
        let record = String::from_utf8_lossy(record);
        let Some((meta, name)) = record.split_once('\t') else {
            continue;
        };
        match meta.split(' ').nth(1) {
            Some("tree") => dirs.push(TreeEntry {
                dir: true,
                name: name.to_string(),
            }),
            Some("blob") => files.push(TreeEntry {
                dir: false,
                name: name.to_string(),
            }),
            _ => { },
        }
    }
    dirs.sort_by(|a, b| a.name.cmp(&b.name));
    files.sort_by(|a, b| a.name.cmp(&b.name));
    dirs.append(&mut files);
    return Ok(dirs);
}

pub async fn git_update_ref(
    git: &Git,
    repo: &Path,
    branch: &str,
    new: &str,
    expected_old: &str,
) -> Result<(), loga::Error> {
    git_ok(git, repo, &["update-ref", &format!("refs/heads/{}", branch), new, expected_old]).await?;
    return Ok(());
}

/// Adds a worktree on `branch`, creating the branch at `start` when given, else
/// checking out the existing branch.
pub async fn git_worktree_add(
    git: &Git,
    repo: &Path,
    branch: &str,
    start: Option<&str>,
    dest: &Path,
) -> Result<(), loga::Error> {
    let dest = dest.to_string_lossy();
    match start {
        Some(start) => git_ok(git, repo, &["worktree", "add", "-q", "-b", branch, &dest, start]).await?,
        None => git_ok(git, repo, &["worktree", "add", "-q", &dest, branch]).await?,
    };
    return Ok(());
}

pub async fn git_worktree_configure(git: &Git, store_dir: &Path, worktree: &Path) -> Result<(), loga::Error> {
    for (
        key,
        value,
    ) in [
        ("core.attributesFile", store_dir.join("gitattributes").to_string_lossy().into_owned()),
        ("merge.merman.name", "merman structural merge".to_string()),
        ("merge.merman.driver", "merman-tool merge %O %A %B %P".to_string()),
        ("diff.merman.textconv", "merman-tool show".to_string()),
    ] {
        git_ok(git, worktree, &["config", key, &value]).await?;
    }
    return Ok(());
}

pub async fn git_worktree_move(git: &Git, repo: &Path, from: &Path, to: &Path) -> Result<(), loga::Error> {
    git_ok(git, repo, &["worktree", "move", &from.to_string_lossy(), &to.to_string_lossy()]).await?;
    return Ok(());
}

/// Removes a worktree, and its branch when given.
pub async fn git_worktree_remove(
    git: &Git,
    repo: &Path,
    dest: &Path,
    branch: Option<&str>,
) -> Result<(), loga::Error> {
    git_ok(git, repo, &["worktree", "remove", "--force", &dest.to_string_lossy()]).await?;
    if let Some(branch) = branch {
        git_ok(git, repo, &["branch", "-q", "-D", branch]).await?;
    }
    return Ok(());
}

async fn git_yes(git: &Git, dir: &Path, args: &[&str]) -> Result<bool, loga::Error> {
    let ran = git_run(git, dir, args, None).await?;
    match ran.code {
        Some(0) => return Ok(true),
        Some(1) => return Ok(false),
        code => return Err(
            loga::err_with(
                "git failed",
                ea!(dir = dir.display(), args = args.join(" "), code = format!("{:?}", code), stderr = ran.stderr),
            ),
        ),
    }
}

struct Ran {
    code: Option<i32>,
    stderr: String,
    stdout: Vec<u8>,
}

pub struct TreeEntry {
    pub dir: bool,
    pub name: String,
}
