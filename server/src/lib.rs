pub mod ai;
pub mod compress;
pub mod config;
pub mod events;
pub mod history;
pub mod langserver;
pub mod locks;
pub mod workspace;

use {
    loga::{
        ResultContext,
        ea,
    },
    merman_core::{
        document::Document,
        matcher::{
            match_document,
            source_parse,
        },
        spec::{
            SpecCompression,
            SpecSyntax,
        },
        syntax::Syntax,
    },
    htwrap::htserve::responses::{
        Body,
        body_full,
    },
    http::{
        Response,
        header::CONTENT_TYPE,
    },
    std::path::Path,
};

pub fn display(path: &Path) -> String {
    return path.to_string_lossy().into_owned();
}

pub fn static_response(subpath: &str) -> Option<Response<Body>> {
    let (data, content_type): (&'static [u8], &str) = match subpath {
        "/merman.css" => (include_bytes!("../static/merman.css"), "text/css"),
        "/merman_web.js" => (include_bytes!("../static/merman_web.js"), "text/javascript"),
        "/merman_web_bg.wasm" => (include_bytes!("../static/merman_web_bg.wasm"), "application/wasm"),
        "/MaterialSymbolsOutlined-Light.woff2" => (
            include_bytes!("../static/MaterialSymbolsOutlined-Light.woff2"),
            "font/woff2",
        ),
        _ => return None,
    };
    return Some(
        Response::builder().status(200).header(CONTENT_TYPE, content_type).body(body_full(data.to_vec())).unwrap(),
    );
}

pub fn syntax_load(config: &config::Config, path: &Path) -> Result<(String, SpecCompression), loga::Error> {
    let Some(mapping) = config.config_mapping(path) else {
        let mut known = config.extensions.keys().cloned().collect::<Vec<_>>();
        known.sort();
        return Err(
            loga::err_with(
                "No syntax is configured for this file's extension",
                ea!(
                    source = path.display(),
                    configured_extensions = known.join(", "),
                    config_files = config.config_files()
                ),
            ),
        );
    };
    let syntax_text =
        std::fs::read_to_string(
            &mapping.syntax,
        ).context_with(
            "Error reading the syntax configured for this file",
            ea!(syntax = mapping.syntax.display(), config = mapping.config.display()),
        )?;
    let spec =
        serde_json::from_str::<SpecSyntax>(
            &syntax_text,
        ).context_with("Error parsing syntax", ea!(syntax = mapping.syntax.display()))?;
    return Ok((syntax_text, spec.compression));
}

pub struct LoadedDocument {
    pub syntax_text: String,
    pub syntax: Syntax,
    pub compression: SpecCompression,
    pub source_text: String,
    pub document: Document,
}

pub fn load_document(config: &config::Config, source: &Path) -> Result<LoadedDocument, loga::Error> {
    let (syntax_text, compression) = syntax_load(config, source)?;
    let spec = serde_json::from_str::<SpecSyntax>(&syntax_text).unwrap();
    let syntax = match Syntax::syntax_resolve(spec, &config.theme) {
        Ok(s) => s,
        Err(errors) => {
            return Err(
                loga::agg_err_with(
                    "Errors in syntax",
                    errors.0.into_iter().map(|e| loga::err(e.to_string())).collect(),
                    ea!(source = source.display()),
                ),
            );
        },
    };
    let source_text = compress::read_document(source, compression)?;
    let value = source_parse(&source_text).context_with("Error parsing source", ea!(source = source.display()))?;
    let document = match match_document(&syntax, &value) {
        Ok(d) => d,
        Err(e) => {
            return Err(
                loga::err_with(
                    format!("Source doesn't match syntax:\n{}", e.mismatch_format()),
                    ea!(source = source.display()),
                ),
            );
        },
    };
    return Ok(LoadedDocument {
        syntax_text: syntax_text,
        syntax: syntax,
        compression: compression,
        source_text: source_text,
        document: document,
    });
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
