pub mod ai;
pub mod events;
pub mod history;
pub mod langserver;
pub mod locks;
pub mod plugins;
pub mod workspace;

use {
    http::{
        Response,
        header::CONTENT_TYPE,
    },
    htwrap::htserve::responses::{
        Body,
        body_full,
    },
    loga::{
        ResultContext,
        ea,
    },
    std::path::Path,
};

pub fn display(path: &Path) -> String {
    return path.to_string_lossy().into_owned();
}

pub async fn locations_open(dir: &Path) -> Result<foyer::HybridCache<String, String>, loga::Error> {
    std::fs::create_dir_all(
        dir,
    ).context_with("Error creating the location cache directory", ea!(path = dir.display()))?;
    let open = async {
        use foyer::DeviceBuilder;

        let device = foyer::FsDeviceBuilder::new(dir).with_capacity(64 << 20).build()?;
        return foyer::HybridCacheBuilder::new()
            .with_policy(foyer::HybridCachePolicy::WriteOnInsertion)
            .memory(4 << 20)
            .storage()
            .with_engine_config(foyer::BlockEngineConfig::new(device))
            .build()
            .await;
    };
    return open.await.context_with("Error opening the location cache", ea!(path = dir.display()));
}

pub fn static_response(subpath: &str) -> Option<Response<Body>> {
    let (data, content_type): (&'static [u8], &str) = match subpath {
        "/merman.css" => (include_bytes!("../../web/static/merman.css"), "text/css"),
        "/style.js" => (include_bytes!("../../web/static/style.js"), "text/javascript"),
        "/merman_web.js" => (include_bytes!("../static/merman_web.js"), "text/javascript"),
        "/merman_web_bg.wasm" => (include_bytes!("../static/merman_web_bg.wasm"), "application/wasm"),
        "/icon.svg" => (include_bytes!("../../web/static/icon.svg"), "image/svg+xml"),
        "/icontiny.svg" => (include_bytes!("../../web/static/icontiny.svg"), "image/svg+xml"),
        "/icon-180.png" => (include_bytes!("../static/icon-180.png"), "image/png"),
        "/icon-192.png" => (include_bytes!("../static/icon-192.png"), "image/png"),
        "/icon-512.png" => (include_bytes!("../static/icon-512.png"), "image/png"),
        "/icontiny-48.png" => (include_bytes!("../static/icontiny-48.png"), "image/png"),
        "/icontiny-96.png" => (include_bytes!("../static/icontiny-96.png"), "image/png"),
        "/manifest.webmanifest" => (
            include_bytes!("../../web/static/manifest.webmanifest"),
            "application/manifest+json",
        ),
        "/MaterialSymbolsOutlined-Light.woff2" => (
            include_bytes!("../../web/static/MaterialSymbolsOutlined-Light.woff2"),
            "font/woff2",
        ),
        _ => return None,
    };
    return Some(
        Response::builder().status(200).header(CONTENT_TYPE, content_type).body(body_full(data.to_vec())).unwrap(),
    );
}
