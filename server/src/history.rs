#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doc_history() {
        let dir = std::env::temp_dir().join(format!("merman_doc_history_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("strokes.bin");
        let history = History {
            db: Mutex::new(dbm::migrate(rusqlite::Connection::open_in_memory().unwrap(), None).unwrap()),
            docs: Mutex::new(HashMap::new()),
            files: Mutex::new(HashMap::new()),
            written: Box::new(|_| { }),
        };
        let mut docs = HashMap::new();
        {
            let mut db = history.db.lock().unwrap();
            let state = history.history_doc_state(&mut db, &mut docs, &path).unwrap();
            assert!(state.contents.is_empty());
            assert_eq!(state.position, 0);
            history_doc_level_push(&mut db, state, "e1", b"L1", b"AB".to_vec()).unwrap();
            assert_eq!((state.position, state.revision, state.dirty), (1, 1, true));
        }
        {
            let mut held = history.docs.lock().unwrap();
            held.insert(path.clone(), docs.remove(&path).unwrap());
        }
        history.history_doc_write(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"AB");
        let mut docs = HashMap::new();
        docs.insert(path.clone(), history.docs.lock().unwrap().remove(&path).unwrap());
        let mut db = history.db.lock().unwrap();
        let state = docs.get_mut(&path).unwrap();
        assert!(!state.dirty);
        std::fs::write(&path, b"XY").unwrap();
        assert!(history_doc_take_disk(&mut db, state, &path).unwrap());
        assert_eq!((state.contents.clone(), state.position, state.dirty), (b"XY".to_vec(), 2, false));
        let level = good_query_opt!(
            dbm,
            "select editor, data from doc_level where doc = ${i64 = state.id} and seq = ${i64 = 1}";
            &mut *db
        ).unwrap().unwrap();
        assert_eq!((level.editor, level.data), ("".to_string(), vec![]));
        let mut reloaded = HashMap::new();
        let state = history.history_doc_state(&mut db, &mut reloaded, &path).unwrap();
        assert_eq!((state.contents.clone(), state.position), (b"XY".to_vec(), 2));
        std::fs::write(&path, b"ZZ").unwrap();
        let mut reloaded = HashMap::new();
        let state = history.history_doc_state(&mut db, &mut reloaded, &path).unwrap();
        assert_eq!((state.contents.clone(), state.position), (b"ZZ".to_vec(), 0));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rename_and_delete() {
        let dir = std::env::temp_dir().join(format!("merman_rename_delete_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let path = dir.join("sub").join("a.json");
        std::fs::write(&path, "[]").unwrap();
        let history = History {
            db: Mutex::new(dbm::migrate(rusqlite::Connection::open_in_memory().unwrap(), None).unwrap()),
            docs: Mutex::new(HashMap::new()),
            files: Mutex::new(HashMap::new()),
            written: Box::new(|_| { }),
        };
        {
            let mut db = history.db.lock().unwrap();
            let mut files = history.files.lock().unwrap();
            let state = history.history_state(&mut db, &mut files, &path, || Ok(SpecCompression::None)).unwrap();
            state.value = serde_json::json!([1]);
            state.dirty = true;
        }
        std::fs::create_dir_all(dir.join("taken")).unwrap();
        assert!(history.history_rename(&dir.join("sub"), &dir.join("taken")).is_err());
        assert!(path.exists());
        let moved = dir.join("moved");
        history.history_rename(&dir.join("sub"), &moved).unwrap();
        let moved_path = moved.join("a.json");
        assert!(!path.exists());
        assert_eq!(source_parse(&std::fs::read_to_string(&moved_path).unwrap()).unwrap(), serde_json::json!([1]));
        assert!(history.files.lock().unwrap().is_empty());
        {
            let mut db = history.db.lock().unwrap();
            let paths = good_query_many!(
                dbm,
                "select path from file";
                &mut *db
            ).unwrap();
            assert_eq!(paths, vec![moved_path.to_string_lossy().into_owned()]);
            let mut files = history.files.lock().unwrap();
            let state =
                history.history_state(&mut db, &mut files, &moved_path, || Ok(SpecCompression::None)).unwrap();
            assert_eq!(state.value, serde_json::json!([1]));
        }
        history.history_delete(&moved).unwrap();
        assert!(!moved.exists());
        assert!(history.files.lock().unwrap().is_empty());
        {
            let mut db = history.db.lock().unwrap();
            assert!(good_query_many!(
                dbm,
                "select path from file";
                &mut *db
            ).unwrap().is_empty());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

use {
    good_ormning::sqlite::{
        good_query,
        good_query_many,
        good_query_one,
        good_query_opt,
    },
    loga::{
        ResultContext,
        ea,
    },
    merman_core::{
        matcher::source_parse,
        patch::{
            Patch,
            PatchSet,
            SetTarget,
            patch_apply_json,
        },
        spec::SpecCompression,
    },
    merman_files::compress::{
        encode_document,
        format_document,
        read_document,
    },
    serde_json::Value,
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
        time::Duration,
    },
    tokio::task::JoinHandle,
};

good_ormning::good_module!(pub dbm);

pub fn apply_all(value: &mut Value, patches: &[Patch]) -> Result<Vec<(Patch, Patch)>, String> {
    let mut steps = vec![];
    for patch in patches {
        match patch_apply_json(value, patch) {
            Ok(reverse) => steps.push((patch.clone(), reverse)),
            Err(e) => {
                for (_, reverse) in steps.iter().rev() {
                    patch_apply_json(value, reverse).expect("undoing a patch just applied failed");
                }
                return Err(e);
            },
        }
    }
    return Ok(steps);
}

pub struct DocState {
    pub contents: Vec<u8>,
    pub dirty: bool,
    pub id: i64,
    pub position: i64,
    pub revision: u64,
    pub write: Option<JoinHandle<()>>,
}

pub struct FileState {
    pub compression: SpecCompression,
    pub dirty: bool,
    pub disk: String,
    pub id: i64,
    pub mergeable: bool,
    pub position: i64,
    pub revision: u64,
    pub unwritten_revision: u64,
    pub value: Value,
    pub write: Option<JoinHandle<()>>,
}

pub struct History {
    pub db: Mutex<dbm::Db<rusqlite::Connection>>,
    pub docs: Mutex<HashMap<PathBuf, DocState>>,
    pub files: Mutex<HashMap<PathBuf, FileState>>,
    pub written: Box<dyn Fn(&Path) + Send + Sync>,
}

impl History {
    pub fn history_delete(&self, path: &Path) -> Result<(), loga::Error> {
        let mut db = self.db.lock().unwrap();
        let mut files = self.files.lock().unwrap();
        let mut docs = self.docs.lock().unwrap();
        let meta =
            std::fs::symlink_metadata(
                path,
            ).context_with("Error reading what to delete", ea!(path = path.display()))?;
        if meta.is_dir() {
            std::fs::remove_dir_all(path).context_with("Error deleting the folder", ea!(path = path.display()))?;
        } else {
            std::fs::remove_file(path).context_with("Error deleting the file", ea!(path = path.display()))?;
        }
        files.retain(|p, state| {
            if !p.starts_with(path) {
                return true;
            }
            if let Some(write) = state.write.take() {
                write.abort();
            }
            return false;
        });
        docs.retain(|p, state| {
            if !p.starts_with(path) {
                return true;
            }
            if let Some(write) = state.write.take() {
                write.abort();
            }
            return false;
        });
        history_rows_delete(&mut db, path)?;
        return Ok(());
    }

    pub fn history_doc_schedule_write(self: &Arc<Self>, path: &Path) {
        let task = tokio::spawn({
            let history = self.clone();
            let path = path.to_path_buf();
            async move {
                tokio::time::sleep(Duration::from_millis(500)).await;
                if let Err(e) = history.history_doc_write(&path) {
                    eprintln!("Error writing {}: {}", path.display(), e);
                }
            }
        });
        let mut docs = self.docs.lock().unwrap();
        let Some(state) = docs.get_mut(path) else {
            return;
        };
        if let Some(old) = state.write.replace(task) {
            old.abort();
        }
    }

    pub fn history_doc_state<
        'a,
    >(
        &self,
        db: &mut dbm::Db<rusqlite::Connection>,
        docs: &'a mut HashMap<PathBuf, DocState>,
        path: &Path,
    ) -> Result<&'a mut DocState, loga::Error> {
        if !docs.contains_key(path) {
            let path_text = path.to_string_lossy().into_owned();
            let disk = match std::fs::read(path) {
                Ok(bytes) => bytes,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
                Err(e) => return Err(
                    loga::err_with("Error reading the document", ea!(path = path.display(), err = e)),
                ),
            };
            let row = good_query_opt!(
                dbm,
                "select rowid, position, contents from doc where path = ${string = &path_text}";
                &mut *db
            ).map_err(|e| loga::err(e.to_string()))?;
            let (id, position) = match row {
                Some(r) if r.contents == disk => (r.rowid, r.position),
                Some(r) => {
                    eprintln!("Starting the undo history of {} over: the file changed outside", path.display());
                    good_query!(
                        dbm,
                        "delete from doc_level where doc = ${i64 = r.rowid}";
                        &mut *db
                    ).map_err(|e| loga::err(e.to_string()))?;
                    good_query!(
                        dbm,
                        "update doc set position = 0, contents = ${bytes = &disk} where rowid = ${i64 = r.rowid}";
                        &mut *db
                    ).map_err(|e| loga::err(e.to_string()))?;
                    (r.rowid, 0)
                },
                None => {
                    let id = good_query_one!(
                        dbm,
                        "insert into doc (path, position, contents) values (${string = &path_text}, 0, ${bytes = &disk}) returning rowid";
                        &mut *db
                    ).map_err(|e| loga::err(e.to_string()))?;
                    (id, 0)
                },
            };
            docs.insert(path.to_path_buf(), DocState {
                contents: disk,
                dirty: false,
                id: id,
                position: position,
                revision: 0,
                write: None,
            });
        }
        return Ok(docs.get_mut(path).unwrap());
    }

    pub fn history_doc_write(&self, path: &Path) -> Result<(), loga::Error> {
        let mut db = self.db.lock().unwrap();
        let mut docs = self.docs.lock().unwrap();
        let Some(state) = docs.get_mut(path) else {
            return Ok(());
        };
        return self.history_doc_write_state(&mut db, state, path);
    }

    fn history_doc_write_state(
        &self,
        db: &mut dbm::Db<rusqlite::Connection>,
        state: &mut DocState,
        path: &Path,
    ) -> Result<(), loga::Error> {
        if !state.dirty {
            return Ok(());
        }
        let temp =
            path.with_file_name(
                format!(
                    ".{}.merman_write",
                    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                ),
            );
        std::fs::write(&temp, &state.contents).context_with("Error writing file", ea!(path = temp.display()))?;
        std::fs::rename(&temp, path).context_with("Error replacing file", ea!(path = path.display()))?;
        (self.written)(path);
        state.dirty = false;
        good_query!(
            dbm,
            "update doc set contents = ${bytes = &state.contents} where rowid = ${i64 = state.id}";
            &mut *db
        ).map_err(|e| loga::err(e.to_string()))?;
        return Ok(());
    }

    pub fn history_rename(&self, from: &Path, to: &Path) -> Result<(), loga::Error> {
        let mut db = self.db.lock().unwrap();
        let mut files = self.files.lock().unwrap();
        let mut docs = self.docs.lock().unwrap();
        if std::fs::symlink_metadata(to).is_ok() {
            return Err(loga::err_with("Something with this name already exists", ea!(path = to.display())));
        }
        for (path, state) in files.iter_mut().filter(|(p, _)| p.starts_with(from)) {
            self.history_write_state(&mut db, state, path)?;
        }
        for (path, state) in docs.iter_mut().filter(|(p, _)| p.starts_with(from)) {
            self.history_doc_write_state(&mut db, state, path)?;
        }
        std::fs::rename(from, to).context_with("Error renaming", ea!(from = from.display(), to = to.display()))?;
        files.retain(|p, state| {
            if !p.starts_with(from) {
                return true;
            }
            if let Some(write) = state.write.take() {
                write.abort();
            }
            return false;
        });
        docs.retain(|p, state| {
            if !p.starts_with(from) {
                return true;
            }
            if let Some(write) = state.write.take() {
                write.abort();
            }
            return false;
        });
        history_rows_delete(&mut db, to)?;
        let moved = |path: &str| -> Option<String> {
            let rest = Path::new(path).strip_prefix(from).ok()?;
            if rest.as_os_str().is_empty() {
                return Some(to.to_string_lossy().into_owned());
            }
            return Some(to.join(rest).to_string_lossy().into_owned());
        };
        let rows = good_query_many!(
            dbm,
            "select rowid, path from file";
            &mut *db
        ).map_err(|e| loga::err(e.to_string()))?;
        for row in rows {
            let Some(path) = moved(&row.path) else {
                continue;
            };
            good_query!(
                dbm,
                "update file set path = ${string = &path} where rowid = ${i64 = row.rowid}";
                &mut *db
            ).map_err(|e| loga::err(e.to_string()))?;
        }
        let rows = good_query_many!(
            dbm,
            "select rowid, path from doc";
            &mut *db
        ).map_err(|e| loga::err(e.to_string()))?;
        for row in rows {
            let Some(path) = moved(&row.path) else {
                continue;
            };
            good_query!(
                dbm,
                "update doc set path = ${string = &path} where rowid = ${i64 = row.rowid}";
                &mut *db
            ).map_err(|e| loga::err(e.to_string()))?;
        }
        return Ok(());
    }

    pub fn history_schedule_write(self: &Arc<Self>, path: &Path) {
        let task = tokio::spawn({
            let history = self.clone();
            let path = path.to_path_buf();
            async move {
                tokio::time::sleep(Duration::from_millis(500)).await;
                if let Err(e) = history.history_write(&path) {
                    eprintln!("Error writing {}: {}", path.display(), e);
                }
            }
        });
        let mut files = self.files.lock().unwrap();
        let Some(state) = files.get_mut(path) else {
            return;
        };
        if let Some(old) = state.write.replace(task) {
            old.abort();
        }
    }

    pub fn history_session_delete(&self, id: &str) -> Result<(), loga::Error> {
        good_query!(
            dbm,
            "delete from session where id = ${string = id}";
            &mut *self.db.lock().unwrap()
        ).map_err(|e| loga::err(e.to_string()))?;
        return Ok(());
    }

    pub fn history_session_insert(
        &self,
        id: &str,
        subject: &str,
        email: &str,
        created_ms: i64,
        expires_ms: i64,
    ) -> Result<(), loga::Error> {
        good_query!(
            dbm,
            "insert into session (id, subject, email, created_ms, expires_ms) values (${string = id}, ${string = subject}, ${string = email}, ${i64 = created_ms}, ${i64 = expires_ms})";
            &mut *self.db.lock().unwrap()
        ).map_err(|e| loga::err(e.to_string()))?;
        return Ok(());
    }

    pub fn history_session_live(&self, id: &str, now_ms: i64) -> Result<bool, loga::Error> {
        return Ok(good_query_opt!(
            dbm,
            "select rowid from session where id = ${string = id} and expires_ms > ${i64 = now_ms}";
            &mut *self.db.lock().unwrap()
        ).map_err(|e| loga::err(e.to_string()))?.is_some());
    }

    pub fn history_state<
        'a,
    >(
        &self,
        db: &mut dbm::Db<rusqlite::Connection>,
        files: &'a mut HashMap<PathBuf, FileState>,
        path: &Path,
        compression: impl FnOnce() -> Result<SpecCompression, loga::Error>,
    ) -> Result<&'a mut FileState, loga::Error> {
        if !files.contains_key(path) {
            let path_text = path.to_string_lossy().into_owned();
            let compression = compression()?;
            let text = read_document(path, compression)?;
            let row = good_query_opt!(
                dbm,
                "select rowid, position, disk, disk_position from file where path = ${string = &path_text}";
                &mut *db
            ).map_err(|e| loga::err(e.to_string()))?;
            let (id, position, disk, disk_position) = match row {
                Some(r) => (r.rowid, r.position, r.disk, r.disk_position),
                None => {
                    let id = good_query_one!(
                        dbm,
                        "insert into file (path, position, disk, disk_position) values (${string = &path_text}, 0, ${string = &text}, 0) returning rowid";
                        &mut *db
                    ).map_err(|e| loga::err(e.to_string()))?;
                    (id, 0, text.clone(), Some(0))
                },
            };
            let mut state = FileState {
                compression: compression,
                disk: disk.clone(),
                dirty: false,
                id: id,
                mergeable: false,
                position: position,
                revision: 0,
                unwritten_revision: 0,
                value: Value::Null,
                write: None,
            };
            let recovered = (|| -> Result<Value, String> {
                let mut value = source_parse(&disk).map_err(|e| e.to_string())?;
                let Some(disk_position) = disk_position else {
                    return Err("the written file isn't in the history".to_string());
                };
                let (from, to) = (disk_position.min(position), disk_position.max(position));
                let levels = good_query_many!(
                    dbm,
                    "select steps from level where file = ${i64 = id} and seq >= ${i64 = from} and seq < ${i64 = to} order by seq";
                    &mut *db
                ).map_err(|e| e.to_string())?;
                let mut levels: Vec<Vec<(Patch, Patch)>> =
                    levels
                        .into_iter()
                        .map(|l| serde_json::from_str(&l))
                        .collect::<Result<_, _>>()
                        .map_err(|e| e.to_string())?;
                if levels.len() as i64 != to - from {
                    return Err("levels are missing".to_string());
                }
                if disk_position > position {
                    levels.reverse();
                }
                for steps in levels {
                    let patches: Vec<Patch> = if disk_position < position {
                        steps.into_iter().map(|(forward, _)| forward).collect()
                    } else {
                        steps.into_iter().rev().map(|(_, reverse)| reverse).collect()
                    };
                    apply_all(&mut value, &patches)?;
                }
                return Ok(value);
            })();
            match recovered {
                Ok(value) => {
                    state.dirty = disk_position != Some(position);
                    state.value = value;
                },
                Err(e) => {
                    eprintln!("Starting the undo history of {} over: {}", path.display(), e);
                    good_query!(
                        dbm,
                        "delete from level where file = ${i64 = id}";
                        &mut *db
                    ).map_err(|e| loga::err(e.to_string()))?;
                    state.position = 0;
                    state.disk = text.clone();
                    state.value =
                        source_parse(&text).context_with("Error parsing source JSON", ea!(path = path.display()))?;
                    good_query!(
                        dbm,
                        "update file set position = 0, disk = ${string = &text}, disk_position = 0 where rowid = ${i64 = id}";
                        &mut *db
                    ).map_err(|e| loga::err(e.to_string()))?;
                },
            }
            history_take_disk(db, &mut state, path)?;
            files.insert(path.to_path_buf(), state);
        }
        return Ok(files.get_mut(path).unwrap());
    }

    pub fn history_token_delete(&self, token: &str) -> Result<(), loga::Error> {
        good_query!(
            dbm,
            "delete from api_token where token = ${string = token}";
            &mut *self.db.lock().unwrap()
        ).map_err(|e| loga::err(e.to_string()))?;
        return Ok(());
    }

    pub fn history_token_insert(&self, token: &str, thread: &str, created_ms: i64) -> Result<(), loga::Error> {
        good_query!(
            dbm,
            "insert into api_token (token, thread, created_ms) values (${string = token}, ${string = thread}, ${i64 = created_ms})";
            &mut *self.db.lock().unwrap()
        ).map_err(|e| loga::err(e.to_string()))?;
        return Ok(());
    }

    pub fn history_token_thread(&self, token: &str) -> Result<Option<String>, loga::Error> {
        return good_query_opt!(
            dbm,
            "select thread from api_token where token = ${string = token}";
            &mut *self.db.lock().unwrap()
        ).map_err(|e| loga::err(e.to_string()));
    }

    pub fn history_write(&self, path: &Path) -> Result<(), loga::Error> {
        let mut db = self.db.lock().unwrap();
        let mut files = self.files.lock().unwrap();
        let Some(state) = files.get_mut(path) else {
            return Ok(());
        };
        return self.history_write_state(&mut db, state, path);
    }

    fn history_write_state(
        &self,
        db: &mut dbm::Db<rusqlite::Connection>,
        state: &mut FileState,
        path: &Path,
    ) -> Result<(), loga::Error> {
        if !state.dirty {
            return Ok(());
        }
        if history_take_disk(db, state, path)? {
            return Ok(());
        }
        let text = format_document(&state.value);
        let temp =
            path.with_file_name(
                format!(
                    ".{}.merman_write",
                    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                ),
            );
        let bytes = encode_document(&text, state.compression)?;
        std::fs::write(&temp, &bytes).context_with("Error writing file", ea!(path = temp.display()))?;
        std::fs::rename(&temp, path).context_with("Error replacing file", ea!(path = path.display()))?;
        (self.written)(path);
        state.disk = text;
        state.dirty = false;
        good_query!(
            dbm,
            "update file set disk = ${string = &state.disk}, disk_position = ${opt i64 = Some(state.position)} where rowid = ${i64 = state.id}";
            &mut *db
        ).map_err(|e| loga::err(e.to_string()))?;
        return Ok(());
    }
}

pub fn history_doc_level_push(
    db: &mut dbm::Db<rusqlite::Connection>,
    state: &mut DocState,
    editor: &str,
    level: &[u8],
    contents: Vec<u8>,
) -> Result<(), loga::Error> {
    good_query!(
        dbm,
        "delete from doc_level where doc = ${i64 = state.id} and seq >= ${i64 = state.position}";
        &mut *db
    ).map_err(|e| loga::err(e.to_string()))?;
    good_query!(
        dbm,
        "insert into doc_level (doc, seq, editor, data) values (${i64 = state.id}, ${i64 = state.position}, ${string = editor}, ${bytes = level})";
        &mut *db
    ).map_err(|e| loga::err(e.to_string()))?;
    state.position += 1;
    good_query!(
        dbm,
        "update doc set position = ${i64 = state.position} where rowid = ${i64 = state.id}";
        &mut *db
    ).map_err(|e| loga::err(e.to_string()))?;
    state.contents = contents;
    state.revision += 1;
    state.dirty = true;
    return Ok(());
}

pub fn history_doc_take_disk(
    db: &mut dbm::Db<rusqlite::Connection>,
    state: &mut DocState,
    path: &Path,
) -> Result<bool, loga::Error> {
    let disk = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(loga::err_with("Error reading the document", ea!(path = path.display(), err = e))),
    };
    if disk == state.contents {
        return Ok(false);
    }
    if let Some(write) = state.write.take() {
        write.abort();
    }
    history_doc_level_push(db, state, "", &[], disk)?;
    state.dirty = false;
    good_query!(
        dbm,
        "update doc set contents = ${bytes = &state.contents} where rowid = ${i64 = state.id}";
        &mut *db
    ).map_err(|e| loga::err(e.to_string()))?;
    return Ok(true);
}

pub fn history_level_push(
    db: &mut dbm::Db<rusqlite::Connection>,
    state: &mut FileState,
    steps: &[(Patch, Patch)],
    select_before: Option<String>,
    select_after: Option<String>,
) -> Result<(), loga::Error> {
    good_query!(
        dbm,
        "delete from level where file = ${i64 = state.id} and seq >= ${i64 = state.position}";
        &mut *db
    ).map_err(|e| loga::err(e.to_string()))?;
    good_query!(
        dbm,
        "insert into level (file, seq, steps, select_before, select_after) values (${i64 = state.id}, ${i64 = state.position}, ${string = &serde_json::to_string(steps).unwrap()}, ${opt string = select_before.as_deref()}, ${opt string = select_after.as_deref()})";
        &mut *db
    ).map_err(|e| loga::err(e.to_string()))?;
    state.position += 1;
    good_query!(
        dbm,
        "update file set position = ${i64 = state.position}, disk_position = case when disk_position >= ${i64 = state.position} then null else disk_position end where rowid = ${i64 = state.id}";
        &mut *db
    ).map_err(|e| loga::err(e.to_string()))?;
    return Ok(());
}

pub fn history_open(path: &Path, written: Box<dyn Fn(&Path) + Send + Sync>) -> Result<Arc<History>, loga::Error> {
    std::fs::create_dir_all(
        path.parent().unwrap(),
    ).context_with("Error creating the undo history directory", ea!(path = path.display()))?;
    let db =
        rusqlite::Connection::open(
            path,
        ).context_with("Error opening the undo history database", ea!(path = path.display()))?;
    let db = dbm::migrate(db, None).map_err(|e| loga::err_with(e.to_string(), ea!(path = path.display())))?;
    return Ok(Arc::new(History {
        db: Mutex::new(db),
        docs: Mutex::new(HashMap::new()),
        files: Mutex::new(HashMap::new()),
        written: written,
    }));
}

fn history_rows_delete(db: &mut dbm::Db<rusqlite::Connection>, path: &Path) -> Result<(), loga::Error> {
    let rows = good_query_many!(
        dbm,
        "select rowid, path from file";
        &mut *db
    ).map_err(|e| loga::err(e.to_string()))?;
    for row in rows.into_iter().filter(|r| Path::new(&r.path).starts_with(path)) {
        good_query!(
            dbm,
            "delete from level where file = ${i64 = row.rowid}";
            &mut *db
        ).map_err(|e| loga::err(e.to_string()))?;
        good_query!(
            dbm,
            "delete from file where rowid = ${i64 = row.rowid}";
            &mut *db
        ).map_err(|e| loga::err(e.to_string()))?;
    }
    let rows = good_query_many!(
        dbm,
        "select rowid, path from doc";
        &mut *db
    ).map_err(|e| loga::err(e.to_string()))?;
    for row in rows.into_iter().filter(|r| Path::new(&r.path).starts_with(path)) {
        good_query!(
            dbm,
            "delete from doc_level where doc = ${i64 = row.rowid}";
            &mut *db
        ).map_err(|e| loga::err(e.to_string()))?;
        good_query!(
            dbm,
            "delete from doc where rowid = ${i64 = row.rowid}";
            &mut *db
        ).map_err(|e| loga::err(e.to_string()))?;
    }
    return Ok(());
}

pub fn history_take_disk(
    db: &mut dbm::Db<rusqlite::Connection>,
    state: &mut FileState,
    path: &Path,
) -> Result<bool, loga::Error> {
    let text = read_document(path, state.compression)?;
    if text == state.disk {
        return Ok(false);
    }
    let Ok(value) = source_parse(&text) else {
        return Ok(false);
    };
    let unwritten = state.dirty;
    if let Some(write) = state.write.take() {
        write.abort();
    }
    if value != state.value {
        let old = std::mem::replace(&mut state.value, value.clone());
        history_level_push(db, state, &[(Patch::Set(PatchSet {
            path: vec![],
            target: SetTarget::Document,
            value: value,
        }), Patch::Set(PatchSet {
            path: vec![],
            target: SetTarget::Document,
            value: old,
        }))], None, None)?;
        state.revision += 1;
        if unwritten {
            state.unwritten_revision = state.revision;
        }
    }
    state.disk = text;
    state.dirty = false;
    state.mergeable = false;
    good_query!(
        dbm,
        "update file set disk = ${string = &state.disk}, disk_position = ${opt i64 = Some(state.position)} where rowid = ${i64 = state.id}";
        &mut *db
    ).map_err(|e| loga::err(e.to_string()))?;
    return Ok(true);
}
