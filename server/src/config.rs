pub use merman_core::keys::SpecKeys;
use {
    merman_core::spec::{
        SpecMark,
        SpecObbox,
        SpecSpacing,
        SpecTextStyle,
        SpecTheme,
    },
    loga::{
        ResultContext,
        ea,
    },
    serde::Deserialize,
    std::{
        collections::{
            BTreeMap,
            HashMap,
        },
        path::{
            Path,
            PathBuf,
        },
    },
};

pub struct Config {
    pub editor_defaults: EditorDefaults,
    pub editors: Vec<Editor>,
    pub extensions: HashMap<String, Mapping>,
    pub keys: SpecKeys,
    pub language_servers: BTreeMap<String, LanguageServer>,
    pub sources: Vec<PathBuf>,
    pub theme: SpecTheme,
}

pub struct LanguageServer {
    pub command: Vec<String>,
    pub roots: Vec<PathBuf>,
}

pub struct Editor {
    pub input: Vec<String>,
    pub output: Vec<EditorOutput>,
    pub root: PathBuf,
    pub server: String,
}

pub struct EditorOutput {
    pub name: String,
    pub source: Option<PathBuf>,
}

#[derive(Default)]
pub struct EditorDefaults {
    pub input: BTreeMap<String, PathBuf>,
    pub output: BTreeMap<String, PathBuf>,
}

impl Config {
    pub fn config_files(&self) -> String {
        return self.sources.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ");
    }

    pub fn config_mapping(&self, path: &Path) -> Option<&Mapping> {
        let ext = path.extension()?.to_str()?;
        return self.extensions.get(&normalize_ext(ext));
    }
}

pub fn config_load(dir: &Path, cwd: &Path) -> Result<Config, loga::Error> {
    let dirs = {
        let mut out = vec![];
        let mut add = |dir: PathBuf| {
            if !out.contains(&dir) {
                out.push(dir);
            }
        };
        for ancestor in dir.ancestors() {
            add(ancestor.to_path_buf());
        }
        for ancestor in cwd.ancestors() {
            add(ancestor.to_path_buf());
        }
        if let Some(dirs) = directories::BaseDirs::new() {
            let config_dir = dirs.config_dir();
            add(config_dir.join("merman"));
            add(config_dir.to_path_buf());
        }
        out
    };
    let mut files = vec![];
    for dir in dirs {
        for name in ["merman.json", ".merman.json"] {
            let path = dir.join(name);
            if path.is_file() {
                files.push(path);
            }
        }
    }
    return config_load_files(files);
}

pub fn config_load_file(path: &Path) -> Result<Config, loga::Error> {
    let path =
        std::fs::canonicalize(path).context_with("Error resolving the config file", ea!(path = path.display()))?;
    return config_load_files(vec![path]);
}

fn config_load_files(files: Vec<PathBuf>) -> Result<Config, loga::Error> {
    let mut extensions = std::collections::HashMap::new();
    let mut keys = SpecKeys::default();
    let mut sources = vec![];
    let mut language_servers = BTreeMap::new();
    let mut editors = vec![];
    let mut editor_defaults = EditorDefaults::default();
    let mut background = None;
    let mut cursor = None;
    let mut error_mark = None;
    let mut font_family = None;
    let mut font_size = None;
    let mut hover = None;
    let mut icon_color = None;
    let mut details_background = None;
    let mut line_gap = None;
    let mut spacing = None;
    let mut text_color = None;
    let mut text_styles = BTreeMap::new();
    for path in files {
        let dir = path.parent().unwrap().to_path_buf();
        let spec = (|| -> Result<SpecConfig, loga::Error> {
            let text = std::fs::read_to_string(&path).context("Error reading config file")?;
            return Ok(serde_json::from_str(&text).context("Error parsing config file")?);
        })().context_with("Error loading config", ea!(path = path.display()))?;
        for (ext, syntax) in spec.extensions {
            extensions.entry(normalize_ext(&ext)).or_insert_with(|| Mapping {
                syntax: dir.join(syntax),
                config: path.clone(),
            });
        }
        for (
            into,
            from,
        ) in [
            (&mut keys.common, spec.keys.common),
            (&mut keys.atom, spec.keys.atom),
            (&mut keys.array, spec.keys.array),
            (&mut keys.primitive, spec.keys.primitive),
        ] {
            for (action, bindings) in from {
                into.entry(action).or_insert(bindings);
            }
        }
        for (name, server) in spec.language_servers {
            if language_servers.contains_key(&name) {
                continue;
            }
            let mut roots = vec![];
            for root in server.roots {
                if !root.input.is_empty() || !root.output.is_empty() {
                    editors.push(Editor {
                        input: root.input.iter().map(|ext| normalize_ext(ext)).collect(),
                        output: root.output.into_iter().map(|o| EditorOutput {
                            name: o.name,
                            source: o.source,
                        }).collect(),
                        root: root.path.clone(),
                        server: name.clone(),
                    });
                }
                roots.push(root.path);
            }
            language_servers.insert(name, LanguageServer {
                command: server.command,
                roots: roots,
            });
        }
        for (ext, root) in spec.editor_defaults.input {
            editor_defaults.input.entry(normalize_ext(&ext)).or_insert(root);
        }
        for (name, root) in spec.editor_defaults.output {
            editor_defaults.output.entry(name).or_insert(root);
        }
        background = background.or(spec.background);
        cursor = cursor.or(spec.cursor);
        error_mark = error_mark.or(spec.error_mark);
        font_family = font_family.or(spec.font_family);
        font_size = font_size.or(spec.font_size);
        hover = hover.or(spec.hover);
        icon_color = icon_color.or(spec.icon_color);
        details_background = details_background.or(spec.details_background);
        line_gap = line_gap.or(spec.line_gap);
        spacing = spacing.or(spec.spacing);
        text_color = text_color.or(spec.text_color);
        for (name, style) in spec.text_styles {
            text_styles.entry(name).or_insert(style);
        }
        sources.push(path);
    }
    for (ext, root) in &editor_defaults.input {
        if !editors.iter().any(|e| e.root == *root && e.input.contains(ext)) {
            return Err(
                loga::err_with(
                    "The default editor for an extension is not a registered input editor for it",
                    ea!(extension = ext, root = root.display()),
                ),
            );
        }
    }
    for (name, root) in &editor_defaults.output {
        if !editors.iter().any(|e| e.root == *root && e.output.iter().any(|o| o.name == *name)) {
            return Err(
                loga::err_with(
                    "The default editor for an export type is not a registered output editor for it",
                    ea!(type_name = name, root = root.display()),
                ),
            );
        }
    }
    return Ok(Config {
        editor_defaults: editor_defaults,
        editors: editors,
        extensions: extensions,
        keys: keys,
        language_servers: language_servers,
        sources: sources,
        theme: {
            let default = SpecTheme::default();
            SpecTheme {
                background: background.unwrap_or(default.background),
                cursor: cursor.unwrap_or(default.cursor),
                error_mark: error_mark.unwrap_or(default.error_mark),
                font_family: font_family.unwrap_or(default.font_family),
                font_size: font_size.unwrap_or(default.font_size),
                hover: hover.unwrap_or(default.hover),
                icon_color: icon_color.unwrap_or(default.icon_color),
                details_background: details_background.unwrap_or(default.details_background),
                line_gap: line_gap.unwrap_or(default.line_gap),
                spacing: spacing.unwrap_or(default.spacing),
                text_color: text_color.unwrap_or(default.text_color),
                text_styles: {
                    let mut text_styles = text_styles;
                    for (name, style) in default.text_styles {
                        text_styles.entry(name).or_insert(style);
                    }
                    text_styles
                },
            }
        },
    });
}

pub struct Mapping {
    pub config: PathBuf,
    pub syntax: PathBuf,
}

pub fn normalize_ext(ext: &str) -> String {
    return ext.trim_start_matches('.').to_lowercase();
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecConfig {
    pub background: Option<String>,
    pub cursor: Option<SpecObbox>,
    pub details_background: Option<String>,
    #[serde(default)]
    pub editor_defaults: SpecEditorDefaults,
    pub error_mark: Option<SpecMark>,
    #[serde(default)]
    pub extensions: HashMap<String, PathBuf>,
    pub font_family: Option<String>,
    pub font_size: Option<f64>,
    pub hover: Option<SpecObbox>,
    pub icon_color: Option<String>,
    #[serde(default)]
    pub keys: SpecKeys,
    #[serde(default)]
    pub language_servers: BTreeMap<String, SpecLanguageServer>,
    pub line_gap: Option<f64>,
    pub spacing: Option<SpecSpacing>,
    pub text_color: Option<String>,
    #[serde(default)]
    pub text_styles: BTreeMap<String, SpecTextStyle>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecLanguageServer {
    pub command: Vec<String>,
    #[serde(default)]
    pub roots: Vec<SpecRoot>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecRoot {
    #[serde(default)]
    pub input: Vec<String>,
    #[serde(default)]
    pub output: Vec<SpecEditorOutput>,
    pub path: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecEditorOutput {
    pub name: String,
    pub source: Option<PathBuf>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct SpecEditorDefaults {
    #[serde(default)]
    pub input: BTreeMap<String, PathBuf>,
    #[serde(default)]
    pub output: BTreeMap<String, PathBuf>,
}
