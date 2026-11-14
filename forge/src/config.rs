use {
    serde::Deserialize,
    std::{
        net::SocketAddr,
        path::PathBuf,
    },
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecForge {
    pub editor: PathBuf,
    pub git: SpecForgeGit,
    pub import: PathBuf,
    pub listen: SocketAddr,
    pub oidc: SpecForgeOidc,
    pub public_url: String,
    pub store: PathBuf,
}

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
