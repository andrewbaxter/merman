use std::{
    path::PathBuf,
    time::{
        SystemTime,
        UNIX_EPOCH,
    },
};

pub fn now_ms() -> i64 {
    return SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
}

pub struct Store {
    pub dir: PathBuf,
}

impl Store {
    pub fn store_history(&self) -> PathBuf {
        return self.dir.join("history.sqlite");
    }

    pub fn store_registry(&self) -> PathBuf {
        return self.dir.join("registry");
    }

    pub fn store_repo(&self, project: &str) -> PathBuf {
        return self.dir.join("repos").join(format!("{}.git", project));
    }

    pub fn store_settings(&self) -> PathBuf {
        return self.dir.join("settings.json");
    }

    pub fn store_thread(&self, thread: &str) -> PathBuf {
        return self.dir.join("threads").join(thread);
    }
}

pub fn store_name_valid(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    return name.len() <= 100 && first.is_ascii_alphanumeric() && !name.contains("..") && !name.ends_with(".git") &&
        chars.all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
}
