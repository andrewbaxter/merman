use {
    htwrap::htserve::responses::Body,
    http::{
        HeaderMap,
        Response,
        header::COOKIE,
    },
    loga::{
        ResultContext,
        ea,
    },
    openidconnect::{
        ClientId,
        ClientSecret,
        IssuerUrl,
        Nonce,
        PkceCodeVerifier,
        RedirectUrl,
        core::{
            CoreClient,
            CoreProviderMetadata,
        },
    },
    std::{
        collections::HashMap,
        time::Instant,
    },
};

pub const SESSION_COOKIE: &str = "forge_session";
pub const LOGIN_COOKIE: &str = "forge_login";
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

#[derive(PartialEq, Eq)]
pub enum Who {
    Anonymous,
    Operator,
    Token(String),
}

pub fn auth_cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    for header in headers.get_all(COOKIE) {
        let Ok(text) = header.to_str() else {
            continue;
        };
        for pair in text.split(';') {
            if let Some((key, value)) = pair.trim().split_once('=') {
                if key == name {
                    return Some(value);
                }
            }
        }
    }
    return None;
}

pub fn auth_cookie_set(auth: &Auth, name: &str, value: &str, max_age_s: i64) -> String {
    return format!("{}={}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{}", name, value, max_age_s, if auth.secure {
        "; Secure"
    } else {
        ""
    });
}

pub fn auth_random() -> String {
    return rand::random::<[u8; 32]>().iter().map(|b| format!("{:02x}", b)).collect();
}

pub async fn auth_client(
    auth: &Auth,
) -> Result<
    CoreClient<
        openidconnect::EndpointSet,
        openidconnect::EndpointNotSet,
        openidconnect::EndpointNotSet,
        openidconnect::EndpointNotSet,
        openidconnect::EndpointMaybeSet,
        openidconnect::EndpointMaybeSet,
    >,
    loga::Error,
> {
    let mut provider = auth.provider.lock().await;
    if provider.is_none() {
        let issuer = IssuerUrl::new(auth.issuer.clone()).context("The oidc issuer isn't a url")?;
        *provider =
            Some(
                CoreProviderMetadata::discover_async(issuer, &auth.http)
                    .await
                    .map_err(|e| loga::err_with("Error discovering the oidc provider", ea!(err = e)))?,
            );
    }
    return Ok(
        CoreClient::from_provider_metadata(
            provider.clone().unwrap(),
            ClientId::new(auth.client_id.clone()),
            Some(ClientSecret::new(auth.client_secret.clone())),
        ).set_redirect_uri(RedirectUrl::new(auth.redirect.clone()).context("The oidc redirect isn't a url")?),
    );
}

pub enum Callback {
    LoggedIn(Response<Body>),
    Refused,
}
