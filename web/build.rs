use std::{
    env,
    fs,
    path::PathBuf,
};

fn main() {
    fn case_snake(camel: &str) -> String {
        let mut out = String::new();
        for c in camel.chars() {
            if c.is_ascii_uppercase() {
                out.push('_');
                out.push(c.to_ascii_lowercase());
            } else {
                out.push(c);
            }
        }
        return out;
    }

    fn case_upper_camel(name: &str) -> String {
        let mut out = String::new();
        let mut upper = true;
        for c in name.chars() {
            if c == '_' {
                upper = true;
                continue;
            }
            if upper {
                out.push(c.to_ascii_uppercase());
                upper = false;
            } else {
                out.push(c);
            }
        }
        return out;
    }

    fn fields_rust(fields: &[(&'static str, Ty)]) -> String {
        fn ty_rust(t: &Ty) -> String {
            match t {
                Ty::Bool => return "bool".to_string(),
                Ty::El => return "rooting::El".to_string(),
                Ty::Enum(name) | Ty::Record(name) => return name.to_string(),
                Ty::Opt(inner) => return format!("Option<{}>", ty_rust(inner)),
                Ty::String => return "String".to_string(),
                Ty::Vec(inner) => return format!("Vec<{}>", ty_rust(inner)),
            }
        }

        return fields
            .iter()
            .map(|(name, t)| format!("    pub {}: {},\n", case_snake(name), ty_rust(t)))
            .collect::<Vec<_>>()
            .join("");
    }

    fn fields_ts(fields: &[(&'static str, Ty)]) -> String {
        let mut out = vec![];
        for (name, t) in fields {
            fn ty_ts(t: &Ty) -> String {
                match t {
                    Ty::Bool => return "boolean".to_string(),
                    Ty::El => return "HTMLElement".to_string(),
                    Ty::Enum(name) | Ty::Record(name) => return name.to_string(),
                    Ty::Opt(inner) => return ty_ts(inner),
                    Ty::String => return "string".to_string(),
                    Ty::Vec(inner) => return format!("{}[]", ty_ts(inner)),
                }
            }

            if let Ty::Opt(_) = t {
                out.push(format!("{}?: {}", name, ty_ts(t)));
            } else {
                out.push(format!("{}: {}", name, ty_ts(t)));
            }
        }
        return out.join(", ");
    }

    struct Func {
        args: Vec<(&'static str, Ty)>,
        doc: &'static str,
        name: &'static str,
        returns: Vec<(&'static str, Ty)>,
    }

    #[derive(Clone)]
    enum Ty {
        Bool,
        El,
        Enum(&'static str),
        Opt(Box<Ty>),
        Record(&'static str),
        String,
        Vec(Box<Ty>),
    }

    println!("cargo:rerun-if-changed=build.rs");
    let el = || Ty::El;
    let string = || Ty::String;
    let opt = |t: Ty| Ty::Opt(Box::new(t));
    let vec = |t: Ty| Ty::Vec(Box::new(t));
    let icon = || Ty::Enum("Icon");
    let enums: Vec<(&str, &str, Vec<&str>)> =
        vec![
            (
                "Icon",
                "What an icon shows. `blank` is an empty icon box, so rows with and without icons line up.",
                vec![
                    "add",
                    "arrow_back",
                    "autorenew",
                    "blank",
                    "build",
                    "call_split",
                    "chat",
                    "chat_bubble",
                    "check_box",
                    "check_box_outline_blank",
                    "check_circle",
                    "cloud_download",
                    "cloud_upload",
                    "code",
                    "compress",
                    "create_new_folder",
                    "data_usage",
                    "delete",
                    "done",
                    "done_all",
                    "drive_file_rename_outline",
                    "edit",
                    "error",
                    "extension",
                    "folder",
                    "history",
                    "hourglass_empty",
                    "key",
                    "label",
                    "list_alt",
                    "lock",
                    "login",
                    "logout",
                    "new_label",
                    "note_add",
                    "pause",
                    "play_arrow",
                    "psychology",
                    "public",
                    "refresh",
                    "remove_done",
                    "save",
                    "settings",
                    "star",
                    "star_border",
                    "upload",
                    "visibility",
                    "visibility_off",
                ],
            ),
            (
                "AiMessageKind",
                "Who a message in the AI panel's log is from.",
                vec!["assistant", "system", "tool", "user"],
            ),
            (
                "MarkdownMark",
                "Markdown formatting over part of a message's text.",
                vec!["code", "emphasis", "heading", "link", "strong"],
            ),
        ];
    let records: Vec<(&str, &str, Vec<(&str, Ty)>)> =
        vec![
            (
                "ListSpan",
                "Text in a list row drawn in a syntax's style, before the row's own text.",
                vec![("text", string()), ("color", string()), ("font", string())],
            ),
            (
                "ListMark",
                "An icon after a list row's text, explained by its tooltip.",
                vec![("icon", icon()), ("title", string())],
            ),
            (
                "ToolbarButton",
                "An icon button; what it does is in its tooltip.",
                vec![("icon", icon()), ("title", string())],
            ),
            (
                "AiSegment",
                "A run of a message's text with the same markdown formatting.",
                vec![("text", string()), ("marks", vec(Ty::Enum("MarkdownMark")))],
            ),
        ];
    let funcs = vec![Func {
        name: "app",
        doc: "The whole page: the status column and the panels beside it.",
        args: vec![("status", el()), ("panels", el())],
        returns: vec![("root", el())],
    }, Func {
        name: "status",
        doc: "The status column. `ai` and `panel` are filled with status buttons by the caller.",
        args: vec![],
        returns: vec![("root", el()), ("back", el()), ("ai", el()), ("panel", el())],
    }, Func {
        name: "statusButton",
        doc: "An icon in the status column. A spinning one shows something is in progress, an off one that \
                    what it stands for isn't running.",
        args: vec![
            ("icon", icon()),
            ("title", string()),
            ("spin", Ty::Bool),
            ("off", Ty::Bool),
            ("badge", opt(string())),
        ],
        returns: vec![("root", el())],
    }, Func {
        name: "themeRoot",
        doc: "Marks the element the theme's variables were set on as where merman is shown: the page's root \
                    element, or the element an embedded code panel is put in.",
        args: vec![("root", el()), ("embed", Ty::Bool)],
        returns: vec![],
    }, Func {
        name: "panels",
        doc: "The row the panels are placed in. The caller places and sizes the panels in it.",
        args: vec![],
        returns: vec![("root", el())],
    }, Func {
        name: "panelFocusSet",
        doc: "Shows whether a panel's root is the one taking keys.",
        args: vec![("root", el()), ("focused", Ty::Bool)],
        returns: vec![],
    }, Func {
        name: "panelList",
        doc: "A panel holding a list of rows, with an optional toolbar, the question the rows answer when the panel is a dialog, and lines of explanation above it.",
        args: vec![("toolbar", opt(el())), ("question", opt(string())), ("details", vec(string()))],
        returns: vec![("root", el()), ("rows", el())],
    }, Func {
        name: "listRow",
        doc: "A row of a list, with the rows nested under it. A faded row is one that's there but not in \
                    effect, an error row is drawn in the error style. `line` is the row's own line, without the \
                    nested rows.",
        args: vec![
            ("icon", opt(icon())),
            ("spans", vec(Ty::Record("ListSpan"))),
            ("text", string()),
            ("marks", vec(Ty::Record("ListMark"))),
            ("faded", Ty::Bool),
            ("error", Ty::Bool),
            ("selected", Ty::Bool),
            ("children", vec(el())),
        ],
        returns: vec![("root", el()), ("line", el())],
    }, Func {
        name: "toolbar",
        doc: "A row of icon buttons, returned in the order given.",
        args: vec![("buttons", vec(Ty::Record("ToolbarButton")))],
        returns: vec![("root", el()), ("buttons", vec(el()))],
    }, Func {
        name: "panelPrompt",
        doc: "A panel asking for a line of text, with suggestions under the input to choose from. The title is the question, styled like a list panel's question.",
        args: vec![("title", string()), ("initial", string()), ("secret", Ty::Bool)],
        returns: vec![("root", el()), ("input", el()), ("suggestions", el())],
    }, Func {
        name: "panelError",
        doc: "A panel showing why something couldn't be shown.",
        args: vec![("text", string())],
        returns: vec![("root", el())],
    }, Func {
        name: "pageError",
        doc: "The whole page, when the editor couldn't start.",
        args: vec![("text", string())],
        returns: vec![("root", el())],
    }, Func {
        name: "panelAi",
        doc: "The AI panel: a toolbar, the log of messages and the input. `older` is filled by the caller \
                    with what toggles the older messages, `messages` with the messages.",
        args: vec![("toolbar", el())],
        returns: vec![("root", el()), ("log", el()), ("older", el()), ("messages", el()), ("input", el())],
    }, Func {
        name: "aiOlder",
        doc: "Toggles whether the AI panel shows older messages.",
        args: vec![("text", string())],
        returns: vec![("root", el())],
    }, Func {
        name: "aiMessage",
        doc: "A message in the AI panel's log, with a toolbar for acting on the message when it's from the user \
                    or claude.",
        args: vec![
            ("kind", Ty::Enum("AiMessageKind")),
            ("time", string()),
            ("toolbar", opt(el())),
            ("segments", vec(Ty::Record("AiSegment"))),
        ],
        returns: vec![("root", el())],
    }, Func {
        name: "aiTool",
        doc: "A tool call in the AI panel's log: one line until opened, then the whole input. The root is a \
                    `<details>`, whose `toggle` event the caller watches.",
        args: vec![
            ("time", string()),
            ("name", string()),
            ("gist", string()),
            ("body", string()),
            ("open", Ty::Bool),
        ],
        returns: vec![("root", el())],
    }, Func {
        name: "panelEditor",
        doc: "A panel for an editor plugin: `host` is where the editor builds its interface, `status` is a line \
                    of the panel's own status the caller sets the text of.",
        args: vec![],
        returns: vec![("root", el()), ("host", el()), ("status", el())],
    }, Func {
        name: "panelWebpage",
        doc: "A panel showing a web page an export builds: `frame` is an `<iframe>` the caller points at the \
                    page, `status` is a line of the panel's own status the caller sets the text of.",
        args: vec![],
        returns: vec![("root", el()), ("frame", el()), ("status", el())],
    }, Func {
        name: "codeDetails",
        doc: "The details area under the cursor's line in a code panel: a toolbar and the errors at the \
                    cursor.",
        args: vec![("toolbar", opt(el())), ("errors", vec(string()))],
        returns: vec![("root", el())],
    }];
    let page_funcs = vec![Func {
        name: "pageLoading",
        doc: "The whole page while the viewer downloads: the icon and a progress bar. The caller sets \
                    `progress`'s width to the percentage downloaded and `error`'s text if the download fails.",
        args: vec![],
        returns: vec![("root", el()), ("progress", el()), ("error", el())],
    }];
    let mut ts = vec!["// Generated by web/build.rs from the component list there. Don't edit.".to_string()];
    for (name, doc, variants) in &enums {
        ts.push(
            format!(
                "/** {} */\ndeclare type {} = {};",
                doc,
                name,
                variants.iter().map(|v| format!("\"{}\"", v)).collect::<Vec<_>>().join(" | ")
            ),
        );
    }
    for (name, doc, fields) in &records {
        ts.push(format!("/** {} */\ndeclare type {} = {{ {} }};", doc, name, fields_ts(fields)));
    }
    let mut members = vec![];
    for f in funcs.iter().chain(&page_funcs) {
        members.push(format!("  /** {} */\n  {}: ({}) => {};", f.doc, f.name, if f.args.is_empty() {
            String::new()
        } else {
            format!("args: {{ {} }}", fields_ts(&f.args))
        }, if f.returns.is_empty() {
            "void".to_string()
        } else {
            format!("{{ {} }}", fields_ts(&f.returns))
        }));
    }
    ts.push(format!("declare type Presentation = {{\n{}\n}};", members.join("\n")));
    ts.push("declare interface Window {\n  mermanPresentation: Presentation;\n}".to_string());
    let ts = format!("{}\n", ts.join("\n\n"));
    let mut rust = vec![];
    for (name, doc, variants) in &enums {
        rust.push(
            format!(
                "/// {}\n#[derive(Clone, Copy, PartialEq, Eq, Debug)]\npub enum {} {{\n{}}}\n\nimpl PresentationArg for {} {{\n    fn presentation_arg_js(&self) -> JsValue {{\n        return JsValue::from_str(match self {{\n{}        }});\n    }}\n}}\n",
                doc,
                name,
                variants.iter().map(|v| format!("    {},\n", case_upper_camel(v))).collect::<Vec<_>>().join(""),
                name,
                variants
                    .iter()
                    .map(|v| format!("            {}::{} => \"{}\",\n", name, case_upper_camel(v), v))
                    .collect::<Vec<_>>()
                    .join("")
            ),
        );
    }
    for (name, doc, fields) in &records {
        rust.push(
            format!(
                "/// {}\n#[derive(Clone, PartialEq, Debug)]\npub struct {} {{\n{}}}\n\nimpl PresentationArg for {} {{\n    fn presentation_arg_js(&self) -> JsValue {{\n        let o = js_sys::Object::new();\n{}        return o.into();\n    }}\n}}\n",
                doc,
                name,
                fields_rust(fields),
                name,
                fields
                    .iter()
                    .map(|(f, _)| format!("        presentation_set(&o, \"{}\", &self.{});\n", f, case_snake(f)))
                    .collect::<Vec<_>>()
                    .join("")
            ),
        );
    }
    for f in &funcs {
        let snake = case_snake(f.name);
        let camel = case_upper_camel(&snake);
        let args_struct = format!("Presentation{}", camel);
        let ret_struct = format!("Presentation{}Ret", camel);
        let mut out = String::new();
        if !f.args.is_empty() {
            out.push_str(&format!("/// {}\npub struct {} {{\n{}}}\n\n", f.doc, args_struct, fields_rust(&f.args)));
        }
        if !f.returns.is_empty() {
            out.push_str(&format!("pub struct {} {{\n{}}}\n\n", ret_struct, fields_rust(&f.returns)));
        }
        out.push_str(&format!("/// {}\npub fn presentation_{}(", f.doc, snake));
        if !f.args.is_empty() {
            out.push_str(&format!("args: {}", args_struct));
        }
        out.push_str(") -> ");
        if f.returns.is_empty() {
            out.push_str("() {\n");
        } else {
            out.push_str(&format!("{} {{\n", ret_struct));
        }
        out.push_str("    let o = js_sys::Object::new();\n");
        for (name, _) in &f.args {
            out.push_str(&format!("    presentation_set(&o, \"{}\", &args.{});\n", name, case_snake(name)));
        }
        if f.returns.is_empty() {
            out.push_str(&format!("    presentation_call(\"{}\", &o);\n    return;\n}}\n", f.name));
        } else {
            out.push_str(&format!("    let r = presentation_call(\"{}\", &o);\n", f.name));
            out.push_str(&format!("    let out = {} {{\n", ret_struct));
            for (name, _) in &f.returns {
                out.push_str(
                    &format!(
                        "        {}: PresentationRet::presentation_ret_js(presentation_get(&r, \"{}\")),\n",
                        case_snake(name),
                        name
                    ),
                );
            }
            out.push_str("    };\n");

            fn ty_has_el(t: &Ty) -> bool {
                match t {
                    Ty::El => return true,
                    Ty::Opt(inner) | Ty::Vec(inner) => return ty_has_el(inner),
                    _ => return false,
                }
            }

            let owned =
                f
                    .args
                    .iter()
                    .filter(|(_, t)| ty_has_el(t))
                    .map(|(name, _)| format!("args.{}", case_snake(name)))
                    .collect::<Vec<_>>();
            if !owned.is_empty() {
                out.push_str(&format!("    out.root.ref_own(|_| ({},));\n", owned.join(", ")));
            }
            out.push_str("    return out;\n}\n");
        }
        rust.push(out);
    }
    let rust = rust.join("\n");
    fs::write(PathBuf::from(env::var("OUT_DIR").unwrap()).join("presentation.rs"), rust).unwrap();
    let ts_path = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("static/presentation.d.ts");
    if fs::read_to_string(&ts_path).ok().as_deref() != Some(ts.as_str()) {
        fs::write(&ts_path, ts).unwrap();
    }
    return;
}
