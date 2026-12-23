use {
    serde::Deserialize,
    std::path::PathBuf,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecForgeGit {
    pub email: String,
    pub name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecForgeOidc {
    pub allowed_emails: Vec<String>,
    pub client_id: String,
    pub client_secret_file: PathBuf,
    pub issuer: String,
}
