use {
    openidconnect::{
        Nonce,
        PkceCodeVerifier,
        core::CoreProviderMetadata,
    },
    std::{
        collections::HashMap,
        time::Instant,
    },
};

pub const SESSION_MS: i64 = 30 * 24 * 60 * 60 * 1000;

pub struct Auth {
    pub allowed_emails: Vec<String>,
    pub client_id: String,
    pub client_secret: String,
    pub http: reqwest::Client,
    pub issuer: String,
    pub logins: std::sync::Mutex<HashMap<String, (PkceCodeVerifier, Nonce, Instant)>>,
    pub provider: tokio::sync::Mutex<Option<CoreProviderMetadata>>,
    pub redirect: String,
    pub secure: bool,
}

pub fn auth_random() -> String {
    return rand::random::<[u8; 32]>().iter().map(|b| format!("{:02x}", b)).collect();
}
