mod common;

use {
    common::{
        build,
        load_document,
        load_syntax,
        render_text,
        settle,
    },
    merman_core::{
        context::Vector,
        cursor::{
            CursorLink,
            CursorLinkElement,
        },
        keys::Action,
        reference::Reference,
    },
    std::time::Instant,
};

#[test]
fn a_selected_expression_is_referenced_by_its_own_id() {
    let syntax = load_syntax(include_str!("../../syntaxes/alligatorus.json"));
    let doc = load_document(&syntax, &format!(r#"{{"v1":[{}]}}"#, sub(5, &number(6, 1.), &number(7, 2.))));
    let (mut ctx, _display, _environment) = build(syntax, doc, 2000., 800.);
    settle(&mut ctx);
    assert!(ctx.cursor_select_reference(&Reference::reference_parse("#.v1[0]").unwrap()));
    settle(&mut ctx);
    assert_eq!(ctx.cursor_reference().unwrap().reference_format(), "#5");
    assert!(ctx.cursor_select_reference(&Reference::reference_parse("#5.variant.operator_binary.base").unwrap()));
    settle(&mut ctx);
    assert_eq!(ctx.cursor_reference().unwrap().reference_format(), "#6");
}

fn annotated_module() -> String {
    let text = |s: &str| format!(r#"{{"text":{}}}"#, serde_json::to_string(s).unwrap());
    let paragraph = |inlines: &[String]| format!(r#"{{"paragraph":[{}]}}"#, inlines.join(","));
    let comment = |blocks: &[String]| format!(r#"{{"comment":[{}]}}"#, blocks.join(","));
    let blocks =
        [
            paragraph(
                &[
                    text("Plain "),
                    format!(r#"{{"emphasis":[{},{{"strong":[{}]}}]}}"#, text("em"), text("both")),
                    format!(r#"{{"strong":[{}]}}"#, text("strong")),
                    r#"{"code":"x + 1"}"#.to_string(),
                    format!(r#"{{"link":{{"target":{{"url":"https://example.com"}},"inlines":[{}]}}}}"#, text("site")),
                    r#"{"image":{"source":"a.png","alt":"A"}}"#.to_string(),
                ],
            ),
            format!(r#"{{"heading":{{"level":2,"inlines":[{}]}}}}"#, text("Heading")),
            format!(
                r#"{{"list":{{"ordered":true,"items":[[{}],[{{"list":{{"ordered":false,"items":[[{}]]}}}}]]}}}}"#,
                paragraph(&[text("one")]),
                paragraph(&[text("nested")])
            ),
            r#"{"code_block":{"language":{"some":"rust"},"text":"fn f() {}\nf()"}}"#.to_string(),
            r#"{"code_block":{"language":{"none":null},"text":"plain"}}"#.to_string(),
            paragraph(
                &[
                    format!(
                        r#"{{"link":{{"target":{{"code":{{"module":{{"some":"lib/other.atz"}},"element":5}}}},"inlines":[{}]}}}}"#,
                        text("elsewhere")
                    ),
                    format!(
                        r#"{{"link":{{"target":{{"code":{{"module":{{"none":null}},"element":3}}}},"inlines":[{}]}}}}"#,
                        text("here")
                    ),
                ],
            ),
        ];
    let attached =
        expr(
            1,
            "annotation_attached",
            &format!(
                r#"{{"annotations":[{},{{"kind":"lint","allow":["unused"],"weight":1.5,"on":true,"none":null}}],"child":{}}}"#,
                comment(&blocks),
                number(2, 1.)
            ),
        );
    let standalone_comment = expr(3, "annotation_standalone", &comment(&[paragraph(&[text("Note")])]));
    let standalone_json = expr(4, "annotation_standalone", r#"{"todo":"later"}"#);
    return format!(r#"{{"v1":[{},{},{}]}}"#, attached, standalone_comment, standalone_json);
}

#[test]
fn annotations_and_comments_match_their_types() {
    let syntax = load_syntax(include_str!("../../syntaxes/alligatorus.json"));
    let source = annotated_module();
    let document = load_document(&syntax, &source);
    let mut used = std::collections::BTreeSet::new();
    for atom in &document.atoms {
        used.insert(syntax.syntax_type(atom.type_).id.clone());
    }
    for want in [
        "annotation_attached",
        "annotation_standalone",
        "annotation_comment",
        "comment_paragraph",
        "comment_heading",
        "comment_list_ordered",
        "comment_list_unordered",
        "comment_list_item_ordered",
        "comment_list_item_unordered",
        "comment_code_block",
        "comment_code_language",
        "comment_text",
        "comment_emphasis",
        "comment_strong",
        "comment_code",
        "comment_link",
        "comment_image",
        "comment_link_target_url",
        "comment_link_target_code",
        "comment_link_module",
    ] {
        assert!(used.contains(want), "no atom of type {}", want);
    }
    assert!(document.document_unmatched(&syntax).is_empty());
    let written = merman_core::serialize::serialize_atom(&syntax, &document, document.root);
    let want: serde_json::Value = serde_json::from_str(&source).unwrap();
    assert_eq!(written, want);
    let unit = syntax.syntax_style(0).font.size * 0.6;
    let (mut ctx, display, _environment) = build(syntax, document, 2000., 800.);
    settle(&mut ctx);
    assert_eq!(
        render_text(&display, unit),
        vec![
            "// Plain *em**both*****strong**`x + 1`[site](<https://example.com>)![A](a.png)",
            "   #2  Heading",
            "   1. one",
            "   1. • nested",
            "   ```rust",
            "   fn f() {}",
            "   f()",
            "   ```",
            "   ```",
            "   plain",
            "   ```",
            "   [elsewhere](@lib/other.atz#5)[here](@#3)",
            "{kind: \"lint\", allow: [\"unused\"], weight: 1.5, on: true, none: null}",
            "1; // Note",
            "; {todo: \"later\"}",
            "; ",
        ]
    );
    let rows = display.display_test_rows();
    let brick =
        |text: &str| rows.iter().flat_map(|r| r.bricks.iter()).find(|b| b.text == text).expect("brick shown");
    let plain = brick("Plain ");
    assert!(!plain.font.bold && !plain.font.italic);
    assert!(brick("em").font.italic && !brick("em").font.bold);
    assert!(brick("both").font.italic && brick("both").font.bold, "overlays of nested atoms compose");
    assert!(brick("strong").font.bold && !brick("strong").font.italic);
    assert_eq!(brick("site").color, "#7dd4fb");
    assert_ne!(plain.color, "#7dd4fb");
    assert!(brick("Heading").font.bold);
    assert!(brick("Heading").font.size > plain.font.size);
}

#[test]
fn annotations_links_resolve_from_the_cursor() {
    let syntax = load_syntax(include_str!("../../syntaxes/alligatorus.json"));
    let document = load_document(&syntax, &annotated_module());
    let (mut ctx, _display, _environment) = build(syntax, document, 2000., 800.);
    settle(&mut ctx);
    let mut follow = |reference: &str| {
        assert!(ctx.cursor_select_reference(&Reference::reference_parse(reference).unwrap()), "{}", reference);
        settle(&mut ctx);
        return ctx.cursor_link();
    };
    let comment = "#1.variant.annotation_attached.annotations[0].comment";
    let url = Ok(CursorLink::Url("https://example.com".to_string()));
    assert_eq!(follow(&format!("{}[0].paragraph[4]", comment)), url, "on the link");
    assert_eq!(follow(&format!("{}[0].paragraph[4].link.inlines[0]", comment)), url, "on the link's text");
    assert_eq!(follow(&format!("{}[0].paragraph[4].link.target", comment)), url, "on the link's target");
    assert_eq!(
        follow(&format!("{}[5].paragraph[0].link.inlines[0]", comment)),
        Ok(CursorLink::Element(CursorLinkElement {
            element: 5,
            module: Some("lib/other.atz".to_string()),
        })),
        "a code link into another module"
    );
    assert_eq!(follow(&format!("{}[5].paragraph[1]", comment)), Ok(CursorLink::Element(CursorLinkElement {
        element: 3,
        module: None,
    })), "a code link into this module");
    let outside = Err("The cursor is not in a link".to_string());
    assert_eq!(follow(&format!("{}[0].paragraph[0]", comment)), outside, "beside a link");
    assert_eq!(follow("#2"), outside, "outside the comment");
}

#[test]
fn annotations_standalone_end_their_line() {
    let syntax = load_syntax(include_str!("../../syntaxes/alligatorus.json"));
    let note = expr(2, "annotation_standalone", r#"{"comment":[{"paragraph":[{"text":"Note"}]}]}"#);
    let source = format!(r#"{{"v1":[{},{},{}]}}"#, number(1, 1.), note, number(3, 2.));
    let document = load_document(&syntax, &source);
    let unit = syntax.syntax_style(0).font.size * 0.6;
    let (mut ctx, display, _environment) = build(syntax, document, 2000., 800.);
    settle(&mut ctx);
    assert_eq!(render_text(&display, unit), vec!["1; // Note", "; 2; "]);
}

fn bind(id: u64, name: &str, value: &str) -> String {
    return expr(id, "bind", &format!(r#"{{"name":{},"value":{}}}"#, name, value));
}

#[test]
fn brackets_mark_tuples_records_and_sequences() {
    assert_eq!(render_module(&expr(0, "tuple", &format!(r#"[{},{}]"#, number(1, 1.), number(2, 2.)))), "(1, 2)");
    assert_eq!(
        render_module(&expr(0, "record", &format!(r#"[{{"key":{},"value":{}}}]"#, string(1, "x"), number(2, 1.)))),
        "{x: 1}"
    );
    assert_eq!(render_module(&expr(0, "seq", &format!(r#"[{},{}]"#, number(1, 1.), number(2, 2.)))), "[ 1; 2; ]");
    assert_eq!(render_module(&expr(0, "stage", &scope_use(1, &string(2, "x")))), "#x");
}

fn call(id: u64, func: &str, arg: &str) -> String {
    return expr(id, "call", &format!(r#"{{"func":{},"arg":{}}}"#, func, arg));
}

#[test]
fn calls_are_juxtaposed() {
    let f = |id: u64| scope_use(id, &string(id + 1, "f"));
    let x = |id: u64| scope_use(id, &string(id + 1, "x"));
    assert_eq!(render_module(&call(0, &f(1), &x(3))), "f x");
    assert_eq!(render_module(&sub(0, &call(1, &f(2), &x(4)), &number(6, 1.))), "f x - 1");
    assert_eq!(render_module(&call(0, &f(1), &sub(3, &number(4, 1.), &number(5, 2.)))), "f (1 - 2)");
    assert_eq!(render_module(&call(0, &f(1), &call(3, &f(4), &x(6)))), "f (f x)");
    assert_eq!(render_module(&call(0, &call(1, &f(2), &x(4)), &x(6))), "(f x) x");
}

fn expr(id: u64, variant: &str, body: &str) -> String {
    return format!(r#"{{"id":{},"variant":{{"{}":{}}}}}"#, id, variant, body);
}

fn first_difference(got: &serde_json::Value, want: &serde_json::Value, path: &str, out: &mut Vec<String>) -> bool {
    match (got, want) {
        (serde_json::Value::Object(a), serde_json::Value::Object(b)) => {
            for (k, v) in b {
                let Some(av) = a.get(k) else {
                    out.push(format!("{}/{} missing from output", path, k));
                    continue;
                };
                first_difference(av, v, &format!("{}/{}", path, k), out);
            }
            for k in a.keys() {
                if !b.contains_key(k) {
                    out.push(format!("{}/{} unexpected in output", path, k));
                }
            }
            return true;
        },
        (serde_json::Value::Array(a), serde_json::Value::Array(b)) => {
            if a.len() != b.len() {
                out.push(format!("{} length {} but wanted {}", path, a.len(), b.len()));
                return false;
            }
            for (i, (av, bv)) in a.iter().zip(b.iter()).enumerate() {
                first_difference(av, bv, &format!("{}/{}", path, i), out);
            }
            return true;
        },
        _ => {
            if got != want {
                out.push(format!("{} is {} but wanted {}", path, got, want));
                return false;
            }
            return true;
        },
    }
}

#[test]
fn identifiers_are_bare_only_when_unambiguous() {
    assert_eq!(render_module(&bind(0, &string(1, "x"), &number(2, 1.))), "x := 1");
    assert_eq!(render_module(&bind(0, &string(1, "a b"), &number(2, 1.))), "expr \"a b\" := 1");
    assert_eq!(render_module(&scope_use(0, &string(1, "x"))), "x");
    assert_eq!(render_module(&scope_use(0, &string(1, ""))), "expr \"\"");
    assert_eq!(render_module(&scope_use(0, &scope_use(1, &string(2, "k")))), "expr k");
    assert_eq!(render_module(&scope_use(0, &sub(1, &number(2, 1.), &number(3, 2.)))), "expr (1 - 2)");
}

#[test]
fn ids_round_trip() {
    let syntax = load_syntax(include_str!("../../syntaxes/alligatorus.json"));
    let source = include_str!("data/synth-midi-sine.at");
    let document = load_document(&syntax, source);
    let written = merman_core::serialize::serialize_atom(&syntax, &document, document.root);
    let want: serde_json::Value = serde_json::from_str(source).unwrap();
    let mut diffs = vec![];
    first_difference(&written, &want, "", &mut diffs);
    for d in diffs.iter().take(8) {
        println!("{}", d);
    }
    assert!(diffs.is_empty(), "{} differences, first shown above", diffs.len());
}

#[test]
fn lays_out_synth_module() {
    let syntax = load_syntax(include_str!("../../syntaxes/alligatorus.json"));
    let doc = load_document(&syntax, include_str!("data/synth-midi-sine.at"));
    let unit = syntax.syntax_style(0).font.size * 0.6;
    let edge_chars = 100.;
    let pad = syntax.spec_root.pad.converse_start + syntax.spec_root.pad.converse_end;
    let (mut ctx, display, _environment) = build(syntax, doc, edge_chars * unit + pad, 800.);
    settle(&mut ctx);
    let rows = render_text(&display, unit);
    let mut over = 0;
    for (i, line) in rows.iter().enumerate() {
        // Wrapped lines may hang half a character over (nearest-index split).
        if line.trim_end().chars().count() as f64 > edge_chars + 1. {
            over += 1;
        }
        if i < 40 {
            println!("{}", line);
        }
    }
    println!("rows: {}, over edge: {}", rows.len(), over);
    assert!(rows.len() > 50);
    assert_eq!(over, 0, "{} rows exceed the edge", over);
}

#[test]
fn new_files_start_as_an_empty_module() {
    let syntax = load_syntax(include_str!("../../syntaxes/alligatorus.json"));
    let empty = merman_core::serialize::serialize_empty(&syntax);
    assert_eq!(empty, serde_json::json!({
        "v1":[]
    }));
    let document = load_document(&syntax, &empty.to_string());
    assert_eq!(merman_core::serialize::serialize_atom(&syntax, &document, document.root), empty);
}

fn number(id: u64, n: f64) -> String {
    return expr(id, "literal", &format!(r#"{{"number":{}}}"#, n));
}

#[test]
fn parentheses_follow_associativity() {
    // Left associative: (1 - 2) - 3 needs no parentheses, 1 - (2 - 3) does.
    let left = sub(0, &sub(1, &number(2, 1.), &number(3, 2.)), &number(4, 3.));
    assert_eq!(render_module(&left), "1 - 2 - 3");
    let right = sub(0, &number(1, 1.), &sub(2, &number(3, 2.), &number(4, 3.)));
    assert_eq!(render_module(&right), "1 - (2 - 3)");
}

fn profile(name: &str, source: &str) {
    println!("\n--- {} ({} bytes)", name, source.len());
    let syntax = load_syntax(include_str!("../../syntaxes/alligatorus.json"));
    let document = load_document(&syntax, source);
    let start = Instant::now();
    let (mut ctx, display, _environment) = build(syntax, document.clone(), 1200., 800.);
    let build = start.elapsed();
    let lay = Instant::now();
    settle(&mut ctx);
    let lay = lay.elapsed();
    println!("atoms {} | context_new {:?} | settle {:?}", document.atoms.len(), build, lay);
    println!(
        "visuals {} | bricks {} | courses {} | wall transverse {:.0} vs 800 viewport",
        ctx.visuals.len(),
        ctx.bricks.iter().filter(|b| b.alive).count(),
        ctx.wall.children.len(),
        ctx.courses.last().map(|c| c.transverse_start).unwrap_or(0.)
    );
    let mut worst = std::time::Duration::ZERO;
    let mut total = std::time::Duration::ZERO;
    let mut dives = 0;
    loop {
        let press = Instant::now();
        let handled = ctx.key_action(Action::Enter);
        if handled {
            ctx.input_flush();
        }
        settle(&mut ctx);
        let press = press.elapsed();
        if !handled {
            break;
        }
        total += press;
        worst = worst.max(press);
        dives += 1;
        assert!(dives < 1000, "diving never bottomed out");
    }
    println!("enter x{} to the deepest leaf: total {:?} | worst {:?}", dives, total, worst);
    let rows = display.display_test_rows();
    let mut worst = std::time::Duration::ZERO;
    for row in [rows.len() - 1, 0, rows.len() / 2] {
        let row = &rows[row];
        let hover = Instant::now();
        ctx.mouse_moved(Vector::new(row.bricks[0].converse + 1., row.transverse + 1.));
        settle(&mut ctx);
        worst = worst.max(hover.elapsed());
    }
    println!("hover across the wall ({} rows): worst {:?}", rows.len(), worst);
}

#[test]
#[ignore]
fn profile_large_document() {
    let source = include_str!("data/synth-midi-sine.at");
    profile("synth-midi-sine", source);
    profile("x4", &repeated(source, 4));
    profile("x16", &repeated(source, 16));
}

fn render_module(expr: &str) -> String {
    let syntax = load_syntax(include_str!("../../syntaxes/alligatorus.json"));
    let doc = load_document(&syntax, &format!(r#"{{"v1":[{}]}}"#, expr));
    let (mut ctx, display, _environment) = build(syntax, doc, 2000., 800.);
    settle(&mut ctx);
    let rows = display.display_test_rows();
    assert_eq!(rows.len(), 1);
    let text = rows[0].bricks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().concat();
    return text.strip_suffix("; ").unwrap_or(&text).to_string();
}

fn repeated(source: &str, times: usize) -> String {
    let mut value: serde_json::Value = serde_json::from_str(source).unwrap();
    let exprs = value["v1"].as_array().unwrap().clone();
    let mut grown = vec![];
    for _ in 0 .. times {
        grown.extend(exprs.iter().cloned());
    }
    value["v1"] = serde_json::Value::Array(grown);
    return serde_json::to_string(&value).unwrap();
}

fn scope_use(id: u64, key: &str) -> String {
    return expr(id, "scope_use", key);
}

fn string(id: u64, s: &str) -> String {
    return expr(id, "literal", &format!(r#"{{"str":{}}}"#, serde_json::to_string(s).unwrap()));
}

fn sub(id: u64, base: &str, reference: &str) -> String {
    return expr(id, "operator_binary", &format!(r#"{{"op":"sub","base":{},"reference":{}}}"#, base, reference));
}

#[test]
fn text_overlays_follow_atoms_into_and_out_of_windows() {
    let syntax = load_syntax(include_str!("../../syntaxes/alligatorus.json"));
    let document = load_document(&syntax, &annotated_module());
    let strong_type = syntax.groups["comment_strong"][0];
    let emphasis_type = syntax.groups["comment_emphasis"][0];
    let nested_strong = (0 .. document.atoms.len()).find(|a| {
        let atom = &document.atoms[*a];
        return atom.type_ == strong_type &&
            atom.parent.as_ref().is_some_and(|p| document.atoms[p.atom].type_ == emphasis_type);
    }).expect("strong inside emphasis");
    let (mut ctx, display, _environment) = build(syntax, document, 2000., 800.);
    settle(&mut ctx);
    let both = |display: &merman_core::display::DisplayTest| {
        let rows = display.display_test_rows();
        let brick = rows.iter().flat_map(|r| r.bricks.iter()).find(|b| b.text == "both").expect("brick shown");
        return (brick.font.bold, brick.font.italic);
    };
    assert_eq!(both(&display), (true, true));
    ctx.window_exact(nested_strong);
    settle(&mut ctx);
    assert_eq!(both(&display), (true, false), "the emphasis is outside the window");
    ctx.window_clear();
    settle(&mut ctx);
    assert_eq!(both(&display), (true, true), "the window's atom is back inside the emphasis");
}
