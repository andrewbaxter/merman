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
fn check_rejects_root_outside_syntax() {
    let dir = workspace("check_root");
    file_write(&dir, "x.atz", &json!({
        "foo": 1
    }));
    let out = run(&dir, &["check", "x.atz"], "");
    assert_eq!(out.code, 1);
    let line = &lines(&out)[0];
    assert_eq!(line["ok"], false);
    assert!(line["error"].as_str().unwrap().contains("doesn't match the syntax"));
}

#[test]
fn check_reports_each_bad_file_and_goes_on() {
    let dir = workspace("check_each");
    file_write(&dir, "a_bad.atz", &json!([1]));
    file_write(&dir, "b_good.atz", &four_binds(&mut Ids(0)));
    let out = run(&dir, &["check", "."], "");
    assert_eq!(out.code, 1);
    let found = lines(&out);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0]["ok"], false);
    assert!(found[0]["error"].is_string());
    assert_eq!(found[1]["ok"], true);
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
    let budget = run(&dir, &["dups", "m.atz", "n.atz", "--min", "5", "--budget"], "");
    assert_eq!(budget.code, 1);
    assert_eq!(lines(&budget).len(), 2);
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
fn errors_names_missing_files_and_ids() {
    let dir = workspace("errors");
    file_write(&dir, "m.atz", &four_binds(&mut Ids(0)));
    let input = json!({
        "errors":[{
            "source": "missing.atz",
            "expr": 3,
            "messages":["one"]
        }, {
            "source": "m.atz",
            "expr": 999,
            "messages":["two"]
        }, {
            "source": "m.atz",
            "expr": 1,
            "messages":["three"]
        }]
    });
    let found = json_out(&run(&dir, &["errors"], &input.to_string()));
    assert!(found[0]["locations"][0]["error"].is_string());
    assert!(found[1]["locations"][0]["error"].as_str().unwrap().contains("999"));
    assert!(found[2]["locations"][0]["context"].is_array());
    let out = run(&dir, &["errors"], &json!({
        "errors":[{
            "source": "m.atz"
        }]
    }).to_string());
    assert_ne!(out.code, 0);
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
    assert_eq!(out.code, 0, "{}", out.stderr);
    let reports = serde_json::from_str::<Value>(&out.stdout).unwrap();
    let reports = reports.as_array().unwrap();
    assert_eq!(reports.len(), 1, "{}", out.stdout);
    assert!(reports[0]["file"].as_str().unwrap().ends_with("code/a.tst"), "{}", out.stdout);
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
