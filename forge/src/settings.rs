use {
    loga::{
        ResultContext,
        ea,
    },
    serde::{
        Deserialize,
        Serialize,
    },
    std::{
        collections::{
            BTreeMap,
            BTreeSet,
        },
        path::PathBuf,
        sync::Mutex,
    },
};

pub struct Settings {
    pub path: PathBuf,
    pub value: Mutex<SpecSettings>,
}

impl Settings {
    pub fn settings_read<T>(&self, f: impl FnOnce(&SpecSettings) -> T) -> T {
        return f(&self.value.lock().unwrap());
    }

    pub fn settings_write<
        T,
    >(&self, f: impl FnOnce(&mut SpecSettings) -> Result<T, loga::Error>) -> Result<T, loga::Error> {
        let mut value = self.value.lock().unwrap();
        let mut next = value.clone();
        let out = f(&mut next)?;
        let temp = self.path.with_extension("json.tmp");
        std::fs::write(
            &temp,
            serde_json::to_vec_pretty(&next).unwrap(),
        ).context_with("Error writing the forge settings", ea!(path = temp.display()))?;
        std::fs::rename(
            &temp,
            &self.path,
        ).context_with("Error replacing the forge settings", ea!(path = self.path.display()))?;
        *value = next;
        return Ok(out);
    }
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
pub struct SpecSettings {
    #[serde(default)]
    pub github_token: Option<String>,
    #[serde(default)]
    pub plugins: BTreeSet<String>,
    #[serde(default)]
    pub projects: BTreeMap<String, SpecSettingsProject>,
}

impl SpecSettings {
    pub fn settings_project(&self, name: &str) -> Result<&SpecSettingsProject, loga::Error> {
        return self.projects.get(name).context_with("There's no such project", ea!(project = name));
    }

    pub fn settings_project_mut(&mut self, name: &str) -> Result<&mut SpecSettingsProject, loga::Error> {
        return self.projects.get_mut(name).context_with("There's no such project", ea!(project = name));
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct SpecSettingsProject {
    pub created_ms: i64,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub plugins: BTreeMap<String, bool>,
    #[serde(default)]
    pub public: bool,
    #[serde(default)]
    pub remote: Option<String>,
    #[serde(default)]
    pub tags: BTreeSet<String>,
}

impl SpecSettingsProject {
    pub fn settings_project_new(created_ms: i64, remote: Option<String>) -> SpecSettingsProject {
        return SpecSettingsProject {
            created_ms: created_ms,
            hidden: false,
            plugins: BTreeMap::new(),
            public: false,
            remote: remote,
            tags: BTreeSet::new(),
        };
    }
}
