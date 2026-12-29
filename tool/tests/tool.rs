use {
    merman_core::spec::SpecCompression,
    merman_files::compress::{
        encode_document,
        format_document,
    },
    serde_json::{
        Value,
        json,
    },
    std::{
        io::Write,
        path::{
            Path,
            PathBuf,
        },
        process::{
            Command,
            Stdio,
        },
    },
};

#[test]
fn annotations_are_transparent_to_patterns() {
    let dir = workspace("annotations_patterns");
    let mut ids = Ids(0);
    let plain = {
        let f = ids.name("f");
        let x = ids.name("x");
        ids.call(f, x)
    };
    let commented = {
        let f = ids.name("f");
        let y = ids.name("y");
        let call = ids.call(f, y);
        ids.attached(vec![comment("about the call")], call)
    };
    let sequence = {
        let a = ids.name("a");
        let note = ids.standalone(comment("between"));
        let b = ids.name("b");
        ids.seq(vec![a, note, b])
    };
    let module = json!({
        "v1":[ids.bind("p", plain), ids.bind("q", commented), ids.bind("s", sequence)]
    });
    file_write(&dir, "m.atz", &module);
    let bind_of_call = r#"{"variant": {"bind": {"value": {"variant": {"call": {"$hole": "c"}}}}}}"#;
    let found = json_out(&run(&dir, &["find", "m.atz", bind_of_call], ""));
    assert_eq!(found.as_array().unwrap().len(), 2, "{}", found);
    let pair = r#"{"variant": {"seq": [{"$hole": "a"}, {"$hole": "b"}]}}"#;
    assert_eq!(json_out(&run(&dir, &["find", "m.atz", pair], "")).as_array().unwrap().len(), 1);
    for pattern in [bind_of_call, pair] {
        let out = run(&dir, &["replace", "m.atz", pattern, r#"{"$hole": "a"}"#, "--all"], "");
        assert_ne!(out.code, 0, "{}", pattern);
        assert!(out.stderr.contains("annotations"), "{}", out.stderr);
        assert_eq!(show(&dir, "m.atz"), module);
    }
    let out =
        run(
            &dir,
            &[
                "replace",
                "m.atz",
                r#"{"id": {"$hole": "i"}, "variant": {"call": {"func": {"$hole": "f"}, "arg": {"$hole": "a"}}}}"#,
                r#"{"id": {"$hole": "i"}, "variant": {"call": {"func": {"$hole": "a"}, "arg": {"$hole": "f"}}}}"#,
                "--all",
            ],
            "",
        );
    assert_eq!(out.code, 0, "{}", out.stderr);
    let edited = show(&dir, "m.atz");
    let kept = &edited["v1"][1]["variant"]["bind"]["value"];
    assert_eq!(kept["id"], module["v1"][1]["variant"]["bind"]["value"]["id"]);
    assert_eq!(kept["variant"]["annotation_attached"]["annotations"], json!([comment("about the call")]));
    assert_eq!(
        kept["variant"]["annotation_attached"]["child"]["variant"]["call"]["func"]["variant"]["scope_use"]["variant"]["literal"]["str"],
        "y"
    );
    file_write(&dir, "m.atz", &module);
    let out =
        run(
            &dir,
            &[
                "delete-matching",
                "m.atz",
                r#"{"variant": {"call": {"arg": {"variant": {"scope_use": {"variant": {"literal": {"str": "y"}}}}}}}}"#,
            ],
            "",
        );
    assert_ne!(out.code, 0, "the wrapper of the match is a bind value, not an array element");
    let out =
        run(
            &dir,
            &["delete-matching", "m.atz", r#"{"variant": {"scope_use": {"variant": {"literal": {"str": "b"}}}}}"#],
            "",
        );
    assert_eq!(out.code, 0, "{}", out.stderr);
    let mut commented_b = module.clone();
    let seq = commented_b["v1"][2]["variant"]["bind"]["value"]["variant"]["seq"].as_array_mut().unwrap();
    seq[2] = ids.attached(vec![comment("the b")], seq[2].clone());
    file_write(&dir, "m.atz", &commented_b);
    let out =
        run(
            &dir,
            &["delete-matching", "m.atz", r#"{"variant": {"scope_use": {"variant": {"literal": {"str": "b"}}}}}"#],
            "",
        );
    assert_eq!(out.code, 0, "{}", out.stderr);
    let seq = show(&dir, "m.atz")["v1"][2]["variant"]["bind"]["value"]["variant"]["seq"].clone();
    assert_eq!(seq.as_array().unwrap().len(), 2, "{}", seq);
    assert!(!seq.to_string().contains("the b"), "{}", seq);
}

#[test]
fn annotations_payloads_are_opaque() {
    let dir = workspace("annotations_opaque");
    let mut ids = Ids(0);
    let payload = json!({
        "id": 900,
        "variant": {
            "call": {
                "func": {
                    "id": 901,
                    "variant": {
                        "scope_use": {
                            "id": 902,
                            "variant": {
                                "literal": {
                                    "str": "x"
                                }
                            }
                        }
                    }
                },
                "arg":[1, {
                    "id": 1
                }]
            }
        }
    });
    let own = ids.str("target");
    let own_id = own["id"].as_i64().unwrap();
    let child = ids.str("code");
    let annotated = ids.attached(vec![payload.clone(), comment_link(None, own_id)], child);
    let loose = ids.standalone(json!({
        "id": 3,
        "note": "loose"
    }));
    let module = json!({
        "v1":[ids.bind("t", own), annotated, loose]
    });
    file_write(&dir, "m.atz", &module);
    let checked = run(&dir, &["check", "m.atz"], "");
    assert_eq!((checked.code, checked.stdout.as_str()), (0, ""), "{}", checked.stdout);
    let found = json_out(&run(&dir, &["find", "m.atz", r#"{"variant": {"call": {"$hole": "c"}}}"#], ""));
    assert_eq!(found, json!([]));
    let found = json_out(&run(&dir, &["find", "m.atz", r#"{"note": {"$hole": "n"}}"#], ""));
    assert_eq!(found, json!([]));
    assert_ne!(run(&dir, &["get", "m.atz", "#900"], "").code, 0);
    let names = json_out(&run(&dir, &["names", "m.atz", "."], ""));
    assert!(!names.to_string().contains("loose"), "{}", names);
    let annotated_id = module["v1"][1]["id"].as_i64().unwrap();
    let out = run(&dir, &["copy", "m.atz", &format!("#{}", annotated_id), ".v1", "into"], "");
    assert_eq!(out.code, 0, "{}", out.stderr);
    let copied = show(&dir, "m.atz");
    for at in [1, 3] {
        let annotations = &copied["v1"][at]["variant"]["annotation_attached"]["annotations"];
        assert_eq!(annotations[0], payload, "payload ids aren't renumbered");
        assert_eq!(annotations[1], comment_link(None, own_id), "link elements aren't renumbered");
    }
    assert_ne!(copied["v1"][3]["id"], copied["v1"][1]["id"]);
    let checked = run(&dir, &["check", "m.atz"], "");
    assert_eq!((checked.code, checked.stdout.as_str()), (0, ""), "{}", checked.stdout);
    let mut changed = module.clone();
    changed["v1"][1]["variant"]["annotation_attached"]["annotations"][0]["id"] = json!(950);
    file_write(&dir, "a.atz", &module);
    file_write(&dir, "b.atz", &changed);
    let changes = json_out(&run(&dir, &["diff", "a.atz", "b.atz"], ""));
    let changes = changes.as_array().unwrap();
    assert!(!changes.is_empty(), "a payload's `id` is content, not an element id");
    let payload_reference = format!("#{}.variant.annotation_attached.annotations[0]", annotated_id);
    for change in changes {
        for side in ["a", "b"] {
            if let Some(at) = change.get(side) {
                assert_eq!(at, &json!(payload_reference), "{:?}", changes);
            }
        }
    }
}

#[test]
fn annotations_seen_through_by_defs_names_imports_extract() {
    let dir = workspace("annotations_through");
    let mut ids = Ids(0);
    let note = ids.standalone(comment("module note"));
    let value = ids.str("v");
    let bind = ids.bind("f", value);
    let bind_id = bind["id"].as_i64().unwrap();
    let wrapped = ids.attached(vec![comment("about f")], bind);
    let mut import = import_local(&mut ids, "x.atz");
    let entry = &mut import["variant"]["import"]["variant"]["record"][0]["value"];
    *entry = ids.attached(vec![comment("the source")], entry.clone());
    let imported = ids.bind("o", import);
    file_write(&dir, "m.atz", &json!({
        "v1":[note, wrapped, imported]
    }));
    let defs = json_out(&run(&dir, &["defs", "m.atz"], ""));
    let defs = defs.as_array().unwrap();
    assert_eq!(defs.len(), 2, "{:?}", defs);
    assert_eq!(defs[0]["reference"], format!("#{}", bind_id));
    assert_eq!(defs[0]["type"], "bind_literal");
    let names = json_out(&run(&dir, &["names", "m.atz", "."], ""));
    assert!(names.to_string().contains("\"f\""), "{}", names);
    assert!(!names.to_string().contains("about f"), "{}", names);
    let imports = json_out(&run(&dir, &["imports", "m.atz"], ""));
    assert_eq!(imports[0]["source"]["local"], "x.atz", "{}", imports);
    let mut ids = Ids(100);
    let first = {
        let k = ids.str("k");
        ids.tuple(vec![k])
    };
    let first_id = first["id"].as_i64().unwrap();
    let second = {
        let k = ids.str("k");
        let tuple = ids.tuple(vec![k]);
        ids.attached(vec![comment("same tuple")], tuple)
    };
    file_write(&dir, "e.atz", &json!({
        "v1":[ids.bind("a", first), ids.bind("b", second)]
    }));
    let out = run(&dir, &["extract", "e.atz", &format!("#{}", first_id), "t", "--all"], "");
    assert_eq!(out.code, 0, "{}", out.stderr);
    let extracted = show(&dir, "e.atz");
    assert_eq!(extracted["v1"].as_array().unwrap().len(), 3, "{}", extracted);
    let kept = &extracted["v1"][2]["variant"]["bind"]["value"]["variant"]["annotation_attached"];
    assert_eq!(kept["annotations"], json!([comment("same tuple")]), "{}", extracted);
    assert_eq!(kept["child"]["variant"]["scope_use"]["variant"]["literal"]["str"], "t", "{}", extracted);
    let wrapper_id = extracted["v1"][2]["variant"]["bind"]["value"]["id"].as_i64().unwrap();
    let out =
        run(
            &dir,
            &["extract", "e.atz", &format!("#{}.variant.annotation_attached.annotations[0]", wrapper_id), "c"],
            "",
        );
    assert_ne!(out.code, 0);
    assert!(out.stderr.contains("annotation"), "{}", out.stderr);
}

#[test]
fn check_rejects_root_outside_syntax() {
    let dir = workspace("check_root");
    file_write(&dir, "x.atz", &json!({
        "foo": 1
    }));
    let out = run(&dir, &["check", "x.atz"], "");
    assert_eq!(out.code, 1);
    let line = &lines(&out)[0];
    assert!(line["error"].as_str().unwrap().contains("doesn't match the syntax"));
}

#[test]
fn check_reports_dangling_links() {
    let dir = workspace("check_links");
    let mut ids = Ids(500);
    let other = ids.str("o");
    let other_id = other["id"].as_i64().unwrap();
    file_write(&dir, "other.atz", &json!({
        "v1":[other]
    }));
    let mut ids = Ids(0);
    let own = ids.str("own");
    let own_id = own["id"].as_i64().unwrap();
    let links = ids.standalone(json!({
        "comment":[{
            "paragraph":[
                comment_link(None, own_id)["comment"][0]["paragraph"][0].clone(),
                comment_link(None, 999)["comment"][0]["paragraph"][0].clone(),
                comment_link(Some("other.atz"), other_id)["comment"][0]["paragraph"][0].clone(),
                comment_link(Some("other.atz"), 998)["comment"][0]["paragraph"][0].clone(),
                comment_link(Some("gone.atz"), 1)["comment"][0]["paragraph"][0].clone(),
            ]
        }]
    }));
    let links_id = links["id"].as_i64().unwrap();
    file_write(&dir, "m.atz", &json!({
        "v1":[own, links]
    }));
    let out = run(&dir, &["check", "m.atz"], "");
    assert_eq!(out.code, 1, "{}", out.stdout);
    let line = &lines(&out)[0];
    let dangling = line["dangling_links"].as_array().unwrap();
    assert_eq!(dangling.len(), 3, "{}", line);
    assert_eq!(
        dangling.iter().map(|d| (d["module"].clone(), d["element"].clone())).collect::<Vec<_>>(),
        vec![(Value::Null, json!("999")), (json!("other.atz"), json!("998")), (json!("gone.atz"), json!("1"))]
    );
    for d in dangling {
        assert!(d["reference"].as_str().unwrap().starts_with(&format!("#{}.", links_id)), "{}", d);
        assert!(d["error"].is_string());
    }
    let out = run(&dir, &["check", "other.atz"], "");
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.stdout, "");
}

#[test]
fn check_reports_each_bad_file_and_goes_on() {
    let dir = workspace("check_each");
    file_write(&dir, "a_bad.atz", &json!([1]));
    file_write(&dir, "b_good.atz", &four_binds(&mut Ids(0)));
    let out = run(&dir, &["check", "."], "");
    assert_eq!(out.code, 1);
    let found = lines(&out);
    assert_eq!(found.len(), 1);
    assert!(found[0]["file"].as_str().unwrap().ends_with("a_bad.atz"));
    assert!(found[0]["error"].is_string());
}

fn comment(text: &str) -> Value {
    return json!({
        "comment":[{
            "paragraph":[{
                "text": text
            }]
        }]
    });
}

fn comment_link(module: Option<&str>, element: i64) -> Value {
    return json!({
        "comment":[{
            "paragraph":[{
                "link": {
                    "target": {
                        "code": {
                            "module": match module {
                                Some(module) => json !({
                                    "some": module
                                }),
                                None => json !({
                                    "none": null
                                }),
                            },
                            "element": element
                        }
                    },
                    "inlines":[{
                        "text": "see"
                    }]
                }
            }]
        }]
    });
}

#[test]
fn defs_dir_names_each_file() {
    let dir = workspace("defs_dir");
    std::fs::create_dir_all(dir.join("code")).unwrap();
    file_write(&dir, "code/a.tst", &json!({
        "items":[tst_item(1, "x", vec![])]
    }));
    file_write(&dir, "code/b.tst", &json!({
        "items":[tst_item(1, "y", vec![]), tst_item(2, "z", vec![])]
    }));
    let found = json_out(&run(&dir, &["defs", "code"], ""));
    let found = found.as_array().unwrap();
    assert_eq!(found.len(), 3, "{:?}", found);
    assert!(found[0]["file"].as_str().unwrap().ends_with("code/a.tst"));
    assert!(found[2]["file"].as_str().unwrap().ends_with("code/b.tst"));
    let single = json_out(&run(&dir, &["defs", "code/a.tst"], ""));
    assert!(single[0].get("file").is_none(), "{:?}", single);
}

#[test]
fn diff_expect_same_ignores_ids() {
    let dir = workspace("diff_same");
    let module = four_binds(&mut Ids(0));
    let mut renumbered = module.clone();
    ids_shift(&mut renumbered, "id", 100);
    file_write(&dir, "a.atz", &module);
    file_write(&dir, "b.atz", &renumbered);
    let out = run(&dir, &["diff", "a.atz", "b.atz", "--expect-same"], "");
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.stdout.trim(), "[]");
}

#[test]
fn diff_moved_and_modified_is_moved() {
    let dir = workspace("diff_moved");
    let mut ids = Ids(0);
    let moving_a = {
        let one = ids.str("one");
        let two = ids.str("two");
        ids.tuple(vec![one, two])
    };
    let mut moving_b = moving_a.clone();
    moving_b["variant"]["tuple"][1]["variant"]["literal"]["str"] = json!("three");
    let first = |ids: &mut Ids, element: Option<Value>| {
        let value = ids.str("keep");
        return ids.tuple([vec![value], element.into_iter().collect()].concat());
    };
    let a = {
        let f = first(&mut ids, Some(moving_a));
        let g = first(&mut ids, None);
        json!({
            "v1":[ids.bind("f", f), ids.bind("g", g)]
        })
    };
    let mut b = a.clone();
    b["v1"][0]["variant"]["bind"]["value"]["variant"]["tuple"].as_array_mut().unwrap().pop();
    b["v1"][1]["variant"]["bind"]["value"]["variant"]["tuple"].as_array_mut().unwrap().push(moving_b.clone());
    file_write(&dir, "a.atz", &a);
    file_write(&dir, "b.atz", &b);
    let changes = json_out(&run(&dir, &["diff", "a.atz", "b.atz"], ""));
    let changes = changes.as_array().unwrap();
    let id = moving_b["id"].as_i64().unwrap();
    assert_eq!(changes[0]["change"], "moved");
    assert_eq!(changes[0]["a"], format!("#{}", id));
    assert_eq!(changes[0]["b"], format!("#{}", id));
    assert_eq!(changes[1]["change"], "changed");
    assert_eq!(changes.len(), 2, "{:?}", changes);
    assert!(!changes.iter().any(|c| c["change"] == "removed" || c["change"] == "added"));
}

#[test]
fn dups_alpha_sees_renamed_copies() {
    let dir = workspace("dups_alpha");
    let mut ids = Ids(0);
    let f = function(&mut ids, "f", "a", "x");
    let k = function(&mut ids, "k", "b", "x");
    let free = function(&mut ids, "m", "c", "y");
    file_write(&dir, "m.atz", &json!({
        "v1":[f, k, free]
    }));
    let found = lines(&run(&dir, &["dups", "m.atz", "--min", "5"], ""));
    let line = &found[0];
    assert_eq!(line["largest_repeat"], 5, "{}", line);
    assert_eq!(line["largest_repeat_alpha"], 16, "{}", line);
    assert_eq!(line["repeats_alpha"][0]["count"], 2);
    let cross = function(&mut ids, "n", "d", "x");
    file_write(&dir, "n.atz", &json!({
        "v1":[cross]
    }));
    let found = lines(&run(&dir, &["dups", "m.atz", "n.atz", "--min", "5"], ""));
    assert_eq!(found[1]["copies_alpha_share"], 1.0, "{}", found[1]);
    assert!(found[1]["repeats_alpha"][0]["first"].as_str().unwrap().contains("m.atz#"));
    assert_eq!(found[1]["copies_alpha_within_share"], 0.0, "{}", found[1]);
    assert!(found[0]["copies_alpha_within_share"].as_f64().unwrap() > 0.15, "{}", found[0]);
    let budget = run(&dir, &["dups", "m.atz", "n.atz", "--min", "5", "--budget"], "");
    assert_eq!((budget.code, budget.stdout.as_str()), (0, ""), "{}", budget.stdout);
    let mut verbatim = Ids(100);
    let copies = (0 .. 3).map(|_| function(&mut verbatim, "f", "a", "x")).collect::<Vec<_>>();
    file_write(&dir, "v.atz", &json!({
        "v1": copies
    }));
    let budget = run(&dir, &["dups", "v.atz", "--min", "5", "--budget"], "");
    assert_eq!(budget.code, 1, "{}", budget.stdout);
    assert!(budget.stdout.contains("verbatim copies within the module"), "{}", budget.stdout);
}

#[test]
fn dups_import_is_one_reference() {
    let dir = workspace("dups_import");
    let mut ids = Ids(0);
    let mut binds = vec![];
    for (name, path) in [("a", "x.atz"), ("b", "x.atz"), ("c", "y.atz")] {
        let import = import_local(&mut ids, path);
        binds.push(ids.bind(name, import));
    }
    file_write(&dir, "m.atz", &json!({
        "v1": binds
    }));
    let found = lines(&run(&dir, &["dups", "m.atz", "--min", "1"], ""));
    let line = &found[0];
    assert_eq!(line["nodes"], 9, "{}", line);
    assert_eq!(line["largest_repeat"], 1, "{}", line);
    assert_eq!(line["repeats"][0]["count"], 2, "{}", line);
    assert_eq!(line["largest_repeat_alpha"], 3, "{}", line);
    assert_eq!(line["repeats_alpha"][0]["count"], 2, "{}", line);
}

#[test]
fn dups_reports_each_bad_file_and_goes_on() {
    let dir = workspace("dups_each");
    file_write(&dir, "a_bad.atz", &json!([1]));
    file_write(&dir, "b_good.atz", &four_binds(&mut Ids(0)));
    let out = run(&dir, &["dups", "."], "");
    assert_eq!(out.code, 1);
    let found = lines(&out);
    assert_eq!(found.len(), 2);
    assert!(found[0]["error"].is_string());
    assert_eq!(found[1]["nodes"], 12);
}

#[test]
fn dups_strips_annotations() {
    let dir = workspace("dups_annotations");
    let mut ids = Ids(0);
    let f = function(&mut ids, "f", "a", "x");
    let mut k = function(&mut ids, "k", "b", "x");
    let free = function(&mut ids, "m", "c", "y");
    let plain = json!({
        "v1":[f.clone(), k.clone(), free.clone()]
    });
    {
        let seq = k["variant"]["bind"]["value"]["variant"]["seq"].as_array_mut().unwrap();
        let value = seq[0]["variant"]["bind"]["value"].clone();
        seq[0]["variant"]["bind"]["value"] = ids.attached(vec![comment("calls g")], value);
        seq.insert(1, ids.standalone(comment("then h")));
    }
    file_write(&dir, "plain.atz", &plain);
    file_write(&dir, "m.atz", &json!({
        "v1":[f, k, free]
    }));
    let baseline = &lines(&run(&dir, &["dups", "plain.atz", "--min", "5"], ""))[0];
    let line = &lines(&run(&dir, &["dups", "m.atz", "--min", "5"], ""))[0];
    assert_eq!(line["nodes"], baseline["nodes"], "{}", line);
    assert_eq!(line["largest_repeat_alpha"], 16, "{}", line);
    assert_eq!(line["repeats_alpha"][0]["count"], 2, "{}", line);
    let long = "a comment long enough to be a repeat many times over if comments counted";
    let mut ids = Ids(0);
    let notes = vec![ids.standalone(comment(long)), ids.standalone(comment(long)), ids.str("x")];
    file_write(&dir, "notes.atz", &json!({
        "v1": notes
    }));
    let line = &lines(&run(&dir, &["dups", "notes.atz", "--min", "1"], ""))[0];
    assert_eq!(line["nodes"], 1, "{}", line);
    assert_eq!(line["top_level"], 1, "{}", line);
    assert_eq!(line["repeats"], json!([]), "{}", line);
    assert_eq!(line["repeats_alpha"], json!([]), "{}", line);
}

fn file_write(dir: &Path, name: &str, value: &Value) -> PathBuf {
    let path = dir.join(name);
    let compression = if name.ends_with(".atz") {
        SpecCompression::Zstd
    } else {
        SpecCompression::None
    };
    std::fs::write(&path, encode_document(&format_document(value), compression).unwrap()).unwrap();
    return path;
}

#[test]
fn find_dir_names_each_file() {
    let dir = workspace("find_dir");
    std::fs::create_dir_all(dir.join("code/sub")).unwrap();
    file_write(&dir, "code/a.tst", &json!({
        "items":[tst_item(1, "x", vec![])]
    }));
    file_write(&dir, "code/sub/b.tst", &json!({
        "items":[tst_item(1, "x", vec![]), tst_item(2, "y", vec![])]
    }));
    let found = json_out(&run(&dir, &["find", "code", r#"{"name": "x"}"#, "--depth", "0"], ""));
    let files =
        found.as_array().unwrap().iter().map(|l| l["file"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(files.len(), 2, "{}", found);
    assert!(files[0].ends_with("code/a.tst"), "{}", found);
    assert!(files[1].ends_with("code/sub/b.tst"), "{}", found);
    let out = run(&dir, &["find", "code", r#"{"name": "x"}"#, "--within", "#1"], "");
    assert_ne!(out.code, 0);
    assert!(out.stderr.contains("directory"), "{}", out.stderr);
}

#[test]
fn find_template_prints_bound_holes() {
    let dir = workspace("find_template");
    file_write(&dir, "a.tst", &json!({
        "items":[tst_item(1, "x", vec![tst_item(2, "y", vec![]), tst_item(3, "z", vec![])])]
    }));
    let found =
        json_out(
            &run(
                &dir,
                &[
                    "find",
                    "a.tst",
                    r#"{"name": {"$hole": "n"}, "items": []}"#,
                    "--template",
                    r#"["leaf", {"$hole": "n"}]"#,
                ],
                "",
            ),
        );
    let values = found.as_array().unwrap().iter().map(|l| l["value"].clone()).collect::<Vec<_>>();
    assert_eq!(values, vec![json!(["leaf", "y"]), json!(["leaf", "z"])], "{}", found);
    let out = run(&dir, &["find", "a.tst", r#"{"name": "y"}"#, "--template", r#"{"$hole": "missing"}"#], "");
    assert_ne!(out.code, 0);
    assert!(out.stderr.contains("missing"), "{}", out.stderr);
}

fn four_binds(ids: &mut Ids) -> Value {
    let mut binds = vec![];
    for name in ["a", "b", "c", "d"] {
        let value = ids.str(name);
        binds.push(ids.bind(name, value));
    }
    return json!({
        "v1": binds
    });
}

#[test]
fn fresh_ids_never_reuse_removed_ones() {
    let dir = workspace("fresh_ids");
    file_write(&dir, "a.atz", &four_binds(&mut Ids(0)));
    let out = run(&dir, &["set", "a.atz", "#11", "--sexpr"], "(call g x)");
    assert_eq!(out.code, 0, "{}", out.stderr);
    let moved = serde_json::from_str::<Value>(&out.stdout).unwrap();
    let id = moved["references"][0].as_str().unwrap().trim_start_matches('#').parse::<i64>().unwrap();
    assert!(id > 12, "{}", out.stdout);
    let out = run(&dir, &["get", "a.atz", "#11", "--sexpr"], "");
    assert_ne!(out.code, 0, "{}", out.stdout);
}

fn function(ids: &mut Ids, name: &str, local: &str, free: &str) -> Value {
    let inner = {
        let g = ids.name("g");
        let x = ids.name(free);
        let call = ids.call(g, x);
        ids.bind(local, call)
    };
    let outer = {
        let h = ids.name("h");
        let use_ = ids.name(local);
        let args = ids.tuple(vec![use_]);
        ids.call(h, args)
    };
    let body = ids.seq(vec![inner, outer]);
    return ids.bind(name, body);
}

#[test]
fn id_key_comes_from_the_syntax() {
    let dir = workspace("id_key");
    let tree = |base: i64| json!({
        "items":[
            tst_item(base + 1, "x", vec![tst_item(base + 2, "y", vec![]), tst_item(base + 3, "z", vec![])]),
            tst_item(base + 4, "x", vec![tst_item(base + 5, "y", vec![]), tst_item(base + 6, "z", vec![])]),
        ]
    });
    file_write(&dir, "a.tst", &tree(0));
    file_write(&dir, "b.tst", &tree(100));
    let out = run(&dir, &["diff", "a.tst", "b.tst", "--expect-same"], "");
    assert_eq!(out.code, 0, "{} {}", out.stdout, out.stderr);
    let dups = lines(&run(&dir, &["dups", "a.tst", "--min", "2"], ""));
    assert_eq!(dups[0]["nodes"], 6);
    assert_eq!(dups[0]["repeats"][0]["count"], 2);
    assert_eq!(dups[0]["repeats"][0]["nodes"], 3);
    let found =
        json_out(
            &run(&dir, &["find", "a.tst", r#"{"items": [{"$hole": "p"}, {"$hole": "p"}]}"#, "--depth", "0"], ""),
        );
    assert_eq!(found.as_array().unwrap().len(), 1, "{}", found);
}

struct Ids(i64);

impl Ids {
    fn attached(&mut self, annotations: Vec<Value>, child: Value) -> Value {
        return json!({
            "id": self.next(),
            "variant": {
                "annotation_attached": {
                    "annotations": annotations,
                    "child": child
                }
            }
        });
    }

    fn bind(&mut self, name: &str, value: Value) -> Value {
        return json!({
            "id": self.next(),
            "variant": {
                "bind": {
                    "name": self.str(name),
                    "value": value
                }
            }
        });
    }

    fn call(&mut self, func: Value, arg: Value) -> Value {
        return json!({
            "id": self.next(),
            "variant": {
                "call": {
                    "func": func,
                    "arg": arg
                }
            }
        });
    }

    fn name(&mut self, name: &str) -> Value {
        return json!({
            "id": self.next(),
            "variant": {
                "scope_use": self.str(name)
            }
        });
    }

    fn next(&mut self) -> i64 {
        self.0 += 1;
        return self.0;
    }

    fn seq(&mut self, elements: Vec<Value>) -> Value {
        return json!({
            "id": self.next(),
            "variant": {
                "seq": elements
            }
        });
    }

    fn standalone(&mut self, annotation: Value) -> Value {
        return json!({
            "id": self.next(),
            "variant": {
                "annotation_standalone": annotation
            }
        });
    }

    fn str(&mut self, text: &str) -> Value {
        return json!({
            "id": self.next(),
            "variant": {
                "literal": {
                    "str": text
                }
            }
        });
    }

    fn tuple(&mut self, elements: Vec<Value>) -> Value {
        return json!({
            "id": self.next(),
            "variant": {
                "tuple": elements
            }
        });
    }
}

fn ids_shift(value: &mut Value, key: &str, by: i64) {
    match value {
        Value::Object(o) => {
            for (k, v) in o.iter_mut() {
                if k == key {
                    *v = json!(v.as_i64().unwrap() + by);
                } else {
                    ids_shift(v, key, by);
                }
            }
        },
        Value::Array(a) => {
            for v in a {
                ids_shift(v, key, by);
            }
        },
        _ => { },
    }
}

fn import_local(ids: &mut Ids, path: &str) -> Value {
    let lib = ids.name("lib");
    let key = ids.str("local");
    let func = json!({
        "id": ids.next(),
        "variant": {
            "field": {
                "base": lib,
                "key": key
            }
        }
    });
    let path = ids.str(path);
    let local = ids.call(func, path);
    let entry_key = ids.str("other");
    return json!({
        "id": ids.next(),
        "variant": {
            "import": {
                "id": ids.next(),
                "variant": {
                    "record":[{
                        "key": entry_key,
                        "value": local
                    }]
                }
            }
        }
    });
}

#[test]
fn imports_defined_for_every_shape() {
    let dir = workspace("imports_shapes");
    let mut ids = Ids(0);
    let local = {
        let lib = ids.name("lib");
        let key = ids.str("local");
        let func = json!({
            "id": ids.next(),
            "variant": {
                "field": {
                    "base": lib,
                    "key": key
                }
            }
        });
        let path = ids.str("../missing/other.atz");
        ids.call(func, path)
    };
    let entry_key = ids.str("other");
    let record = json!({
        "id": ids.next(),
        "variant": {
            "record":[{
                "key": entry_key,
                "value": local
            }]
        }
    });
    let import_record = json!({
        "id": ids.next(),
        "variant": {
            "import": record
        }
    });
    let bound = ids.name("bound");
    let import_name = json!({
        "id": ids.next(),
        "variant": {
            "import": bound
        }
    });
    file_write(&dir, "m.atz", &json!({
        "v1":[import_record, import_name]
    }));
    let found = json_out(&run(&dir, &["imports", "m.atz"], ""));
    let found = found.as_array().unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(found[0]["name"], "other");
    assert_eq!(found[0]["source"]["exists"], false);
    let expected = dir.canonicalize().unwrap().parent().unwrap().join("missing/other.atz");
    assert_eq!(found[0]["source"]["path"], expected.display().to_string());
    assert_eq!(found[1]["name"], Value::Null);
    assert_eq!(found[1]["source"]["expression"]["variant"]["scope_use"]["variant"]["literal"]["str"], "bound");
}

#[test]
fn imports_dir_walks_module_files() {
    let dir = workspace("imports_dir");
    std::fs::create_dir_all(dir.join("code")).unwrap();
    let mut ids = Ids(0);
    let import = import_local(&mut ids, "x.atz");
    file_write(&dir, "code/m.atz", &json!({
        "v1":[import]
    }));
    file_write(&dir, "code/data.tst", &json!({
        "items":[]
    }));
    let found = json_out(&run(&dir, &["imports", "code"], ""));
    assert_eq!(found.as_array().unwrap().len(), 1, "{}", found);
    assert!(found[0]["file"].as_str().unwrap().ends_with("m.atz"));
    let out = run(&dir, &["imports", "code/data.tst"], "");
    assert_ne!(out.code, 0);
    assert!(out.stderr.contains("data.tst"), "{}", out.stderr);
}

#[test]
fn imports_is_alligatorus_only() {
    let dir = workspace("imports_only");
    file_write(&dir, "a.tst", &json!({
        "items":[]
    }));
    let out = run(&dir, &["imports", "a.tst"], "");
    assert_ne!(out.code, 0);
    assert!(out.stderr.contains("alligatorus-only"), "{}", out.stderr);
}

fn json_out(run: &Run) -> Value {
    assert_eq!(run.code, 0, "{}", run.stderr);
    return serde_json::from_str(&run.stdout).unwrap();
}

fn lines(run: &Run) -> Vec<Value> {
    return run.stdout.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
}

#[test]
fn merge_seals_annotation_payloads() {
    let dir = workspace("merge_payloads");
    let mut ids = Ids(0);
    let child = ids.str("x");
    let annotated = ids.attached(vec![json!({
        "id": 1,
        "note": "base"
    })], child);
    let base = json!({
        "v1":[annotated]
    });
    let mut ours = base.clone();
    ours["v1"][0]["variant"]["annotation_attached"]["child"]["variant"]["literal"]["str"] = json!("y");
    let mut theirs = base.clone();
    theirs["v1"][0]["variant"]["annotation_attached"]["annotations"][0]["note"] = json!("theirs");
    file_write(&dir, "base.atz", &base);
    file_write(&dir, "ours.atz", &ours);
    file_write(&dir, "theirs.atz", &theirs);
    let out = run(&dir, &["merge", "base.atz", "ours.atz", "theirs.atz", "m.atz"], "");
    assert_eq!(out.code, 0, "{}", out.stderr);
    let merged = show(&dir, "ours.atz");
    let attached = &merged["v1"][0]["variant"]["annotation_attached"];
    assert_eq!(attached["annotations"][0], json!({
        "id": 1,
        "note": "theirs"
    }));
    assert_eq!(attached["child"]["variant"]["literal"]["str"], "y");
}

#[test]
fn move_into_itself_fails() {
    let dir = workspace("move_self");
    let mut ids = Ids(0);
    let inner = ids.str("x");
    let tuple = ids.tuple(vec![inner]);
    file_write(&dir, "m.atz", &json!({
        "v1":[ids.bind("a", tuple)]
    }));
    let out = run(&dir, &["move", "m.atz", ".v1[0]", ".v1[0].variant.bind.value.variant.tuple", "into"], "");
    assert_ne!(out.code, 0);
}

#[test]
fn move_positional_lands_where_the_id_form_does() {
    let dir = workspace("move");
    let module = four_binds(&mut Ids(0));
    let ids = module["v1"].as_array().unwrap().iter().map(|b| b["id"].as_i64().unwrap()).collect::<Vec<_>>();
    file_write(&dir, "p.atz", &module);
    file_write(&dir, "i.atz", &module);
    assert_eq!(run(&dir, &["move", "p.atz", ".v1[0]", ".v1[2]", "after"], "").code, 0);
    let (from, to) = (format!("#{}", ids[0]), format!("#{}", ids[2]));
    assert_eq!(run(&dir, &["move", "i.atz", &from, &to, "after"], "").code, 0);
    assert_eq!(names(&show(&dir, "p.atz")), ["b", "c", "a", "d"]);
    assert_eq!(names(&show(&dir, "i.atz")), ["b", "c", "a", "d"]);
    assert_eq!(run(&dir, &["move", "p.atz", ".v1[3]", ".v1[0]", "before"], "").code, 0);
    assert_eq!(names(&show(&dir, "p.atz")), ["d", "b", "c", "a"]);
    assert_eq!(run(&dir, &["move", "p.atz", ".v1[0]", ".v1", "into", "--index", "2"], "").code, 0);
    assert_eq!(names(&show(&dir, "p.atz")), ["b", "d", "c", "a"]);
}

fn names(module: &Value) -> Vec<String> {
    return module["v1"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["variant"]["bind"]["name"]["variant"]["literal"]["str"].as_str().unwrap().to_string())
        .collect();
}

#[test]
fn new_writes_an_empty_module_once() {
    let dir = workspace("new_module");
    let out = run(&dir, &["new", "a.atz"], "");
    assert_eq!((out.code, out.stdout.as_str()), (0, ""), "{}", out.stderr);
    assert_eq!(show(&dir, "a.atz"), json!({
        "v1":[]
    }));
    let out = run(&dir, &["insert", "a.atz", "#.v1", "into", "--sexpr"], "(bind_literal a \"b\")");
    assert_eq!(out.code, 0, "{}", out.stderr);
    let out = run(&dir, &["new", "a.atz"], "");
    assert_ne!(out.code, 0);
    assert!(out.stderr.contains("The file exists"), "{}", out.stderr);
}

#[test]
fn references_take_negative_indexes() {
    let dir = workspace("negative_index");
    file_write(&dir, "a.atz", &four_binds(&mut Ids(0)));
    assert_eq!(run(&dir, &["get", "a.atz", "#.v1[-1]", "--sexpr"], "").stdout, "(bind_literal d \"d\")\n");
    assert_eq!(
        run(&dir, &["get", "a.atz", "#.v1[-2:]", "--sexpr"], "").stdout,
        "[(bind_literal c \"c\") (bind_literal d \"d\")]\n"
    );
    let out = run(&dir, &["get", "a.atz", "#.v1[-5]", "--sexpr"], "");
    assert_ne!(out.code, 0);
    assert!(out.stderr.contains("before the start"), "{}", out.stderr);
}

#[test]
fn replace_dir_edits_matching_files_only() {
    let dir = workspace("replace_dir");
    std::fs::create_dir_all(dir.join("code")).unwrap();
    file_write(&dir, "code/a.tst", &json!({
        "items":[tst_item(1, "x", vec![tst_item(2, "y", vec![])])]
    }));
    file_write(&dir, "code/b.tst", &json!({
        "items":[tst_item(1, "z", vec![])]
    }));
    let out =
        run(
            &dir,
            &[
                "replace",
                "code",
                r#"{"ident": {"$hole": "i"}, "name": "y", "items": []}"#,
                r#"{"ident": {"$hole": "i"}, "name": "q", "items": []}"#,
            ],
            "",
        );
    assert_eq!((out.code, out.stdout.as_str()), (0, ""), "{}", out.stderr);
    assert_eq!(show(&dir, "code/a.tst")["items"][0]["items"][0]["name"], "q");
    assert_eq!(show(&dir, "code/b.tst")["items"][0]["name"], "z");
    let out = run(&dir, &["replace", "code", r#"{"name": "nowhere"}"#, r#"{"name": "else"}"#], "");
    assert_ne!(out.code, 0);
    assert!(out.stderr.contains("any file"), "{}", out.stderr);
    let out = run(&dir, &["delete-matching", "code", r#"{"name": "q", "items": []}"#], "");
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(show(&dir, "code/a.tst")["items"][0]["items"].as_array().unwrap().len(), 0);
}

struct Run {
    code: i32,
    stderr: String,
    stdout: String,
}

fn run(dir: &Path, args: &[&str], stdin: &str) -> Run {
    let mut child =
        Command::new(env!("CARGO_BIN_EXE_merman-tool"))
            .current_dir(dir)
            .env("MERMAN_CONFIG", dir.join("merman.json"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    return Run {
        code: output.status.code().unwrap(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    };
}

#[test]
fn set_takes_json_exponents_with_leading_zeros() {
    let dir = workspace("set_exponent");
    let mut ids = Ids(0);
    let module = four_binds(&mut ids);
    file_write(&dir, "m.atz", &module);
    let target = module["v1"][0]["variant"]["bind"]["value"]["id"].as_i64().unwrap().to_string();
    for number in ["1e-09", "2.5E+07", "3e0"] {
        let out =
            run(
                &dir,
                &["set", "m.atz", &format!("#{}", target)],
                &format!(r#"{{"id": {}, "variant": {{"literal": {{"number": {}}}}}}}"#, target, number),
            );
        assert_eq!(out.code, 0, "{}: {}", number, out.stderr);
        assert_eq!(
            show(&dir, "m.atz")["v1"][0]["variant"]["bind"]["value"]["variant"]["literal"]["number"].as_f64(),
            number.parse::<f64>().ok()
        );
    }
}

#[test]
fn sexpr_find_binds_holes_and_fills_templates() {
    let dir = workspace("sexpr_find");
    let mut ids = Ids(0);
    let module = json!({
        "v1":[function(&mut ids, "f", "y", "x")]
    });
    file_write(&dir, "a.atz", &module);
    let out = run(&dir, &["find", "a.atz", "(call $func $arg)", "--sexpr", "--template", "$func"], "");
    assert_eq!(out.code, 0, "{}", out.stderr);
    let lines = out.stdout.lines().map(|l| l.split_once(' ').unwrap().1).collect::<Vec<_>>();
    assert_eq!(lines, vec!["g", "h"], "{}", out.stdout);
    let out = run(&dir, &["find", "a.atz", "(call g $arg)", "--sexpr", "--template", "(tuple [$arg])"], "");
    assert_eq!(out.stdout.lines().map(|l| l.split_once(' ').unwrap().1).collect::<Vec<_>>(), vec!["(tuple [x])"]);
}

#[test]
fn sexpr_get_writes_bare_atoms_and_ids() {
    let dir = workspace("sexpr_get");
    file_write(&dir, "a.atz", &four_binds(&mut Ids(0)));
    let out = run(&dir, &["get", "a.atz", "#.v1[1]", "--sexpr"], "");
    assert_eq!(out.stdout, "(bind_literal b \"b\")\n", "{}", out.stderr);
    let out = run(&dir, &["get", "a.atz", "#.v1[1]", "--sexpr", "--ids"], "");
    assert_eq!(out.stdout, "(bind_literal@5/6 b \"b\"@4)\n", "{}", out.stderr);
    let out = run(&dir, &["get", "a.atz", "#.v1[0:2]", "--sexpr"], "");
    assert_eq!(out.stdout, "[(bind_literal a \"a\") (bind_literal b \"b\")]\n", "{}", out.stderr);
}

#[test]
fn sexpr_insert_takes_a_list_of_elements() {
    let dir = workspace("sexpr_insert_many");
    file_write(&dir, "a.atz", &four_binds(&mut Ids(0)));
    let out =
        run(
            &dir,
            &["insert", "a.atz", "#.v1[0]", "after", "--sexpr"],
            "[(bind_literal p \"1\") (bind_literal q \"2\")]",
        );
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(
        run(&dir, &["get", "a.atz", "#.v1[0:4]", "--sexpr"], "").stdout,
        "[(bind_literal a \"a\") (bind_literal p \"1\") (bind_literal q \"2\") (bind_literal b \"b\")]\n"
    );
    let check = run(&dir, &["check", "a.atz"], "");
    assert_eq!((check.code, check.stdout.as_str()), (0, ""));
}

#[test]
fn sexpr_patterns_match_atoms_of_their_type() {
    let dir = workspace("sexpr_atom_matches");
    file_write(&dir, "a.atz", &four_binds(&mut Ids(0)));
    let out = run(&dir, &["find", "a.atz", "(literal_str $s)", "--sexpr"], "");
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(out.stdout.lines().count(), 4, "{}", out.stdout);
    let out = run(&dir, &["find", "a.atz", "\"b\"", "--sexpr"], "");
    assert_ne!(out.code, 0, "a bare string at the top level is also a comment or JSON string");
    let out = run(&dir, &["find", "a.atz", "(literal_str \"b\")", "--sexpr"], "");
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(out.stdout.lines().map(|l| l.split_once(' ').unwrap().1).collect::<Vec<_>>(), vec!["\"b\""]);
    let out = run(&dir, &["replace", "a.atz", "(literal_str \"b\")", "(literal_str \"q\")", "--sexpr"], "");
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(run(&dir, &["get", "a.atz", "#.v1[1]", "--sexpr"], "").stdout, "(bind_literal b \"q\")\n");
}

#[test]
fn sexpr_read_errors_name_the_place() {
    let dir = workspace("sexpr_errors");
    file_write(&dir, "a.atz", &four_binds(&mut Ids(0)));
    for (
        text,
        message,
    ) in [
        ("(bind_literal z\n  (call g x)", "never closed"),
        ("(bind_literal z (call g))", "`call` has 2 fields (func, arg), not 1"),
        ("(bind_literal z $hole)", "Hole `$hole` is in a value"),
        ("(bind_literal z (nope))", "no type `nope`"),
        ("(bind_literal z \"a\"@1/2)", "has 1 ids, not 2"),
    ] {
        let out = run(&dir, &["set", "a.atz", "#.v1[0]", "--sexpr"], text);
        assert_ne!(out.code, 0, "{}", text);
        assert!(out.stderr.contains(message), "{}: {}", text, out.stderr);
    }
    let out = run(&dir, &["set", "a.atz", "#.v1[0]", "--sexpr"], "(bind_literal z\n  (call g x)");
    assert!(out.stderr.contains("line = 1") && out.stderr.contains("column = 1"), "{}", out.stderr);
}

#[test]
fn sexpr_replace_keeps_ids_of_unchanged_nodes() {
    let dir = workspace("sexpr_replace_ids");
    file_write(&dir, "a.atz", &four_binds(&mut Ids(0)));
    let out = run(&dir, &["replace", "a.atz", "(bind_literal b $v)", "(bind_literal b (call g $v))", "--sexpr"], "");
    assert_eq!((out.code, out.stdout.as_str()), (0, ""), "{}", out.stderr);
    let now = run(&dir, &["get", "a.atz", "#.v1[1]", "--sexpr", "--ids"], "").stdout;
    assert!(now.starts_with("(bind_literal@5/6 b (call@"), "{}", now);
    assert!(now.ends_with(" \"b\"@4))\n"), "{}", now);
}

#[test]
fn sexpr_rest_holes_bind_and_splice_array_runs() {
    let dir = workspace("sexpr_rest");
    let mut ids = Ids(0);
    let module = json!({
        "v1":[function(&mut ids, "f", "y", "x")]
    });
    file_write(&dir, "a.atz", &module);
    let out =
        run(&dir, &["find", "a.atz", "(seq [$first $$rest])", "--sexpr", "--template", "(tuple [$$rest])"], "");
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(
        out.stdout.lines().map(|l| l.split_once(' ').unwrap().1).collect::<Vec<_>>(),
        vec!["(tuple [(call h (tuple [y]))])"]
    );
    let out = run(&dir, &["replace", "a.atz", "(seq [$first $$rest])", "(seq [$$rest $first])", "--sexpr"], "");
    assert_eq!(out.code, 0, "{}", out.stderr);
    let now = run(&dir, &["get", "a.atz", "#.v1[0]", "--sexpr"], "").stdout;
    assert!(now.contains("(seq [(call h (tuple [y])) (bind_literal y (call g x))])"), "{}", now);
    let out = run(&dir, &["find", "a.atz", "(seq [$$front $last])", "--sexpr", "--template", "$last"], "");
    assert_eq!(
        out.stdout.lines().map(|l| l.split_once(' ').unwrap().1).collect::<Vec<_>>(),
        vec!["(bind_literal y (call g x))"]
    );
    let out = run(&dir, &["find", "a.atz", "(seq [$$a $$b])", "--sexpr"], "");
    assert_ne!(out.code, 0);
    assert!(out.stderr.contains("more than one"), "{}", out.stderr);
}

#[test]
fn sexpr_set_keeps_written_ids_and_assigns_absent_ones() {
    let dir = workspace("sexpr_set");
    let module = four_binds(&mut Ids(0));
    file_write(&dir, "a.atz", &module);
    let written = run(&dir, &["get", "a.atz", "#.", "--sexpr", "--ids"], "").stdout;
    let out = run(&dir, &["set", "a.atz", "#.", "--sexpr"], &written);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(show(&dir, "a.atz"), module);
    let out = run(&dir, &["insert", "a.atz", "#.v1[3]", "after", "--sexpr"], "(bind_literal e (call g x))");
    assert_eq!(out.code, 0, "{}", out.stderr);
    let check = run(&dir, &["check", "a.atz"], "");
    assert_eq!((check.code, check.stdout.as_str()), (0, ""), "{}", check.stdout);
    let out = run(&dir, &["set", "a.atz", "#5", "--sexpr"], "(bind_literal b \"changed\")");
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(out.stdout, "", "{}", out.stdout);
    let kept = run(&dir, &["get", "a.atz", "#5", "--sexpr", "--ids"], "").stdout;
    assert!(kept.starts_with("(bind_literal@5/6 b \"changed\"@"), "{}", kept);
    let out = run(&dir, &["set", "a.atz", "#8", "--sexpr"], "(call g x)");
    assert_eq!(out.code, 0, "{}", out.stderr);
    let moved = serde_json::from_str::<Value>(&out.stdout).unwrap();
    assert_ne!(moved["references"][0], json!("#8"), "{}", out.stdout);
    let out =
        run(&dir, &["set", "a.atz", moved["references"][0].as_str().unwrap(), "--sexpr"], "(bind_literal c \"c\")");
    assert_eq!(out.code, 0, "{}", out.stderr);
    let fresh = run(&dir, &["get", "a.atz", "#.v1[4]", "--sexpr", "--ids"], "").stdout;
    assert!(!fresh.contains("-1"), "{}", fresh);
    let mut expected = module.clone();
    expected["v1"].as_array_mut().unwrap().truncate(4);
    expected["v1"][1]["variant"]["bind"]["value"]["variant"]["literal"]["str"] = json!("changed");
    let mut now = show(&dir, "a.atz");
    now["v1"].as_array_mut().unwrap().truncate(4);
    assert_ne!(now["v1"][1]["variant"]["bind"]["value"]["id"], json!(4));
    expected["v1"][1]["variant"]["bind"]["value"]["id"] = now["v1"][1]["variant"]["bind"]["value"]["id"].clone();
    expected["v1"][2] = now["v1"][2].clone();
    assert_eq!(now, expected);
}

fn show(dir: &Path, file: &str) -> Value {
    return json_out(&run(dir, &["show", file], ""));
}

fn tst_item(ident: i64, name: &str, items: Vec<Value>) -> Value {
    return json!({
        "ident": ident,
        "name": name,
        "items": items
    });
}

fn workspace(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("merman-tool-tests").join(name);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    std::fs::create_dir_all(&dir).unwrap();
    let syntaxes = Path::new(env!("CARGO_MANIFEST_DIR")).join("../syntaxes");
    std::fs::write(dir.join("tst.json"), serde_json::to_string(&json!({
        "root": {
            "back": {
                "fixed_record":[{
                    "key": "items",
                    "value": {
                        "array": {
                            "id": "items",
                            "element": "item"
                        }
                    }
                }]
            },
            "front":[{
                "array": {
                    "field": "items"
                }
            }]
        },
        "types":[{
            "id": "item",
            "back": {
                "fixed_record":[{
                    "key": "ident",
                    "value": {
                        "id": {
                            "unique": true
                        }
                    }
                }, {
                    "key": "name",
                    "value": {
                        "string": {
                            "id": "name"
                        }
                    }
                }, {
                    "key": "items",
                    "value": {
                        "array": {
                            "id": "items",
                            "element": "item"
                        }
                    }
                }]
            },
            "front":[{
                "primitive": {
                    "field": "name"
                }
            }, {
                "array": {
                    "field": "items"
                }
            }]
        }]
    })).unwrap()).unwrap();
    let mut config =
        serde_json::from_str::<Value>(
            &std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../merman.json")).unwrap(),
        ).unwrap();
    config["extensions"] = json!({
        "atz": syntaxes.join("alligatorus.json"),
        "tst": dir.join("tst.json")
    });
    std::fs::write(dir.join("merman.json"), serde_json::to_string(&config).unwrap()).unwrap();
    return dir;
}

#[test]
fn write_refuses_root_outside_syntax() {
    let dir = workspace("write_root");
    let module = four_binds(&mut Ids(0));
    file_write(&dir, "m.atz", &module);
    let out = run(&dir, &["set", "m.atz", "."], r#"{"foo": 1}"#);
    assert_ne!(out.code, 0);
    assert!(out.stderr.contains("doesn't match the syntax"), "{}", out.stderr);
    assert_eq!(names(&show(&dir, "m.atz")), ["a", "b", "c", "d"]);
}
