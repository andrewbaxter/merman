use {
    loga::{
        ResultContext,
        ea,
    },
    merman_core::spec::SpecCompression,
    std::path::Path,
};

pub fn format_document(value: &serde_json::Value) -> String {
    return serde_json::to_string(value).unwrap();
}

pub fn read_document(path: &Path, compression: SpecCompression) -> Result<String, loga::Error> {
    let bytes = std::fs::read(path).context_with("Error reading file", ea!(path = path.display()))?;
    return decode_document(bytes, compression).context_with("Error reading file", ea!(path = path.display()));
}

pub fn decode_document(bytes: Vec<u8>, compression: SpecCompression) -> Result<String, loga::Error> {
    let decoded = match compression {
        SpecCompression::None => bytes,
        SpecCompression::Zstd => zstd::decode_all(bytes.as_slice()).context("Error decompressing zstd")?,
    };
    return String::from_utf8(decoded).context("The document is not UTF-8");
}

pub fn encode_document(text: &str, compression: SpecCompression) -> Result<Vec<u8>, loga::Error> {
    match compression {
        SpecCompression::None => return Ok(text.as_bytes().to_vec()),
        SpecCompression::Zstd => {
            return zstd::encode_all(text.as_bytes(), 19).context("Error compressing document");
        },
    }
}
