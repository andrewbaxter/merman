mod diff;
mod edit;
mod pattern;
mod sexpr;

use {
    aargvark::{
        Aargvark,
        vark,
    },
    loga::{
        ResultContext,
        ea,
    },
    merman_api::api::ReqTrait,
    merman_core::{
        back::{
            BackLocation,
            back_atom_segments,
            back_id_locate,
            back_locate,
            back_locations,
            back_reference,
            back_reference_path,
            field_segments,
        },
        cursor::Located,
        document::{
            AtomId,
            Document,
            Field,
        },
        elements::ElementKeys,
        matcher::{
            match_document_strict,
            source_parse,
        },
        merge::merge_documents,
        reference::{
            Reference,
            Segment,
        },
        serialize::{
            serialize_atom,
            serialize_empty,
        },
        spec::{
            SpecBack,
            SpecCompression,
            SpecLink,
            SpecScope,
            SpecSyntax,
        },
        syntax::{
            Syntax,
            TypeId,
        },
    },
    merman_files::{
        compress::{
            encode_document,
            format_document,
            read_document,
        },
        config,
        syntax_load,
    },
    serde_json::Value,
    std::{
        collections::{
            HashMap,
            HashSet,
        },
        hash::{
            BuildHasher,
            Hash,
            Hasher,
        },
        io::Read,
        path::{
            Path,
            PathBuf,
        },
        rc::Rc,
    },
};

macro_rules! out{
    ($($arg: tt) *) => {
        {
            use std::io::Write;

            if let Err(e) = writeln!(std::io::stdout(), $($arg) *) {
                if e.kind() == std::io::ErrorKind::BrokenPipe {
                    std::process::exit(0);
                }
                panic!("Error writing to stdout: {}", e);
            }
        }
    };
}

fn alligatorus_types<
    const N: usize,
>(loaded: &Loaded, command: &str, names: [&str; N]) -> Result<[TypeId; N], loga::Error> {
    let mut out = [0; N];
    for (i, name) in names.iter().enumerate() {
        out[i] = loaded.syntax.types.iter().position(|t| t.id == *name).ok_or_else(|| {
            return loga::err_with(
                format!("`{}` is an alligatorus-only command, and this file's syntax has no `{}` type", command, name),
                ea!(file = loaded.file.display()),
            );
        })?;
    }
    return Ok(out);
}

/// A path argument. An argument starting with `--` is a flag, never a path, so a
/// file list stops at the first flag and an unknown flag is reported as
/// unrecognized.
#[derive(Clone)]
struct ArgPath(PathBuf);

impl aargvark::traits_impls::AargvarkFromStr for ArgPath {
    fn build_completer(arg: &str) -> aargvark::traits::AargvarkCompleter {
        return <PathBuf as aargvark::traits_impls::AargvarkFromStr>::build_completer(arg);
    }

    fn build_help_pattern(state: &mut aargvark::help::HelpState) -> aargvark::help::HelpPattern {
        return <PathBuf as aargvark::traits_impls::AargvarkFromStr>::build_help_pattern(state);
    }

    fn from_str(s: &str) -> Result<Self, String> {
        if s.starts_with("--") {
            return Err(format!("[{}] is a flag, not a path", s));
        }
        return Ok(ArgPath(<PathBuf as aargvark::traits_impls::AargvarkFromStr>::from_str(s)?));
    }
}

/// A text argument (reference, pattern, template, name). An argument starting with
/// `--` is a flag, never text; JSON text never starts with `--`.
#[derive(Clone)]
struct ArgText(String);

impl aargvark::traits_impls::AargvarkFromStr for ArgText {
    fn build_completer(arg: &str) -> aargvark::traits::AargvarkCompleter {
        return <String as aargvark::traits_impls::AargvarkFromStr>::build_completer(arg);
    }

    fn build_help_pattern(state: &mut aargvark::help::HelpState) -> aargvark::help::HelpPattern {
        return <String as aargvark::traits_impls::AargvarkFromStr>::build_help_pattern(state);
    }

    fn from_str(s: &str) -> Result<Self, String> {
        if s.starts_with("--") {
            return Err(format!("[{}] is a flag, not a value", s));
        }
        return Ok(ArgText(<String as aargvark::traits_impls::AargvarkFromStr>::from_str(s)?));
    }
}

fn atom_line(syntax: &Syntax, document: &Document, atom: AtomId) -> Value {
    let a = document.document_atom(atom);
    let reference = back_reference(syntax, document, &Located::Atom(atom), None).reference_format();
    let mut ids = vec![];
    let mut stack = vec![&syntax.syntax_type(a.type_).back];
    while let Some(spec) = stack.pop() {
        match spec {
            SpecBack::String(f) | SpecBack::Number(f) | SpecBack::Literal(f) => ids.push(f.id.clone()),
            SpecBack::FixedRecord(entries) => stack.extend(entries.iter().rev().filter_map(|e| e.value.as_ref())),
            SpecBack::FixedArray(elems) | SpecBack::FixedSubArray(elems) => stack.extend(elems.iter().rev()),
            SpecBack::Pair(pair) => {
                stack.push(&pair.value);
                stack.push(&pair.key);
            },
            _ => { },
        }
    }
    let names = ids.into_iter().filter_map(|id| match a.fields.get(&id) {
        Some(Field::Primitive(text)) => Some(text.clone()),
        _ => None,
    }).collect::<Vec<_>>();
    return serde_json::json!({
        "reference": reference,
        "type": syntax.syntax_type(a.type_).id,
        "field": a.parent.as_ref().map(|p| p.field.clone()),
        "names": names
    });
}

#[derive(Aargvark)]
struct Batch {
    file: ArgPath,
    out: Option<ArgPath>,
    sexpr: Option<()>,
}

#[derive(Aargvark)]
struct Check {
    files: Vec<ArgPath>,
}

#[derive(Aargvark)]
#[vark(break_help)]
enum Command {
    Batch(Batch),
    Check(Check),
    Compile,
    Context(Context),
    Copy(CopyArgs),
    Defs(Defs),
    Delete(Delete),
    DeleteMatching(DeleteMatching),
    Diff(Diff),
    Dups(Dups),
    Extract(Extract),
    Find(Find),
    Get(Get),
    Imports(Imports),
    Insert(Insert),
    Merge(Merge),
    Move(MoveArgs),
    Names(Names),
    New(New),
    Replace(Replace),
    Set(Set),
    Show(Show),
    Tool(Tool),
    Tools(Tools),
}

fn config_near(file: &Path) -> Result<config::Config, loga::Error> {
    let cwd = std::env::current_dir().context("Error getting the working directory")?;
    let file = cwd.join(file);
    let Some(dir) = file.parent() else {
        return Err(loga::err_with("A file argument has no parent directory", ea!(file = file.display())));
    };
    match std::env::var_os("MERMAN_CONFIG") {
        Some(path) => return config::config_load_file(Path::new(&path)),
        None => return config::config_load(dir, &cwd),
    }
}

#[derive(Aargvark)]
struct Context {
    file: ArgPath,
    reference: ArgText,
}

//# genemichaels-norm-skip
#[derive(Aargvark)]
struct CopyArgs {
    file: ArgPath,
    from: ArgText,
    reference: ArgText,
    place: PlaceArg,
    from_file: Option<ArgPath>,
    index: Option<usize>,
    out: Option<ArgPath>,
}

#[derive(Aargvark)]
struct Defs {
    file: ArgPath,
}

#[derive(Aargvark)]
struct Delete {
    file: ArgPath,
    out: Option<ArgPath>,
    reference: ArgText,
}

#[derive(Aargvark)]
struct DeleteMatching {
    all: Option<()>,
    file: ArgPath,
    out: Option<ArgPath>,
    pattern: ArgText,
    sexpr: Option<()>,
    within: Option<ArgText>,
}

#[derive(Aargvark)]
struct Diff {
    a: ArgPath,
    b: ArgPath,
    expect_same: Option<()>,
}

#[derive(Aargvark)]
struct Dups {
    budget: Option<()>,
    files: Vec<ArgPath>,
    min: Option<usize>,
    top: Option<usize>,
}

//# genemichaels-norm-skip
#[derive(Aargvark)]
struct Extract {
    file: ArgPath,
    reference: ArgText,
    name: ArgText,
    all: Option<()>,
    out: Option<ArgPath>,
}

#[derive(Aargvark)]
struct Find {
    depth: Option<usize>,
    file: ArgPath,
    ids: Option<()>,
    pattern: ArgText,
    regex: Option<()>,
    sexpr: Option<()>,
    template: Option<ArgText>,
    within: Option<ArgText>,
}

#[derive(Aargvark)]
struct Get {
    depth: Option<usize>,
    file: ArgPath,
    ids: Option<()>,
    reference: ArgText,
    sexpr: Option<()>,
    up: Option<usize>,
}

#[derive(Aargvark)]
struct Imports {
    files: Vec<ArgPath>,
}

//# genemichaels-norm-skip
#[derive(Aargvark)]
struct Insert {
    file: ArgPath,
    reference: ArgText,
    place: PlaceArg,
    index: Option<usize>,
    out: Option<ArgPath>,
    sexpr: Option<()>,
}

fn load(syntaxes: &mut Syntaxes, file: &Path) -> Result<Loaded, loga::Error> {
    return Ok(load_source(syntaxes, file)?.0);
}

fn load_source(syntaxes: &mut Syntaxes, file: &Path) -> Result<(Loaded, Value), loga::Error> {
    let file = std::fs::canonicalize(file).context_with("Error resolving file", ea!(file = file.display()))?;
    let (syntax, keys, compression) = syntax_of(syntaxes, &file)?;
    let value =
        source_parse(
            &read_document(&file, compression)?,
        ).context_with("Error parsing file", ea!(file = file.display()))?;
    let document = match match_document_strict(&syntax, &value) {
        Ok(d) => d,
        Err(e) => {
            return Err(
                loga::err_with(
                    format!("The file doesn't match the syntax:\n{}", e.mismatch_format()),
                    ea!(file = file.display()),
                ),
            );
        },
    };
    return Ok((Loaded {
        compression: compression,
        document: document,
        file: file,
        keys: keys,
        syntax: syntax,
    }, value));
}

struct Loaded {
    compression: SpecCompression,
    document: Document,
    file: PathBuf,
    keys: Rc<ElementKeys>,
    syntax: Rc<Syntax>,
}

fn main() {
    match (|| -> Result<(), loga::Error> {
        #[derive(Aargvark)]
        struct Args {
            command: Command,
        }

        fn value_truncate(value: &Value, depth: usize) -> Value {
            match value {
                Value::Object(o) => {
                    if depth == 0 && !o.is_empty() {
                        return Value::String("…".to_string());
                    }
                    return Value::Object(
                        o.iter().map(|(k, v)| (k.clone(), value_truncate(v, depth - 1))).collect(),
                    );
                },
                Value::Array(a) => {
                    if depth == 0 && !a.is_empty() {
                        return Value::String("…".to_string());
                    }
                    return Value::Array(a.iter().map(|v| value_truncate(v, depth - 1)).collect());
                },
                other => return other.clone(),
            }
        }

        fn lines_print(lines: &[Value]) {
            if lines.is_empty() {
                out!("[]");
                return;
            }
            out!("[");
            for (i, line) in lines.iter().enumerate() {
                out!("  {}{}", line, if i + 1 < lines.len() {
                    ","
                } else {
                    ""
                });
            }
            out!("]");
        }

        fn files_expand(files: &[ArgPath]) -> Result<Vec<PathBuf>, loga::Error> {
            let mut out = vec![];
            for file in files {
                if !file.0.is_dir() {
                    out.push(file.0.clone());
                    continue;
                }
                let config = config_near(&file.0.join("x"))?;
                let mut stack = vec![file.0.clone()];
                let mut found = vec![];
                while let Some(dir) = stack.pop() {
                    for entry in std::fs::read_dir(
                        &dir,
                    ).context_with("Error reading directory", ea!(dir = dir.display()))? {
                        let path = entry.context_with("Error reading directory", ea!(dir = dir.display()))?.path();
                        if path.is_dir() {
                            stack.push(path);
                        } else if config.config_mapping(&path).is_some() {
                            found.push(path);
                        }
                    }
                }
                found.sort();
                out.extend(found);
            }
            return Ok(out);
        }

        fn atom_code(syntax: &Syntax, document: &Document, atom: AtomId) -> AtomId {
            let mut at = atom;
            while let Some(field) = &syntax.syntax_type(document.document_atom(at).type_).transparent {
                let Some(Field::Atom(child)) = document.document_atom(at).fields.get(field) else {
                    panic!("a transparent field is an atom field");
                };
                at = *child;
            }
            return at;
        }

        fn stdin_json() -> Result<Value, loga::Error> {
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text).context("Error reading stdin")?;
            return source_parse(&text).context("stdin isn't valid JSON");
        }

        fn notation_of(sexpr: &Option<()>) -> edit::Notation {
            match sexpr {
                Some(()) => return edit::Notation::Sexpr,
                None => return edit::Notation::Json,
            }
        }

        fn stdin_value(notation: edit::Notation) -> Result<Value, loga::Error> {
            match notation {
                edit::Notation::Json => return stdin_json(),
                edit::Notation::Sexpr => {
                    let mut text = String::new();
                    std::io::stdin().read_to_string(&mut text).context("Error reading stdin")?;
                    return Ok(Value::String(text));
                },
            }
        }

        fn notation_arg(notation: edit::Notation, text: &str) -> Result<Value, loga::Error> {
            match notation {
                edit::Notation::Json => return json_arg(text),
                edit::Notation::Sexpr => return Ok(Value::String(text.to_string())),
            }
        }

        fn json_arg(text: &str) -> Result<Value, loga::Error> {
            return serde_json::from_str::<Value>(
                text,
            ).context_with("An argument isn't valid JSON", ea!(argument = text));
        }

        fn edit_prepare(
            syntaxes: &mut Syntaxes,
            file: &Path,
            ops: &[edit::Op],
            notation: edit::Notation,
        ) -> Result<(Loaded, Vec<Value>), loga::Error> {
            let mut loaded = load(syntaxes, file)?;
            let mut reports = vec![];
            for (index, op) in ops.iter().enumerate() {
                reports.push(
                    edit::op_apply(
                        &mut loaded,
                        op,
                        notation,
                    ).context_with("An edit failed; nothing was written", ea!(op = index, file = file.display()))?,
                );
            }
            return Ok((loaded, reports));
        }

        fn edit_write(loaded: &Loaded, out: Option<&Path>) -> Result<(), loga::Error> {
            let dest = out.unwrap_or(&loaded.file);
            let text = format_document(&root_serialize(loaded));
            let bytes = encode_document(&text, loaded.compression)?;
            let temp = dest.with_extension("merman_tool_tmp");
            std::fs::write(&temp, bytes).context_with("Error writing the edited file", ea!(path = temp.display()))?;
            std::fs::rename(&temp, dest).context_with("Error replacing the file", ea!(path = dest.display()))?;
            return Ok(());
        }

        fn edit_run(
            file: &Path,
            out: Option<&Path>,
            ops: Vec<edit::Op>,
            notation: edit::Notation,
        ) -> Result<(), loga::Error> {
            let (loaded, reports) = edit_prepare(&mut Syntaxes::default(), file, &ops, notation)?;
            edit_write(&loaded, out)?;
            let created = ops.iter().zip(reports).filter(|(op, report)| match op {
                edit::Op::Insert(_) | edit::Op::Copy(_) | edit::Op::Extract(_) => true,
                edit::Op::Set(set) => report["references"] != serde_json::json!([set.reference]),
                _ => false,
            }).map(|(_, report)| report).collect::<Vec<_>>();
            match created.len() {
                0 => { },
                1 => out!("{}", serde_json::to_string_pretty(&created[0]).unwrap()),
                _ => lines_print(&created),
            }
            return Ok(());
        }

        fn edit_run_pattern(
            file: &Path,
            out: Option<&Path>,
            within: &Option<ArgText>,
            pattern: &Value,
            op: edit::Op,
            notation: edit::Notation,
        ) -> Result<(), loga::Error> {
            if !file.is_dir() {
                return edit_run(file, out, vec![op], notation);
            }
            if out.is_some() {
                return Err(loga::err("`--out` is given with a directory"));
            }
            if within.is_some() {
                return Err(loga::err("`--within` is given with a directory"));
            }
            let mut syntaxes = Syntaxes::default();
            let mut edited = vec![];
            for path in files_expand(&[ArgPath(file.to_path_buf())])? {
                let loaded = load(&mut syntaxes, &path)?;
                let (pattern, atom_type) = edit::notation_pattern(&loaded, notation, pattern)?;
                let mut found = vec![];
                let root = root_serialize(&loaded);
                edit::matches_collect(&pattern::PatternKeys {
                    keys: &loaded.keys,
                    opaque: &loaded.keys.element_keys_opaque(&root),
                }, &pattern, &root, &mut vec![], &mut found);
                found.retain(|m| edit::match_is_atom(&loaded, &m.path, atom_type));
                if found.is_empty() {
                    continue;
                }
                let (loaded, reports) = edit_prepare(&mut syntaxes, &path, std::slice::from_ref(&op), notation)?;
                edited.push((loaded, reports));
            }
            if edited.is_empty() {
                return Err(
                    loga::err_with(
                        "The pattern matches nothing in any file",
                        ea!(pattern = pattern, dir = file.display()),
                    ),
                );
            }
            for (loaded, _) in &edited {
                edit_write(loaded, None)?;
            }
            return Ok(());
        }

        fn file_line(loaded: &Loaded, line: Value) -> Value {
            let mut out = serde_json::Map::new();
            out.insert("file".to_string(), Value::String(loaded.file.display().to_string()));
            if let Value::Object(o) = line {
                out.extend(o);
            } else {
                out.insert("value".to_string(), line);
            }
            return Value::Object(out);
        }

        fn api_send<I: ReqTrait>(req: I) -> Result<I::Resp, loga::Error> {
            let api_url = std::env::var("MERMAN_API_URL").context("MERMAN_API_URL isn't set")?;
            let url: http::Uri =
                format!("{}{}", api_url.trim_end_matches('/'), merman_api::API_PATH)
                    .parse()
                    .context_with("MERMAN_API_URL isn't a url", ea!(url = api_url))?;
            let rt =
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .context("Error starting async runtime")?;
            let resp: glove::Resp<I::Resp> = rt.block_on(async {
                let limits =
                    htwrap::htreq::Limits::default().with_read_body_time(std::time::Duration::from_secs(3600));
                let mut conn = htwrap::htreq::connect(limits, &url).await?;
                return htwrap::htreq::post_json(
                    &loga::Log::new_root(loga::WARN),
                    limits,
                    &mut conn,
                    &url,
                    &std::env::var("MERMAN_API_TOKEN")
                        .map(
                            |token| [("Authorization".to_string(), format!("Bearer {}", token))]
                                .into_iter()
                                .collect(),
                        )
                        .unwrap_or_default(),
                    req.to_enum(),
                ).await;
            })?;
            match resp {
                glove::Resp::Ok(r) => return Ok(r),
                glove::Resp::Err(e) => return Err(loga::err_with("The editor refused the request", ea!(err = e))),
            }
        }

        let args = vark::<Args>();
        match args.command {
            Command::Get(get) => {
                let loaded = load(&mut Syntaxes::default(), &get.file.0)?;
                let reference = reference_resolve(&loaded, &get.reference.0)?;
                let (mut path, mut range) = reference_path(&loaded, &reference)?;
                let id_atom = match (reference.id, reference.path.is_empty(), reference.range) {
                    (Some(id), true, None) => back_id_locate(
                        &loaded.syntax,
                        &loaded.document,
                        id,
                    ).map(|(atom, _)| atom),
                    _ => None,
                };
                if let Some(up) = get.up.filter(|up| *up > 0) {
                    if get.sexpr.is_some() {
                        let mut at =
                            match back_locations(&loaded.syntax, &loaded.document, &path).into_iter().next() {
                                Some(BackLocation::Atom(atom)) => atom,
                                Some(BackLocation::Field(field)) => field.atom,
                                None => match id_atom {
                                    Some(atom) => atom,
                                    None => return Err(
                                        loga::err_with(
                                            "The reference names JSON inside an atom that is neither an atom nor a field",
                                            ea!(reference = get.reference.0),
                                        ),
                                    ),
                                },
                            };
                        for _ in 0 .. up {
                            let Some(parent) = &loaded.document.document_atom(at).parent else {
                                return Err(
                                    loga::err_with(
                                        "The reference has fewer enclosing atoms than `--up` asks for",
                                        ea!(reference = get.reference.0, up = up),
                                    ),
                                );
                            };
                            at = parent.atom;
                        }
                        path = back_atom_segments(&loaded.syntax, &loaded.document, at);
                    } else {
                        path.truncate(path.len().saturating_sub(up - range.is_some() as usize));
                    }
                    range = None;
                }
                if get.sexpr.is_some() {
                    let write = match back_locations(&loaded.syntax, &loaded.document, &path).into_iter().next() {
                        Some(BackLocation::Atom(atom)) => sexpr::SexprWrite::Atom(atom),
                        Some(BackLocation::Field(field)) => sexpr::SexprWrite::Field(sexpr::SexprWriteField {
                            atom: field.atom,
                            field: field.field,
                            range: range.map(
                                |(begin, end)| (
                                    begin.saturating_sub(field.offset),
                                    end.saturating_sub(field.offset),
                                ),
                            ),
                        }),
                        None => match id_atom {
                            Some(atom) => sexpr::SexprWrite::Atom(atom),
                            None => return Err(
                                loga::err_with(
                                    "The reference names JSON inside an atom that is neither an atom nor a field",
                                    ea!(reference = get.reference.0),
                                ),
                            ),
                        },
                    };
                    let text =
                        sexpr::sexpr_write(
                            &loaded.syntax,
                            &loaded.document,
                            write,
                            get.ids.is_some(),
                            get.depth,
                        ).context_with("Error writing an s-expression", ea!(reference = get.reference.0))?;
                    out!("{}", text);
                    return Ok(());
                }
                if get.ids.is_some() {
                    return Err(loga::err("`--ids` writes ids into `--sexpr` output; JSON output always has them"));
                }
                let mut root = root_serialize(&loaded);
                let mut value = value_walk(&mut root, &path).take();
                if let Some((begin, end)) = range {
                    value = match value {
                        Value::Array(elements) => {
                            let end = end.min(elements.len());
                            Value::Array(elements.into_iter().take(end).skip(begin.min(end)).collect())
                        },
                        Value::String(text) => {
                            let end = end.min(text.chars().count());
                            Value::String(text.chars().take(end).skip(begin.min(end)).collect())
                        },
                        other => other,
                    };
                }
                if let Some(depth) = get.depth {
                    value = value_truncate(&value, depth);
                }
                let (reference, id) = reference_at(&loaded, &path, range);
                out!("{}", serde_json::to_string_pretty(&serde_json::json!({
                    "reference": reference,
                    "id": id,
                    "value": value
                })).unwrap());
                return Ok(());
            },
            Command::Find(find) => {
                let sexpr = find.sexpr.is_some();
                if find.ids.is_some() && !sexpr {
                    return Err(loga::err("`--ids` writes ids into `--sexpr` output; JSON output always has them"));
                }
                let json_pattern = match sexpr {
                    true => None,
                    false => {
                        let pattern =
                            serde_json::from_str::<Value>(
                                &find.pattern.0,
                            ).context_with("The pattern isn't valid JSON", ea!(pattern = find.pattern.0))?;
                        pattern::pattern_validate(&pattern, find.regex.is_some())?;
                        Some(pattern)
                    },
                };
                let json_template = match (&find.template, sexpr) {
                    (Some(t), false) => {
                        let template = json_arg(&t.0)?;
                        pattern::template_validate(&template)?;
                        Some(template)
                    },
                    _ => None,
                };
                let dir = find.file.0.is_dir();
                if dir && find.within.is_some() {
                    return Err(loga::err("`--within` is given with a directory"));
                }
                let mut syntaxes = Syntaxes::default();
                let mut out = vec![];
                let mut texts = vec![];
                let mut pattern_read = false;
                let mut pattern_unread = vec![];
                for file in files_expand(&[find.file.clone()])? {
                    fn find_walk(
                        keys: &pattern::PatternKeys,
                        pattern: &Value,
                        regex: bool,
                        path: &mut Vec<Segment>,
                        value: &Value,
                        out: &mut Vec<(Vec<Segment>, HashMap<String, Value>, Value)>,
                    ) {
                        if keys.opaque.contains(&(value as *const Value as usize)) {
                            return;
                        }
                        let mut bindings = HashMap::new();
                        if pattern::pattern_match(keys, pattern, value, regex, &mut bindings, &mut false) {
                            out.push((path.clone(), bindings, value.clone()));
                        }
                        match value {
                            Value::Object(o) => {
                                for (k, v) in o {
                                    path.push(Segment::Key(k.clone()));
                                    find_walk(keys, pattern, regex, path, v, out);
                                    path.pop();
                                }
                            },
                            Value::Array(a) => {
                                for (i, v) in a.iter().enumerate() {
                                    path.push(Segment::Index(i));
                                    find_walk(keys, pattern, regex, path, v, out);
                                    path.pop();
                                }
                            },
                            _ => { },
                        }
                    }

                    let loaded = load(&mut syntaxes, &file)?;
                    let read = |text: &str, mode| {
                        return sexpr::sexpr_read(
                            &loaded.syntax,
                            text,
                            sexpr::SexprSlot::Any,
                            mode,
                            None,
                        ).context_with("Error reading an s-expression", ea!(text = text));
                    };
                    let (pattern, holes, atom_type) = match &json_pattern {
                        Some(pattern) => (pattern.clone(), HashMap::new(), None),
                        None => match read(&find.pattern.0, sexpr::SexprMode::Pattern) {
                            Ok(read) => {
                                pattern::pattern_validate(&read.value, find.regex.is_some())?;
                                pattern_read = true;
                                let atom_type = match read.slot {
                                    sexpr::SexprSlot::Type(t) => Some(t),
                                    _ => None,
                                };
                                (read.value, read.holes, atom_type)
                            },
                            Err(e) => {
                                if !dir {
                                    return Err(e);
                                }
                                pattern_unread.push(e);
                                continue;
                            },
                        },
                    };
                    let template = match (&find.template, &json_template) {
                        (_, Some(template)) => Some((template.clone(), sexpr::SexprSlot::Any)),
                        (Some(t), None) => {
                            let read = read(&t.0, sexpr::SexprMode::Template)?;
                            pattern::template_validate(&read.value)?;
                            let slot = match read.slot {
                                sexpr::SexprSlot::Any => {
                                    let Some(Value::String(name)) = read.value.get("$hole") else {
                                        unreachable!();
                                    };
                                    holes
                                        .get(name)
                                        .cloned()
                                        .ok_or_else(
                                            || loga::err_with(
                                                "The template uses a hole the pattern doesn't bind",
                                                ea!(hole = name),
                                            ),
                                        )?
                                },
                                slot => slot,
                            };
                            Some((read.value, slot))
                        },
                        (None, None) => None,
                    };
                    let path = match &find.within {
                        Some(within) => reference_path(&loaded, &reference_resolve(&loaded, &within.0)?)?.0,
                        None => vec![],
                    };
                    let root = root_serialize(&loaded);
                    let mut found = vec![];
                    find_walk(&pattern::PatternKeys {
                        keys: &loaded.keys,
                        opaque: &loaded.keys.element_keys_opaque(&root),
                    }, &pattern, find.regex.is_some(), &mut path.clone(), value_at(&root, &path), &mut found);
                    found.retain(|(path, _, _)| edit::match_is_atom(&loaded, path, atom_type));
                    for (path, bindings, value) in found {
                        let (reference, id) = reference_at(&loaded, &path, None);
                        if sexpr {
                            let text = match &template {
                                Some((template, slot)) => {
                                    let value = pattern::template_fill(template, &bindings)?;
                                    sexpr::sexpr_write(
                                        &loaded.syntax,
                                        &loaded.document,
                                        sexpr::SexprWrite::Value(sexpr::SexprWriteValue {
                                            slot: slot,
                                            value: &value,
                                        }),
                                        find.ids.is_some(),
                                        None,
                                    )?
                                },
                                None => {
                                    let Some(BackLocation::Atom(atom)) =
                                        back_locations(&loaded.syntax, &loaded.document, &path)
                                            .into_iter()
                                            .next() else {
                                            return Err(
                                                loga::err_with("A match isn't an atom", ea!(reference = reference)),
                                            );
                                        };
                                    sexpr::sexpr_write(
                                        &loaded.syntax,
                                        &loaded.document,
                                        sexpr::SexprWrite::Atom(atom),
                                        find.ids.is_some(),
                                        find.depth,
                                    )?
                                },
                            };
                            texts.push(format!("{}{} {}", if dir {
                                loaded.file.display().to_string()
                            } else {
                                String::new()
                            }, reference, text));
                            continue;
                        }
                        let value = match &template {
                            Some((template, _)) => pattern::template_fill(template, &bindings)?,
                            None => value_truncate(&value, find.depth.unwrap_or(4)),
                        };
                        let line = serde_json::json!({
                            "reference": reference,
                            "id": id,
                            "value": value
                        });
                        out.push(if dir {
                            file_line(&loaded, line)
                        } else {
                            line
                        });
                    }
                }
                if sexpr {
                    if !pattern_read && !pattern_unread.is_empty() {
                        return Err(loga::agg_err("The pattern reads in no file's syntax", pattern_unread));
                    }
                    for text in texts {
                        out!("{}", text);
                    }
                    return Ok(());
                }
                out!("{}", serde_json::to_string_pretty(&Value::Array(out)).unwrap());
                return Ok(());
            },
            Command::Set(set) => {
                let notation = notation_of(&set.sexpr);
                return edit_run(
                    &set.file.0,
                    set.out.as_ref().map(|o| o.0.as_path()),
                    vec![edit::Op::Set(edit::OpSet {
                        reference: set.reference.0,
                        value: stdin_value(notation)?,
                    })],
                    notation,
                );
            },
            Command::Delete(delete) => {
                return edit_run(
                    &delete.file.0,
                    delete.out.as_ref().map(|o| o.0.as_path()),
                    vec![edit::Op::Delete(edit::OpDelete { reference: delete.reference.0 })],
                    edit::Notation::Json,
                );
            },
            Command::Insert(insert) => {
                let notation = notation_of(&insert.sexpr);
                let value = stdin_value(notation)?;
                return edit_run(
                    &insert.file.0,
                    insert.out.as_ref().map(|o| o.0.as_path()),
                    vec![edit::Op::Insert(edit::OpInsert {
                        reference: insert.reference.0,
                        place: insert.place.place(),
                        index: insert.index,
                        value: value,
                    })],
                    notation,
                );
            },
            Command::Replace(replace) => {
                let notation = notation_of(&replace.sexpr);
                let pattern = notation_arg(notation, &replace.pattern.0)?;
                return edit_run_pattern(
                    &replace.file.0,
                    replace.out.as_ref().map(|o| o.0.as_path()),
                    &replace.within,
                    &pattern,
                    edit::Op::Replace(edit::OpReplace {
                        pattern: pattern.clone(),
                        template: notation_arg(notation, &replace.template.0)?,
                        within: replace.within.as_ref().map(|w| w.0.clone()),
                        all: replace.all.is_some(),
                    }),
                    notation,
                );
            },
            Command::DeleteMatching(delete) => {
                let notation = notation_of(&delete.sexpr);
                let pattern = notation_arg(notation, &delete.pattern.0)?;
                return edit_run_pattern(
                    &delete.file.0,
                    delete.out.as_ref().map(|o| o.0.as_path()),
                    &delete.within,
                    &pattern,
                    edit::Op::DeleteMatching(edit::OpDeleteMatching {
                        pattern: pattern.clone(),
                        within: delete.within.as_ref().map(|w| w.0.clone()),
                        all: delete.all.is_some(),
                    }),
                    notation,
                );
            },
            Command::Copy(copy) => {
                return edit_run(
                    &copy.file.0,
                    copy.out.as_ref().map(|o| o.0.as_path()),
                    vec![edit::Op::Copy(edit::OpCopy {
                        from_file: copy.from_file.map(|f| f.0),
                        from: copy.from.0,
                        reference: copy.reference.0,
                        place: copy.place.place(),
                        index: copy.index,
                    })],
                    edit::Notation::Json,
                );
            },
            Command::Move(m) => {
                return edit_run(&m.file.0, m.out.as_ref().map(|o| o.0.as_path()), vec![edit::Op::Move(edit::OpMove {
                    from: m.from.0,
                    reference: m.reference.0,
                    place: m.place.place(),
                    index: m.index,
                })], edit::Notation::Json);
            },
            Command::Extract(extract) => {
                return edit_run(
                    &extract.file.0,
                    extract.out.as_ref().map(|o| o.0.as_path()),
                    vec![edit::Op::Extract(edit::OpExtract {
                        reference: extract.reference.0,
                        name: extract.name.0,
                        all: extract.all.is_some(),
                    })],
                    edit::Notation::Json,
                );
            },
            Command::Batch(batch) => {
                let ops =
                    serde_json::from_value::<Vec<edit::Op>>(
                        stdin_json()?,
                    ).context("stdin isn't a JSON array of edit operations")?;
                return edit_run(
                    &batch.file.0,
                    batch.out.as_ref().map(|o| o.0.as_path()),
                    ops,
                    notation_of(&batch.sexpr),
                );
            },
            Command::Diff(d) => {
                let mut syntaxes = Syntaxes::default();
                let a = load(&mut syntaxes, &d.a.0)?;
                let b = load(&mut syntaxes, &d.b.0)?;
                let changes = diff::diff_documents(&a, &root_serialize(&a), &b, &root_serialize(&b))?;
                lines_print(&changes);
                if d.expect_same.is_some() && !changes.is_empty() {
                    std::process::exit(1);
                }
                return Ok(());
            },
            Command::Compile => {
                let resp = api_send(merman_api::ReqLangFlush {})?;
                let mut out = serde_json::Map::new();
                let mut failed = false;
                for server in resp.servers {
                    let compiled = match server.result {
                        Ok(compiled) => compiled,
                        Err(e) => {
                            failed = true;
                            out.insert(server.server, serde_json::json!({
                                "error": e
                            }));
                            continue;
                        },
                    };
                    let mut units = vec![];
                    for unit in compiled {
                        fn location_ref(location: &merman_langserver::Location) -> String {
                            let source = match &location.source {
                                merman_langserver::Source::Local(local) => local.path.clone(),
                                merman_langserver::Source::Remote(remote) => remote.spec.clone(),
                            };
                            return match location.expr {
                                Some(expr) => format!("{}#{}", source, expr),
                                None => source,
                            };
                        }

                        let mut errors = vec![];
                        for error in unit.errors {
                            failed = true;
                            errors.push(serde_json::json!({
                                "location": location_ref(&error.location),
                                "message": error.message,
                                "related": error.related.iter().map(|r| serde_json::json!({
                                    "location": location_ref(&r.location),
                                    "description": r.description
                                })).collect::< Vec < _ >>()
                            }));
                        }
                        units.push(serde_json::json!({
                            "source": location_ref(&merman_langserver::Location {
                                source: unit.source,
                                expr: None,
                            }),
                            "import_state": unit.import_state,
                            "errors": errors
                        }));
                    }
                    out.insert(server.server, Value::Array(units));
                }
                out!("{}", serde_json::to_string_pretty(&Value::Object(out)).unwrap());
                if failed {
                    std::process::exit(1);
                }
                return Ok(());
            },
            Command::Tools(tools) => {
                let file =
                    std::fs::canonicalize(
                        &tools.file.0,
                    ).context_with("Error resolving file", ea!(file = tools.file.0.display()))?;
                let resp = api_send(merman_api::ReqLangTools { path: file.to_string_lossy().into_owned() })?;
                let mut out = serde_json::Map::new();
                for server in resp.servers {
                    let mut list = vec![];
                    for tool in server.tools {
                        let schema =
                            serde_json::from_str::<Value>(
                                &tool.args_schema_json,
                            ).unwrap_or(Value::String(tool.args_schema_json));
                        list.push(serde_json::json!({
                            "name": tool.name,
                            "description": tool.description,
                            "args_schema": schema
                        }));
                    }
                    out.insert(server.server, Value::Array(list));
                }
                out!("{}", serde_json::to_string_pretty(&Value::Object(out)).unwrap());
                return Ok(());
            },
            Command::Tool(tool) => {
                let file =
                    std::fs::canonicalize(
                        &tool.file.0,
                    ).context_with("Error resolving file", ea!(file = tool.file.0.display()))?;
                let path = file.to_string_lossy().into_owned();
                let reference = reference_parse(&tool.reference.0)?;
                let Some(expr) = reference.id else {
                    return Err(
                        loga::err_with(
                            "The reference must name an element by id (#ID)",
                            ea!(reference = tool.reference.0),
                        ),
                    );
                };
                let state = api_send(merman_api::ReqLangFileState { path: path.clone() })?;
                let mut compiled = vec![];
                for server in state.servers {
                    let Some(state) = server.state else {
                        continue;
                    };
                    for compile in state.compiles {
                        compiled.push((server.server.clone(), compile.import_state, compile.started_ms));
                    }
                }
                compiled.sort_by(|a, b| b.2.cmp(&a.2));
                let Some((server, import_state, _)) = compiled.into_iter().next() else {
                    return Err(loga::err_with("No language server has compiled this file", ea!(file = path)));
                };
                let mut args = match tool.args {
                    Some(text) => match json_arg(&text.0)? {
                        Value::Object(o) => o,
                        _ => return Err(loga::err("The arguments must be a JSON object")),
                    },
                    None => serde_json::Map::new(),
                };
                args.insert("source".to_string(), serde_json::json!({
                    "local": {
                        "path": path
                    }
                }));
                args.insert("import_state".to_string(), Value::from(import_state));
                args.insert("expr".to_string(), Value::from(expr));
                let resp = api_send(merman_api::ReqLangTool {
                    apply: true,
                    args_json: Value::Object(args).to_string(),
                    client: "merman-tool".to_string(),
                    name: tool.name.0,
                    server: server,
                })?;
                let report =
                    serde_json::from_str::<Value>(&resp.report_json).unwrap_or(Value::String(resp.report_json));
                out!("{}", serde_json::to_string_pretty(&serde_json::json!({
                    "applied": resp.applied,
                    "report": report
                })).unwrap());
                return Ok(());
            },
            Command::New(new) => {
                if new.file.0.exists() {
                    return Err(loga::err_with("The file exists", ea!(file = new.file.0.display())));
                }
                let (syntax, _, compression) = syntax_of(&mut Syntaxes::default(), &new.file.0)?;
                let bytes = encode_document(&format_document(&serialize_empty(&syntax)), compression)?;
                std::fs::write(
                    &new.file.0,
                    bytes,
                ).context_with("Error writing the new file", ea!(file = new.file.0.display()))?;
                return Ok(());
            },
            Command::Show(show) => {
                let config = config_near(&show.file.0)?;
                let (_, compression) = syntax_load(&config, &show.file.0)?;
                let text = read_document(&show.file.0, compression)?;
                let value =
                    source_parse(&text).context_with("Error parsing file", ea!(file = show.file.0.display()))?;
                out!("{}", serde_json::to_string_pretty(&value).unwrap());
                return Ok(());
            },
            Command::Check(check) => {
                let mut failed = false;
                let mut syntaxes = Syntaxes::default();
                let mut modules = HashMap::<PathBuf, Result<Loaded, String>>::new();
                for file in files_expand(&check.files)? {
                    let loaded = match load(&mut syntaxes, &file) {
                        Ok(loaded) => loaded,
                        Err(e) => {
                            failed = true;
                            out!("{}", serde_json::json!({
                                "file": file.display().to_string(),
                                "error": e.to_string()
                            }));
                            continue;
                        },
                    };
                    let mut counts = std::collections::BTreeMap::<i64, usize>::new();
                    for atom in &loaded.document.atoms {
                        for id in &atom.back_ids {
                            *counts.entry(*id).or_insert(0) += 1;
                        }
                    }
                    let duplicate =
                        counts
                            .iter()
                            .filter(|(id, n)| **id >= 0 && **n > 1)
                            .map(|(id, _)| *id)
                            .collect::<Vec<_>>();
                    let unassigned = counts.iter().filter(|(id, _)| **id < 0).map(|(_, n)| *n).sum::<usize>();
                    let unmatched = unmatched_lines(&loaded.syntax, &loaded.document);
                    let mut dangling = vec![];
                    for (index, atom) in loaded.document.atoms.iter().enumerate() {
                        fn link_missing(target: &Loaded, element: &str) -> Option<String> {
                            let Ok(id) = element.parse::<i64>() else {
                                return Some("The link's element isn't an id".to_string());
                            };
                            if back_id_locate(&target.syntax, &target.document, id).is_none() {
                                return Some(format!("No element of {} has id {}", target.file.display(), id));
                            }
                            return None;
                        }

                        let Some(SpecLink::Element(link)) = &loaded.syntax.syntax_type(atom.type_).link else {
                            continue;
                        };
                        let element = loaded.document.document_primitive(index, &link.element);
                        let module = match &link.module {
                            Some(field) => {
                                let Some(Field::Array(children)) = atom.fields.get(field) else {
                                    panic!("a link's module field is an array field");
                                };
                                children.first().map(|child| {
                                    let Value::String(module) =
                                        serialize_atom(&loaded.syntax, &loaded.document, *child) else {
                                            panic!("a link's module serializes to a string");
                                        };
                                    return module;
                                })
                            },
                            None => None,
                        };
                        let error = match module.as_ref() {
                            Some(module) => {
                                let path = loaded.file.parent().unwrap().join(module);
                                let target =
                                    modules
                                        .entry(path.clone())
                                        .or_insert_with(|| load(&mut syntaxes, &path).map_err(|e| e.to_string()));
                                match target {
                                    Ok(target) => link_missing(target, element),
                                    Err(e) => Some(format!("The module doesn't load: {}", e)),
                                }
                            },
                            None => link_missing(&loaded, element),
                        };
                        if let Some(error) = error {
                            dangling.push(serde_json::json!({
                                "reference": back_reference(
                                    &loaded.syntax,
                                    &loaded.document,
                                    &Located::Atom(index),
                                    None,
                                ).reference_format(),
                                "module": module,
                                "element": element,
                                "error": error
                            }));
                        }
                    }
                    if duplicate.is_empty() && unassigned == 0 && unmatched.is_empty() && dangling.is_empty() {
                        continue;
                    }
                    failed = true;
                    let mut line = serde_json::Map::new();
                    line.insert("file".to_string(), Value::String(file.display().to_string()));
                    if !duplicate.is_empty() {
                        line.insert("duplicate_ids".to_string(), serde_json::json!(duplicate));
                    }
                    if unassigned > 0 {
                        line.insert("unassigned_ids".to_string(), serde_json::json!(unassigned));
                    }
                    if !unmatched.is_empty() {
                        line.insert("unmatched".to_string(), serde_json::json!(unmatched));
                    }
                    if !dangling.is_empty() {
                        line.insert("dangling_links".to_string(), Value::Array(dangling));
                    }
                    out!("{}", Value::Object(line));
                }
                if failed {
                    std::process::exit(1);
                }
                return Ok(());
            },
            Command::Dups(d) => {
                fn code_of<'a>(keys: &ElementKeys, value: &'a Value) -> &'a Value {
                    let mut at = value;
                    while let Some(child) = keys.element_keys_child(at) {
                        at = child;
                    }
                    return at;
                }

                fn strings_collect(value: &Value, out: &mut Vec<String>, limit: usize) {
                    if out.len() >= limit {
                        return;
                    }
                    match value {
                        Value::String(s) => {
                            if !out.contains(s) {
                                out.push(s.clone());
                            }
                        },
                        Value::Object(o) => {
                            for v in o.values() {
                                strings_collect(v, out, limit);
                            }
                        },
                        Value::Array(a) => {
                            for v in a {
                                strings_collect(v, out, limit);
                            }
                        },
                        _ => { },
                    }
                }

                struct AlphaClass {
                    count: usize,
                    first_file: usize,
                    first_id: i64,
                }

                struct Alpha {
                    classes: HashMap<u64, AlphaClass>,
                    hasher: std::hash::RandomState,
                }

                let min = d.min.unwrap_or(20);
                let top = d.top.unwrap_or(10);
                let files = files_expand(&d.files)?;
                let mut syntaxes = Syntaxes::default();
                let mut alpha = Alpha {
                    hasher: std::hash::RandomState::new(),
                    classes: HashMap::new(),
                };
                let mut results = vec![];
                for (file_index, file) in files.iter().enumerate() {
                    struct Shapes<'k> {
                        classes: HashMap<u64, Class>,
                        hasher: std::hash::RandomState,
                        imports: &'k HashMap<usize, String>,
                        keys: &'k ElementKeys,
                        nodes: HashMap<usize, Shape>,
                    }

                    struct Shape {
                        hash: u64,
                        size: usize,
                    }

                    struct Class {
                        count: usize,
                        example: i64,
                        size: usize,
                    }

                    fn shape_walk(shapes: &mut Shapes, value: &Value) -> (u64, usize) {
                        let value = code_of(shapes.keys, value);
                        let mut hasher = shapes.hasher.build_hasher();
                        let mut size = 0;
                        match value {
                            _ if shapes.keys.element_keys_standalone(value) => {
                                5u8.hash(&mut hasher);
                                return (hasher.finish(), 0);
                            },
                            _ if shapes.imports.contains_key(&(value as *const Value as usize)) => {
                                4u8.hash(&mut hasher);
                                shapes.imports[&(value as *const Value as usize)].hash(&mut hasher);
                            },
                            Value::Object(o) => {
                                0u8.hash(&mut hasher);
                                for (k, v) in o {
                                    if shapes.keys.id.as_deref() == Some(k.as_str()) {
                                        continue;
                                    }
                                    k.hash(&mut hasher);
                                    let (h, s) = shape_walk(shapes, v);
                                    h.hash(&mut hasher);
                                    size += s;
                                }
                            },
                            Value::Array(a) => {
                                1u8.hash(&mut hasher);
                                for v in a.iter().filter(|v| !shapes.keys.element_keys_standalone(v)) {
                                    let (h, s) = shape_walk(shapes, v);
                                    h.hash(&mut hasher);
                                    size += s;
                                }
                            },
                            other => {
                                2u8.hash(&mut hasher);
                                other.to_string().hash(&mut hasher);
                            },
                        }
                        let hash = hasher.finish();
                        if let Some(id) = shapes.keys.element_keys_id(value) {
                            size += 1;
                            shapes.nodes.insert(value as *const Value as usize, Shape {
                                hash: hash,
                                size: size,
                            });
                            let class = shapes.classes.entry(hash).or_insert(Class {
                                count: 0,
                                example: id,
                                size: size,
                            });
                            class.count += 1;
                        }
                        return (hash, size);
                    }

                    fn maximal_walk<
                        'a,
                    >(
                        shapes: &Shapes,
                        value: &'a Value,
                        min: usize,
                        occurrences: &mut HashMap<u64, usize>,
                        examples: &mut HashMap<u64, &'a Value>,
                    ) {
                        if let Some(shape) = shapes.nodes.get(&(value as *const Value as usize)) {
                            if shapes.classes[&shape.hash].count >= 2 && shape.size >= min {
                                *occurrences.entry(shape.hash).or_insert(0) += 1;
                                examples.entry(shape.hash).or_insert(value);
                                return;
                            }
                        }
                        match value {
                            Value::Object(o) => {
                                for v in o.values() {
                                    maximal_walk(shapes, v, min, occurrences, examples);
                                }
                            },
                            Value::Array(a) => {
                                for v in a {
                                    maximal_walk(shapes, v, min, occurrences, examples);
                                }
                            },
                            _ => { },
                        }
                    }

                    #[derive(Clone, Copy, PartialEq, Eq, Hash)]
                    enum Role {
                        Bind,
                        Use,
                    }

                    struct AlphaFile {
                        hashes: Vec<u64>,
                        ids: Vec<i64>,
                        sizes: Vec<usize>,
                    }

                    struct AlphaWalk<'a, 'r> {
                        alpha: &'r mut Alpha,
                        file: AlphaFile,
                        file_index: usize,
                        imports: &'r HashMap<usize, String>,
                        keys: &'r ElementKeys,
                        names: Vec<(&'a str, Role)>,
                        roles: &'r HashMap<usize, Role>,
                    }

                    fn alpha_walk<'a>(walk: &mut AlphaWalk<'a, '_>, value: &'a Value) -> (u64, usize) {
                        let value = code_of(walk.keys, value);
                        let mut hasher = walk.alpha.hasher.build_hasher();
                        if walk.keys.element_keys_standalone(value) {
                            5u8.hash(&mut hasher);
                            return (hasher.finish(), 0);
                        }
                        let start = walk.names.len();
                        let id = walk.keys.element_keys_id(value);
                        let slot = id.map(|id| {
                            walk.file.hashes.push(0);
                            walk.file.ids.push(id);
                            walk.file.sizes.push(0);
                            return walk.file.hashes.len() - 1;
                        });
                        let mut size = 0;
                        match value {
                            _ if walk.imports.contains_key(&(value as *const Value as usize)) => {
                                4u8.hash(&mut hasher);
                                walk.imports[&(value as *const Value as usize)].hash(&mut hasher);
                            },
                            Value::Object(o) => {
                                0u8.hash(&mut hasher);
                                for (k, v) in o {
                                    if walk.keys.id.as_deref() == Some(k.as_str()) {
                                        continue;
                                    }
                                    k.hash(&mut hasher);
                                    let (h, s) = alpha_walk(walk, v);
                                    h.hash(&mut hasher);
                                    size += s;
                                }
                            },
                            Value::Array(a) => {
                                1u8.hash(&mut hasher);
                                for v in a.iter().filter(|v| !walk.keys.element_keys_standalone(v)) {
                                    let (h, s) = alpha_walk(walk, v);
                                    h.hash(&mut hasher);
                                    size += s;
                                }
                            },
                            Value::String(text) if walk.roles.contains_key(&(value as *const Value as usize)) => {
                                let role = walk.roles[&(value as *const Value as usize)];
                                3u8.hash(&mut hasher);
                                role.hash(&mut hasher);
                                walk.names.push((text.as_str(), role));
                            },
                            other => {
                                2u8.hash(&mut hasher);
                                other.to_string().hash(&mut hasher);
                            },
                        }
                        let skeleton = hasher.finish();
                        if let (Some(slot), Some(id)) = (slot, id) {
                            size += 1;
                            let names = &walk.names[start..];
                            let bound =
                                names
                                    .iter()
                                    .filter(|(_, role)| *role == Role::Bind)
                                    .map(|(name, _)| *name)
                                    .collect::<HashSet<_>>();
                            let mut order = HashMap::new();
                            let mut hasher = walk.alpha.hasher.build_hasher();
                            skeleton.hash(&mut hasher);
                            for (name, _) in names {
                                if bound.contains(name) {
                                    let next = order.len();
                                    0u8.hash(&mut hasher);
                                    order.entry(*name).or_insert(next).hash(&mut hasher);
                                } else {
                                    1u8.hash(&mut hasher);
                                    name.hash(&mut hasher);
                                }
                            }
                            let hash = hasher.finish();
                            walk.file.hashes[slot] = hash;
                            walk.file.sizes[slot] = size;
                            walk.alpha.classes.entry(hash).or_insert(AlphaClass {
                                count: 0,
                                first_file: walk.file_index,
                                first_id: id,
                            }).count += 1;
                        }
                        return (skeleton, size);
                    }

                    let (loaded, root) = match load_source(&mut syntaxes, file) {
                        Ok(found) => found,
                        Err(e) => {
                            results.push(Err(e.to_string()));
                            continue;
                        },
                    };
                    let keys = &*loaded.keys;
                    let (roles, imports) = {
                        let at = |path: &[Segment]| {
                            let mut at = &root;
                            for segment in path {
                                at = match segment {
                                    Segment::Key(key) => &at[key.as_str()],
                                    Segment::Index(index) => &at[*index],
                                };
                            }
                            return at;
                        };
                        let mut roles = HashMap::new();
                        let mut imports = HashMap::new();
                        for (atom, a) in loaded.document.atoms.iter().enumerate() {
                            let type_ = loaded.syntax.syntax_type(a.type_);
                            if let Some(field) = &type_.import {
                                let path = back_atom_segments(&loaded.syntax, &loaded.document, atom);
                                let mut target = path.clone();
                                target.extend(field_segments(&loaded.syntax, &loaded.document, atom, field).0);
                                imports.insert(
                                    at(&path) as *const Value as usize,
                                    keys.element_keys_shape(at(&target)).to_string(),
                                );
                            }
                            let (role, field) = match &type_.scope {
                                Some(SpecScope::Bind(field)) => (Role::Bind, field),
                                Some(SpecScope::Use(field)) => (Role::Use, field),
                                None => continue,
                            };
                            let mut path = back_atom_segments(&loaded.syntax, &loaded.document, atom);
                            path.extend(field_segments(&loaded.syntax, &loaded.document, atom, field).0);
                            roles.insert(at(&path) as *const Value as usize, role);
                        }
                        (roles, imports)
                    };
                    let mut shapes = Shapes {
                        hasher: alpha.hasher.clone(),
                        imports: &imports,
                        keys: keys,
                        nodes: HashMap::new(),
                        classes: HashMap::new(),
                    };
                    let (_, total) = shape_walk(&mut shapes, &root);
                    let mut occurrences = HashMap::new();
                    let mut examples = HashMap::new();
                    maximal_walk(&shapes, &root, min, &mut occurrences, &mut examples);
                    let mut repeats = occurrences.iter().filter(|(_, n)| **n >= 2).map(|(hash, n)| {
                        let class = &shapes.classes[hash];
                        return (class.size * (n - 1), *n, class.size, class.example, *hash);
                    }).collect::<Vec<_>>();
                    repeats.sort_by(|a, b| b.0.cmp(&a.0).then(b.2.cmp(&a.2)).then(a.3.cmp(&b.3)));
                    let redundant = repeats.iter().map(|r| r.0).sum::<usize>();
                    let largest_repeat = repeats.iter().map(|r| r.2).max().unwrap_or(0);
                    let tops = {
                        let mut at = &root;
                        loop {
                            match at {
                                Value::Array(a) => break a
                                    .iter()
                                    .filter(|t| !keys.element_keys_standalone(t))
                                    .map(|t| code_of(keys, t))
                                    .collect::<Vec<_>>(),
                                Value::Object(o) if o.len() == 1 && keys.element_keys_id(at).is_none() => at =
                                    o.values().next().unwrap(),
                                _ => break vec![&root],
                            }
                        }
                    };
                    let mut largest_top = (0usize, None, vec![]);
                    for t in &tops {
                        let size = shapes.nodes.get(&(*t as *const Value as usize)).map(|s| s.size).unwrap_or(0);
                        if size > largest_top.0 {
                            let mut names = vec![];
                            strings_collect(t, &mut names, 3);
                            largest_top = (size, keys.element_keys_id(t), names);
                        }
                    }
                    let share = |copied: usize| if total == 0 {
                        0.
                    } else {
                        copied as f64 / total as f64
                    };
                    let mut json = serde_json::Map::new();
                    json.insert("file".to_string(), Value::String(file.display().to_string()));
                    json.insert("nodes".to_string(), total.into());
                    json.insert("top_level".to_string(), tops.len().into());
                    json.insert("largest_top_level".to_string(), serde_json::json!({
                        "reference": largest_top.1.map(|i| format!("#{}", i)),
                        "nodes": largest_top.0,
                        "names": largest_top.2
                    }));
                    json.insert(
                        "copies_share".to_string(),
                        serde_json::json!((share(redundant) * 1000.).round() / 1000.),
                    );
                    json.insert("largest_repeat".to_string(), largest_repeat.into());
                    json.insert(
                        "repeats".to_string(),
                        Value::Array(repeats.iter().take(top).map(|(red, n, size, example, hash)| {
                            let mut names = vec![];
                            strings_collect(examples[hash], &mut names, 12);
                            return serde_json::json!({
                                "reference": format !("#{}", example),
                                "count": n,
                                "nodes": size,
                                "copied_nodes": red,
                                "names": names
                            });
                        }).collect()),
                    );
                    let mut walk = AlphaWalk {
                        alpha: &mut alpha,
                        file: AlphaFile {
                            hashes: vec![],
                            ids: vec![],
                            sizes: vec![],
                        },
                        file_index: file_index,
                        imports: &imports,
                        keys: keys,
                        names: vec![],
                        roles: &roles,
                    };
                    alpha_walk(&mut walk, &root);
                    results.push(Ok((json, walk.file, total, largest_top.0, loaded.keys.clone())));
                }
                let mut failed = false;
                let mut errored = false;
                for (file_index, (file, result)) in files.iter().zip(results).enumerate() {
                    const BUDGET_SHARE: f64 = 0.15;
                    const BUDGET_REPEAT: usize = 200;
                    const BUDGET_TOP: usize = 20_000;

                    fn nodes_by_id<
                        'a,
                    >(
                        keys: &ElementKeys,
                        value: &'a Value,
                        wanted: &HashSet<i64>,
                        out: &mut HashMap<i64, &'a Value>,
                    ) {
                        let value = code_of(keys, value);
                        if keys.element_keys_standalone(value) {
                            return;
                        }
                        if let Some(id) = keys.element_keys_id(value).filter(|id| wanted.contains(id)) {
                            out.entry(id).or_insert(value);
                        }
                        match value {
                            Value::Object(o) => {
                                for v in o.values() {
                                    nodes_by_id(keys, v, wanted, out);
                                }
                            },
                            Value::Array(a) => {
                                for v in a {
                                    nodes_by_id(keys, v, wanted, out);
                                }
                            },
                            _ => { },
                        }
                    }

                    let (mut json, alpha_file, total, largest_top, keys) = match result {
                        Ok(found) => found,
                        Err(e) => {
                            errored = true;
                            out!("{}", serde_json::json!({
                                "file": file.display().to_string(),
                                "error": e
                            }));
                            continue;
                        },
                    };
                    let repeats = {
                        struct AlphaRepeat {
                            copied: usize,
                            count: usize,
                            example: i64,
                            hash: u64,
                            size: usize,
                        }

                        let mut repeats = Vec::<AlphaRepeat>::new();
                        let mut by_hash = HashMap::new();
                        let mut at = 0;
                        while at < alpha_file.hashes.len() {
                            let hash = alpha_file.hashes[at];
                            if alpha.classes[&hash].count < 2 || alpha_file.sizes[at] < min {
                                at += 1;
                                continue;
                            }
                            let index = *by_hash.entry(hash).or_insert_with(|| {
                                repeats.push(AlphaRepeat {
                                    copied: 0,
                                    count: 0,
                                    example: alpha_file.ids[at],
                                    hash: hash,
                                    size: alpha_file.sizes[at],
                                });
                                return repeats.len() - 1;
                            });
                            repeats[index].count += 1;
                            at += alpha_file.sizes[at];
                        }
                        for repeat in &mut repeats {
                            let original = alpha.classes[&repeat.hash].first_file == file_index;
                            repeat.copied = repeat.size * (repeat.count - original as usize);
                        }
                        repeats.retain(|r| r.copied > 0);
                        repeats.sort_by(
                            |a, b| b
                                .copied
                                .cmp(&a.copied)
                                .then(b.size.cmp(&a.size))
                                .then(a.example.cmp(&b.example)),
                        );
                        repeats
                    };
                    let copied = repeats.iter().map(|r| r.copied).sum::<usize>();
                    let share = if total == 0 {
                        0.
                    } else {
                        copied as f64 / total as f64
                    };
                    let largest_repeat = repeats.iter().map(|r| r.size).max().unwrap_or(0);
                    let within = repeats.iter().filter(|r| r.count > 1).collect::<Vec<_>>();
                    let within_share = if total == 0 {
                        0.
                    } else {
                        within.iter().map(|r| r.size * (r.count - 1)).sum::<usize>() as f64 / total as f64
                    };
                    let within_largest = within.iter().map(|r| r.size).max().unwrap_or(0);
                    let exact_share = json["copies_share"].as_f64().unwrap();
                    let exact_largest = json["largest_repeat"].as_u64().unwrap() as usize;
                    let mut over_budget = vec![];
                    if exact_share > BUDGET_SHARE {
                        over_budget.push(
                            format!(
                                "{:.1}% of nodes are verbatim copies within the module (budget {:.0}%)",
                                exact_share * 100.,
                                BUDGET_SHARE * 100.
                            ),
                        );
                    }
                    if exact_largest >= BUDGET_REPEAT {
                        over_budget.push(
                            format!(
                                "a {}-node subtree is copied verbatim within the module (budget < {})",
                                exact_largest,
                                BUDGET_REPEAT
                            ),
                        );
                    }
                    if largest_top > BUDGET_TOP {
                        over_budget.push(
                            format!("a top-level expression has {} nodes (budget {})", largest_top, BUDGET_TOP),
                        );
                    }
                    failed |= !over_budget.is_empty();
                    if d.budget.is_some() && over_budget.is_empty() {
                        continue;
                    }
                    let shown = repeats.iter().take(top).collect::<Vec<_>>();
                    let root = {
                        let config = config_near(file)?;
                        let (_, compression) = syntax_load(&config, file)?;
                        source_parse(
                            &read_document(file, compression)?,
                        ).context_with("Error parsing file", ea!(file = file.display()))?
                    };
                    let mut nodes = HashMap::new();
                    nodes_by_id(&keys, &root, &shown.iter().map(|r| r.example).collect(), &mut nodes);
                    json.insert("copies_alpha_share".to_string(), serde_json::json!((share * 1000.).round() / 1000.));
                    json.insert("largest_repeat_alpha".to_string(), largest_repeat.into());
                    json.insert(
                        "copies_alpha_within_share".to_string(),
                        serde_json::json!((within_share * 1000.).round() / 1000.),
                    );
                    json.insert("largest_repeat_alpha_within".to_string(), within_largest.into());
                    json.insert("repeats_alpha".to_string(), Value::Array(shown.iter().map(|r| {
                        let mut names = vec![];
                        strings_collect(nodes[&r.example], &mut names, 12);
                        let class = &alpha.classes[&r.hash];
                        let mut line = serde_json::json!({
                            "reference": format !("#{}", r.example),
                            "count": r.count,
                            "nodes": r.size,
                            "copied_nodes": r.copied,
                            "names": names
                        });
                        if class.first_file != file_index {
                            line["first"] =
                                Value::String(format!("{}#{}", files[class.first_file].display(), class.first_id));
                        }
                        return line;
                    }).collect()));
                    json.insert("over_budget".to_string(), over_budget.into());
                    out!("{}", Value::Object(json));
                }
                if errored || (failed && d.budget.is_some()) {
                    std::process::exit(1);
                }
                return Ok(());
            },
            Command::Context(c) => {
                let loaded = load(&mut Syntaxes::default(), &c.file.0)?;
                let (path, _) = reference_path(&loaded, &reference_resolve(&loaded, &c.reference.0)?)?;
                let mut chain = vec![];
                let target = back_locate(&loaded.syntax, &loaded.document, &Reference {
                    id: None,
                    path: path.to_vec(),
                    range: None,
                }).unwrap();
                let mut at = Some(match target.located {
                    Located::Atom(a) => a,
                    Located::Field(located) => located.atom,
                });
                while let Some(a) = at {
                    chain.push(atom_line(&loaded.syntax, &loaded.document, a));
                    at = loaded.document.document_atom(a).parent.as_ref().map(|p| p.atom);
                }
                chain.reverse();
                lines_print(&chain);
                return Ok(());
            },
            Command::Names(n) => {
                let loaded = load(&mut Syntaxes::default(), &n.file.0)?;
                let (path, _) = reference_path(&loaded, &reference_resolve(&loaded, &n.reference.0)?)?;
                let root = root_serialize(&loaded);
                let opaque = loaded.keys.element_keys_opaque(&root);
                let mut counts: Vec<(String, usize)> = {
                    let mut order = vec![];
                    let mut counts = std::collections::HashMap::<String, usize>::new();
                    let mut stack = vec![value_at(&root, &path)];
                    while let Some(v) = stack.pop() {
                        if opaque.contains(&(v as *const Value as usize)) {
                            continue;
                        }
                        match v {
                            Value::String(s) => {
                                let n = counts.entry(s.clone()).or_insert(0);
                                if *n == 0 {
                                    order.push(s.clone());
                                }
                                *n += 1;
                            },
                            Value::Object(o) => stack.extend(o.values().rev()),
                            Value::Array(a) => stack.extend(a.iter().rev()),
                            _ => { },
                        }
                    }
                    order.into_iter().map(|s| {
                        let n = counts[&s];
                        return (s, n);
                    }).collect()
                };
                counts.sort_by(|a, b| b.1.cmp(&a.1));
                lines_print(
                    &counts.into_iter().map(|(name, n)| serde_json::json!([name, n])).collect::<Vec<_>>(),
                );
                return Ok(());
            },
            Command::Defs(d) => {
                let dir = d.file.0.is_dir();
                let mut syntaxes = Syntaxes::default();
                let mut lines = vec![];
                for file in files_expand(&[d.file.clone()])? {
                    let loaded = load(&mut syntaxes, &file)?;
                    let root = loaded.document.root;
                    let mut stack = vec![root];
                    while let Some(a) = stack.pop() {
                        let a = atom_code(&loaded.syntax, &loaded.document, a);
                        let atom = loaded.document.document_atom(a);
                        let type_ = loaded.syntax.syntax_type(atom.type_);
                        if type_.annotation.is_some() && type_.transparent.is_none() {
                            continue;
                        }
                        let children = atom.fields.values().find_map(|f| match f {
                            Field::Array(children) => Some(children.clone()),
                            _ => None,
                        });
                        match children {
                            Some(children) if a == root || atom.unique_id.is_none() => {
                                stack.extend(children.into_iter().rev());
                            },
                            _ => {
                                let mut line = atom_line(&loaded.syntax, &loaded.document, a);
                                let mut size = 0;
                                let mut sizes = vec![a];
                                while let Some(s) = sizes.pop() {
                                    size += 1;
                                    for f in loaded.document.document_atom(s).fields.values() {
                                        match f {
                                            Field::Array(c) => sizes.extend(c.iter().copied()),
                                            Field::Atom(c) => sizes.push(*c),
                                            Field::Primitive(_) => { },
                                        }
                                    }
                                }
                                line["elements"] = size.into();
                                line.as_object_mut().unwrap().remove("field");
                                lines.push(if dir {
                                    file_line(&loaded, line)
                                } else {
                                    line
                                });
                            },
                        }
                    }
                }
                lines_print(&lines);
                return Ok(());
            },
            Command::Imports(i) => {
                let mut lines = vec![];
                let mut syntaxes = Syntaxes::default();
                let mut files = vec![];
                for path in &i.files {
                    if !path.0.is_dir() {
                        files.push(path.0.clone());
                        continue;
                    }
                    for file in files_expand(&[path.clone()])? {
                        if syntax_of(&mut syntaxes, &file)?.0.types.iter().any(|t| t.import.is_some()) {
                            files.push(file);
                        }
                    }
                }
                for file in files {
                    let loaded = &load(&mut syntaxes, &file)?;
                    let [
                        type_import,
                        type_import_override,
                        type_record,
                        type_entry_literal,
                        type_call,
                        type_field_literal,
                        type_literal_str,
                    ] =
                        alligatorus_types(
                            loaded,
                            "imports",
                            [
                                "import",
                                "import_override",
                                "record",
                                "record_entry_literal",
                                "call",
                                "field_literal",
                                "literal_str",
                            ],
                        )?;
                    let document = &loaded.document;
                    let serialize = |atom: AtomId| serialize_atom(&loaded.syntax, document, atom);
                    let dir = loaded.file.parent().unwrap();
                    for (index, atom) in document.atoms.iter().enumerate() {
                        fn atom_child(syntax: &Syntax, document: &Document, atom: AtomId, field: &str) -> AtomId {
                            let Some(Field::Atom(child)) = document.document_atom(atom).fields.get(field) else {
                                panic!("field `{}` is not an atom", field);
                            };
                            return atom_code(syntax, document, *child);
                        }

                        let (kind, field) = if atom.type_ == type_import {
                            ("import", "arg")
                        } else if atom.type_ == type_import_override {
                            ("import_override", "body")
                        } else {
                            continue;
                        };
                        let line = |name: Value, name_expression: Option<Value>, source: Value| {
                            let mut line = serde_json::Map::new();
                            line.insert("file".to_string(), Value::String(loaded.file.display().to_string()));
                            line.insert(
                                "reference".to_string(),
                                Value::String(
                                    back_reference(
                                        &loaded.syntax,
                                        document,
                                        &Located::Atom(index),
                                        None,
                                    ).reference_format(),
                                ),
                            );
                            line.insert("kind".to_string(), Value::String(kind.to_string()));
                            line.insert("name".to_string(), name);
                            if let Some(name_expression) = name_expression {
                                line.insert("name_expression".to_string(), name_expression);
                            }
                            line.insert("source".to_string(), source);
                            return Value::Object(line);
                        };
                        let arg = atom_child(&loaded.syntax, document, index, field);
                        if document.document_atom(arg).type_ != type_record {
                            lines.push(line(Value::Null, None, serde_json::json!({
                                "expression": serialize(arg)
                            })));
                            continue;
                        }
                        let Some(Field::Array(entries)) = document.document_atom(arg).fields.get("entries") else {
                            panic!("field `entries` is not an array");
                        };
                        for entry in entries {
                            let (name, name_expression) =
                                if document.document_atom(*entry).type_ == type_entry_literal {
                                    (Value::String(document.document_primitive(*entry, "key").to_string()), None)
                                } else {
                                    (
                                        Value::Null,
                                        Some(serialize(atom_child(&loaded.syntax, document, *entry, "key"))),
                                    )
                                };
                            let value = atom_child(&loaded.syntax, document, *entry, "value");
                            let local = (|| {
                                if document.document_atom(value).type_ != type_call {
                                    return None;
                                }
                                let func = atom_child(&loaded.syntax, document, value, "func");
                                if document.document_atom(func).type_ != type_field_literal ||
                                    document.document_primitive(func, "key") != "local" {
                                    return None;
                                }
                                let arg = atom_child(&loaded.syntax, document, value, "arg");
                                if document.document_atom(arg).type_ != type_literal_str {
                                    return None;
                                }
                                return Some(document.document_primitive(arg, "value").to_string());
                            })();
                            let source = match local {
                                Some(path) => {
                                    let mut resolved = dir.to_path_buf();
                                    for component in Path::new(&path).components() {
                                        match component {
                                            std::path::Component::ParentDir => {
                                                resolved.pop();
                                            },
                                            std::path::Component::CurDir => { },
                                            other => resolved.push(other),
                                        }
                                    }
                                    serde_json::json!({
                                        "local": path,
                                        "path": resolved.display().to_string(),
                                        "exists": resolved.is_file()
                                    })
                                },
                                None => serde_json::json!({
                                    "expression": serialize(value)
                                }),
                            };
                            lines.push(line(name, name_expression, source));
                        }
                    }
                }
                lines_print(&lines);
                return Ok(());
            },
            Command::Merge(merge) => {
                let config = config_near(&merge.path.0)?;
                let (syntax_text, compression) = syntax_load(&config, &merge.path.0)?;
                let syntax =
                    match Syntax::syntax_resolve(
                        serde_json::from_str::<SpecSyntax>(&syntax_text).unwrap(),
                        &config.theme,
                    ) {
                        Ok(s) => s,
                        Err(errors) => {
                            return Err(
                                loga::agg_err_with(
                                    "Errors in syntax",
                                    errors.0.into_iter().map(|e| loga::err(e.to_string())).collect(),
                                    ea!(path = merge.path.0.display()),
                                ),
                            );
                        },
                    };
                let keys =
                    ElementKeys::element_keys_new(
                        &syntax,
                    ).map_err(
                        |e| loga::err_with(
                            "The syntax's ids can't be read",
                            ea!(path = merge.path.0.display(), err = e),
                        ),
                    )?;
                let parse = |file: &Path| -> Result<Value, loga::Error> {
                    let text = read_document(file, compression)?;
                    return source_parse(
                        &text,
                    ).context_with(
                        "Error parsing merge input",
                        ea!(file = file.display(), path = merge.path.0.display()),
                    );
                };
                let sealed = |file: &Path| -> Result<Value, loga::Error> {
                    let mut value = parse(file)?;
                    keys.element_keys_seal(&mut value);
                    return Ok(value);
                };
                let unsealed = |value: Option<Value>| {
                    return value.map(|mut value| {
                        keys.element_keys_unseal(&mut value);
                        return value;
                    });
                };
                let base = sealed(&merge.base.0)?;
                let ours = sealed(&merge.ours.0)?;
                let theirs = sealed(&merge.theirs.0)?;
                let conflicts = match merge_documents(keys.id.as_deref(), &base, &ours, &theirs).map(|mut merged| {
                    keys.element_keys_unseal(&mut merged);
                    return merged;
                }) {
                    Ok(merged) => match match_document_strict(&syntax, &merged) {
                        Ok(_) => {
                            let bytes = encode_document(&format_document(&merged), compression)?;
                            std::fs::write(
                                &merge.ours.0,
                                bytes,
                            ).context_with("Error writing the merged file", ea!(path = merge.ours.0.display()))?;
                            return Ok(());
                        },
                        Err(e) => vec![serde_json::json!({
                            "id": null,
                            "base": unsealed(Some(base)),
                            "ours": unsealed(Some(ours)),
                            "theirs": unsealed(Some(theirs)),
                            "merged": merged,
                            "mismatch": e.mismatch_format()
                        })],
                    },
                    Err(conflicts) => conflicts.into_iter().map(|c| serde_json::json!({
                        "id": c.id,
                        "base": unsealed(c.base),
                        "ours": unsealed(c.ours),
                        "theirs": unsealed(c.theirs)
                    })).collect(),
                };
                let mut conflict_path = merge.path.0.clone().into_os_string();
                conflict_path.push(".merman-conflict.json");
                let conflict_path = PathBuf::from(conflict_path);
                std::fs::write(&conflict_path, serde_json::to_string_pretty(&serde_json::json!({
                    "conflicts": conflicts
                })).unwrap()).context_with("Error writing the conflict file", ea!(path = conflict_path.display()))?;
                eprintln!(
                    "{} merge conflicts in {}, details in {}",
                    conflicts.len(),
                    merge.path.0.display(),
                    conflict_path.display()
                );
                std::process::exit(1);
            },
        }
    })() {
        Ok(_) => (),
        Err(e) => loga::fatal(e),
    }
}

//# genemichaels-norm-skip
#[derive(Aargvark)]
struct Merge {
    base: ArgPath,
    ours: ArgPath,
    theirs: ArgPath,
    path: ArgPath,
}

//# genemichaels-norm-skip
#[derive(Aargvark)]
struct MoveArgs {
    file: ArgPath,
    from: ArgText,
    reference: ArgText,
    place: PlaceArg,
    index: Option<usize>,
    out: Option<ArgPath>,
}

#[derive(Aargvark)]
struct Names {
    file: ArgPath,
    reference: ArgText,
}

#[derive(Aargvark)]
struct New {
    file: ArgPath,
}

#[derive(Aargvark, Clone, Copy)]
enum PlaceArg {
    After,
    Before,
    Into,
}

impl PlaceArg {
    fn place(self) -> edit::Place {
        return match self {
            PlaceArg::Before => edit::Place::Before,
            PlaceArg::After => edit::Place::After,
            PlaceArg::Into => edit::Place::Into,
        };
    }
}

fn reference_at(loaded: &Loaded, path: &[Segment], range: Option<(usize, usize)>) -> (String, Option<i64>) {
    let target = back_locate(&loaded.syntax, &loaded.document, &Reference {
        id: None,
        path: path.to_vec(),
        range: range,
    }).expect("a path in the document's own JSON locates");
    let atom = match target.located {
        Located::Atom(a) => a,
        Located::Field(located) => located.atom,
    };
    let reference = back_reference_path(&loaded.syntax, &loaded.document, atom, path.to_vec(), range);
    let id = if reference.path.is_empty() && reference.range.is_none() {
        reference.id
    } else {
        None
    };
    return (reference.reference_format(), id);
}

fn reference_parse(text: &str) -> Result<Reference, loga::Error> {
    return Reference::reference_parse(text).map_err(|e| loga::err_with(e, ea!(reference = text)));
}

fn reference_path(
    loaded: &Loaded,
    reference: &Reference,
) -> Result<(Vec<Segment>, Option<(usize, usize)>), loga::Error> {
    back_locate(
        &loaded.syntax,
        &loaded.document,
        reference,
    ).context_with("Nothing is at this reference", ea!(reference = reference.reference_format()))?;
    let mut path = match reference.id {
        Some(id) => {
            let (atom, holder) = back_id_locate(&loaded.syntax, &loaded.document, id).unwrap();
            let mut path = back_atom_segments(&loaded.syntax, &loaded.document, atom);
            path.extend(holder);
            path
        },
        None => vec![],
    };
    path.extend(reference.path.iter().cloned());
    return Ok((path, reference.range));
}

fn reference_resolve(loaded: &Loaded, text: &str) -> Result<Reference, loga::Error> {
    let brackets = regex::Regex::new(r"\[(-?[0-9]*)(:(-?[0-9]*))?\]").unwrap();
    let mut text = text.to_string();
    loop {
        let Some(found) = brackets.captures_iter(&text).find(|c| {
            return c[1].starts_with('-') || c.get(3).is_some_and(|end| end.as_str().starts_with('-'));
        }) else {
            break;
        };
        let whole = found.get(0).unwrap();
        let prefix = text[..whole.start()].to_string();
        let (path, _) = reference_path(loaded, &reference_parse(&prefix)?)?;
        let mut root = root_serialize(loaded);
        let Value::Array(elements) = value_walk(&mut root, &path) else {
            return Err(
                loga::err_with("A negative index follows something that isn't an array", ea!(reference = prefix)),
            );
        };
        let len = elements.len() as i64;
        let fix = |part: &str| -> Result<String, loga::Error> {
            if !part.starts_with('-') {
                return Ok(part.to_string());
            }
            let back = part.parse::<i64>().map_err(|e| loga::err_with("Bad index", ea!(index = part, err = e)))?;
            if len + back < 0 {
                return Err(
                    loga::err_with("A negative index is before the start of the array", ea!(index = part, len = len)),
                );
            }
            return Ok((len + back).to_string());
        };
        let resolved = match found.get(2) {
            Some(_) => format!("[{}:{}]", match &found[1] {
                "" => "0".to_string(),
                begin => fix(begin)?,
            }, match &found[3] {
                "" => len.to_string(),
                end => fix(end)?,
            }),
            None => format!("[{}]", fix(&found[1])?),
        };
        text = format!("{}{}{}", prefix, resolved, &text[whole.end()..]);
    }
    return reference_parse(&text);
}

#[derive(Aargvark)]
struct Replace {
    all: Option<()>,
    file: ArgPath,
    out: Option<ArgPath>,
    pattern: ArgText,
    sexpr: Option<()>,
    template: ArgText,
    within: Option<ArgText>,
}

fn root_serialize(loaded: &Loaded) -> Value {
    return serialize_atom(&loaded.syntax, &loaded.document, loaded.document.root);
}

#[derive(Aargvark)]
struct Set {
    file: ArgPath,
    out: Option<ArgPath>,
    reference: ArgText,
    sexpr: Option<()>,
}

#[derive(Aargvark)]
struct Show {
    file: ArgPath,
}

fn syntax_of(
    syntaxes: &mut Syntaxes,
    file: &Path,
) -> Result<(Rc<Syntax>, Rc<ElementKeys>, SpecCompression), loga::Error> {
    let config = config_near(file)?;
    let (syntax_text, compression) = syntax_load(&config, file)?;
    let key = (syntax_text, serde_json::to_string(&config.theme).unwrap());
    if let Some((syntax, keys)) = syntaxes.0.get(&key) {
        return Ok((syntax.clone(), keys.clone(), compression));
    }
    let syntax = match Syntax::syntax_resolve(serde_json::from_str::<SpecSyntax>(&key.0).unwrap(), &config.theme) {
        Ok(s) => Rc::new(s),
        Err(errors) => {
            return Err(
                loga::agg_err_with(
                    "Errors in syntax",
                    errors.0.into_iter().map(|e| loga::err(e.to_string())).collect(),
                    ea!(file = file.display()),
                ),
            );
        },
    };
    let keys =
        Rc::new(
            ElementKeys::element_keys_new(
                &syntax,
            ).map_err(|e| loga::err_with("The syntax's ids can't be read", ea!(file = file.display(), err = e)))?,
        );
    syntaxes.0.insert(key, (syntax.clone(), keys.clone()));
    return Ok((syntax, keys, compression));
}

#[derive(Default)]
struct Syntaxes(HashMap<(String, String), (Rc<Syntax>, Rc<ElementKeys>)>);

#[derive(Aargvark)]
struct Tool {
    args: Option<ArgText>,
    file: ArgPath,
    name: ArgText,
    reference: ArgText,
}

#[derive(Aargvark)]
struct Tools {
    file: ArgPath,
}

/// One line per atom that matched no type of the syntax (see
/// `Document::document_unmatched`).
fn unmatched_lines(syntax: &Syntax, document: &Document) -> Vec<Value> {
    return document
        .document_unmatched(syntax)
        .into_iter()
        .map(|atom| atom_line(syntax, document, atom))
        .collect();
}

fn value_at<'a>(value: &'a Value, path: &[Segment]) -> &'a Value {
    let mut at = value;
    for segment in path {
        at = match segment {
            Segment::Key(key) => &at[key.as_str()],
            Segment::Index(index) => &at[*index],
        };
    }
    return at;
}

fn value_walk<'a>(value: &'a mut Value, path: &[Segment]) -> &'a mut Value {
    let mut at = value;
    for segment in path {
        at = match segment {
            Segment::Key(key) => &mut at[key.as_str()],
            Segment::Index(index) => &mut at[*index],
        };
    }
    return at;
}
