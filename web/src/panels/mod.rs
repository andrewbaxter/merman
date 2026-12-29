pub mod choices;
pub mod code;
pub mod conflict;
pub mod editor;
pub mod error;
pub mod filesystem;
pub mod lang;
pub mod list;
pub mod menu;
pub mod pick;
pub mod prompt;

#[cfg(test)]
mod tests {
    use super::panel_path_relative;

    #[test]
    fn link_modules_resolve_against_the_linking_file() {
        assert_eq!(panel_path_relative("/p/src/a.atz", "b.atz"), "/p/src/b.atz");
        assert_eq!(panel_path_relative("/p/src/a.atz", "lib/other.atz"), "/p/src/lib/other.atz");
        assert_eq!(panel_path_relative("/p/src/a.atz", "./lib/../c.atz"), "/p/src/c.atz");
        assert_eq!(panel_path_relative("/p/src/a.atz", "../../top.atz"), "/top.atz");
        assert_eq!(panel_path_relative("/p/src/a.atz", "/abs/x.atz"), "/abs/x.atz");
    }
}
pub mod toolbar;
pub mod webpage;

use {
    crate::presentation::{
        PresentationThemeRoot,
        presentation_theme_root,
    },
    merman_core::{
        direction::DirectionConvert,
        keys::{
            Action,
            KeyName,
            KeyStroke,
        },
        spec::{
            SpecDirection,
            SpecTheme,
            default_invalid_style,
        },
    },
    merman_langserver::{
        CompileError,
        Source,
    },
    rooting::{
        El,
        el_from_raw,
    },
    std::rc::Rc,
    web_sys::{
        HtmlElement,
        KeyboardEvent,
        MouseEvent,
    },
};

pub trait Panel {
    fn panel_attach(&self) -> El;
    fn panel_changed(&self, path: &str) -> Option<PanelChange>;
    fn panel_cursor_reference(&self) -> Option<String>;
    fn panel_detach(&self);
    fn panel_editable(&self, editable: bool);
    fn panel_focusable(&self) -> bool;
    fn panel_focused(&self, focused: bool);
    fn panel_key(&self, e: &KeyboardEvent) -> PanelResult;
    fn panel_lang_errors(&self, path: &str, errors: &[CompileError]);
    fn panel_lang_nodes(&self, path: &str, nodes: &[crate::lang::LangNode], lang: &std::rc::Rc<crate::lang::Lang>);
    fn panel_mouse(&self, e: &MouseEvent) -> PanelResult;
    fn panel_parent(&self) -> Option<String>;
    fn panel_path(&self) -> String;
    fn panel_reference(&self) -> Option<PanelReference>;
    fn panel_select(&self, location: &str);
    fn panel_selection(&self) -> Option<(bool, String)>;
    fn panel_size(&self) -> f64;
}

pub fn panel_key_stroke(e: &KeyboardEvent, convert: DirectionConvert) -> Option<KeyStroke> {
    let key = e.key();
    let stroke = |name: KeyName| -> Option<KeyStroke> {
        return Some(KeyStroke {
            ctrl: e.ctrl_key(),
            alt: e.alt_key(),
            shift: e.shift_key(),
            meta: e.meta_key(),
            key: name,
        });
    };
    let name = match key.as_str() {
        "ArrowUp" => convert.direction_convert_cardinal(SpecDirection::Up).into(),
        "ArrowDown" => convert.direction_convert_cardinal(SpecDirection::Down).into(),
        "ArrowLeft" => convert.direction_convert_cardinal(SpecDirection::Left).into(),
        "ArrowRight" => convert.direction_convert_cardinal(SpecDirection::Right).into(),
        other => {
            let named: [(&str, KeyName); 74] =
                [
                    ("Enter", KeyName::Enter),
                    ("Escape", KeyName::Escape),
                    (" ", KeyName::Space),
                    ("Tab", KeyName::Tab),
                    ("Backspace", KeyName::Backspace),
                    ("Delete", KeyName::Delete),
                    ("Home", KeyName::Home),
                    ("End", KeyName::End),
                    ("PageUp", KeyName::PageUp),
                    ("PageDown", KeyName::PageDown),
                    ("Insert", KeyName::Insert),
                    ("Clear", KeyName::Clear),
                    ("Cancel", KeyName::Cancel),
                    ("Pause", KeyName::Pause),
                    ("CapsLock", KeyName::Caps),
                    ("NumLock", KeyName::NumLock),
                    ("ScrollLock", KeyName::ScrollLock),
                    ("PrintScreen", KeyName::Printscreen),
                    ("Help", KeyName::Help),
                    ("ContextMenu", KeyName::ContextMenu),
                    ("AltGraph", KeyName::AltGraph),
                    ("Meta", KeyName::Meta),
                    ("Select", KeyName::Select),
                    ("Open", KeyName::Open),
                    ("Cut", KeyName::Cut),
                    ("Copy", KeyName::Copy),
                    ("Paste", KeyName::Paste),
                    ("Undo", KeyName::Undo),
                    ("Again", KeyName::Again),
                    ("Find", KeyName::Find),
                    ("Props", KeyName::Props),
                    ("Compose", KeyName::Compose),
                    ("MediaPlayPause", KeyName::MediaPlayPause),
                    ("MediaStop", KeyName::MediaStop),
                    ("MediaTrackNext", KeyName::MediaNext),
                    ("MediaTrackPrevious", KeyName::MediaPrevious),
                    ("MediaPlay", KeyName::Play),
                    ("MediaRecord", KeyName::Record),
                    ("MediaFastForward", KeyName::FastFwd),
                    ("MediaRewind", KeyName::Rewind),
                    ("AudioVolumeUp", KeyName::VolumeUp),
                    ("AudioVolumeDown", KeyName::VolumeDown),
                    ("AudioVolumeMute", KeyName::Mute),
                    ("ChannelUp", KeyName::ChannelUp),
                    ("ChannelDown", KeyName::ChannelDown),
                    ("Eject", KeyName::EjectToggle),
                    ("Power", KeyName::Power),
                    ("Info", KeyName::Info),
                    ("WakeUp", KeyName::Wake),
                    ("BrowserBack", KeyName::BrowserBack),
                    ("BrowserForward", KeyName::BrowserForward),
                    ("BrowserHome", KeyName::BrowserHome),
                    ("BrowserFavorites", KeyName::BrowserFavorites),
                    ("BrowserRefresh", KeyName::BrowserRefresh),
                    ("BrowserSearch", KeyName::BrowserSearch),
                    ("BrowserStop", KeyName::BrowserStop),
                    ("LaunchMediaPlayer", KeyName::LaunchMediaPlayer),
                    ("LaunchMail", KeyName::LaunchMail),
                    ("LaunchApplication1", KeyName::LaunchApp1),
                    ("LaunchApplication2", KeyName::LaunchApp2),
                    ("Convert", KeyName::Convert),
                    ("NonConvert", KeyName::Nonconvert),
                    ("Accept", KeyName::Accept),
                    ("ModeChange", KeyName::Modechange),
                    ("KanaMode", KeyName::Kana),
                    ("KanjiMode", KeyName::Kanji),
                    ("HangulMode", KeyName::IntlHangulMode),
                    ("HanjaMode", KeyName::IntlHanja),
                    ("Alphanumeric", KeyName::Alphanumeric),
                    ("Katakana", KeyName::Katakana),
                    ("Hiragana", KeyName::Hiragana),
                    ("ZenkakuHankaku", KeyName::FullWidth),
                    ("CodeInput", KeyName::CodeInput),
                    ("AllCandidates", KeyName::AllCandidates),
                ];
            if let Some((_, name)) = named.iter().find(|(browser, _)| *browser == other) {
                return stroke(*name);
            }
            if let Some(number) = other.strip_prefix('F') {
                if let Ok(n) = number.parse::<u8>() {
                    if n >= 1 && n <= 24 {
                        return stroke(KeyName::Function(n));
                    }
                }
            }
            if let Some(number) = e.code().strip_prefix("Numpad") {
                if let Ok(n) = number.parse::<u8>() {
                    if n <= 9 {
                        return stroke(KeyName::Numpad(n));
                    }
                }
            }
            let mut chars = other.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                return None;
            };
            KeyName::Char(c.to_lowercase().next().unwrap_or(c))
        },
    };
    return stroke(name);
}

pub fn panel_path_parent(path: &str) -> Option<&str> {
    let (parent, _) = path.rsplit_once('/')?;
    if parent.is_empty() {
        return Some("/");
    }
    return Some(parent);
}

pub fn panel_path_relative(file: &str, relative: &str) -> String {
    let mut segments: Vec<&str> = vec![];
    let base = if relative.starts_with('/') {
        ""
    } else {
        panel_path_parent(file).unwrap_or("")
    };
    for segment in base.split('/').chain(relative.split('/')) {
        match segment {
            "" | "." => { },
            ".." => {
                segments.pop();
            },
            segment => segments.push(segment),
        }
    }
    return format!("/{}", segments.join("/"));
}

pub fn panel_theme_apply(target: &HtmlElement, theme: &SpecTheme, embed: bool) {
    presentation_theme_root(PresentationThemeRoot {
        root: el_from_raw(target.clone().into()),
        embed: embed,
    });
    let style = target.style();
    for (
        name,
        value,
    ) in [
        ("--merman-background", theme.background.clone()),
        ("--merman-cursor-color", theme.cursor.line_color.clone()),
        ("--merman-details-background", theme.details_background.clone()),
        (
            "--merman-invalid-color",
            theme
                .text_styles
                .get("invalid")
                .map(|s| s.color.clone())
                .unwrap_or_else(|| default_invalid_style().color),
        ),
        ("--merman-font-family", theme.font_family.clone()),
        ("--merman-font-size", format!("{}mm", theme.font_size)),
        ("--merman-error-mark-color", theme.error_mark.color.clone()),
        ("--merman-hover-color", theme.hover.line_color.clone()),
        ("--merman-icon-color", theme.icon_color.clone()),
        ("--merman-text-color", theme.text_color.clone()),
    ] {
        style.set_property(name, &value).unwrap();
    }
    if let serde_json::Value::Object(spacing) = serde_json::to_value(&theme.spacing).unwrap() {
        for (name, value) in spacing {
            style.set_property(&format!("--merman-spacing-{}", name), &format!("{}mm", value)).unwrap();
        }
    }
    for (name, text_style) in &theme.text_styles {
        style.set_property(&format!("--merman-style-{}-color", name), &text_style.color).unwrap();
        if let Some(font) = &text_style.font_family {
            style.set_property(&format!("--merman-style-{}-font", name), font).unwrap();
        }
    }
    return;
}

pub enum PanelChange {
    Handled,
    Reload(bool),
}

#[derive(Clone)]
pub struct PanelHost(pub Rc<dyn Fn(Rc<dyn Panel>, PanelResult)>);

#[derive(Clone)]
pub struct PanelReference {
    pub location: Option<String>,
    pub quote: Option<String>,
}

pub enum PanelResult {
    Detail(Rc<dyn Panel>),
    Ignored,
    Jump(PanelResultJump),
    JumpRemote(PanelResultJumpRemote),
    Open(Rc<dyn Panel>),
    Replace(Rc<dyn Panel>),
    Selected,
    Unused(Action),
    Used,
}

pub struct PanelResultJump {
    pub location: Option<String>,
    pub path: String,
}

pub struct PanelResultJumpRemote {
    pub location: Option<String>,
    pub server: String,
    pub source: Source,
}
