use {
    crate::{
        Loaded,
        Syntaxes,
        alligatorus_types,
        load,
        pattern::{
            Node,
            node,
            pattern_match,
            pattern_validate,
            strip_ids,
        },
        reference_at,
        reference_parse,
        reference_path,
        root_serialize,
        unmatched_lines,
        value_walk,
    },
    loga::ea,
    merman_core::{
        back::back_atom_segments,
        matcher::match_document_strict,
        reference::Segment,
    },
    serde::Deserialize,
    serde_json::Value,
    std::{
        collections::{
            HashMap,
            HashSet,
        },
        path::PathBuf,
    },
};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Op {
    Copy(OpCopy),
    Delete(OpDelete),
    DeleteMatching(OpDeleteMatching),
    Extract(OpExtract),
    Insert(OpInsert),
    Move(OpMove),
    Replace(OpReplace),
    Set(OpSet),
}

pub fn op_apply(loaded: &mut Loaded, op: &Op) -> Result<Value, loga::Error> {
    struct Region {
        fresh: bool,
        path: Vec<Segment>,
        slice: Option<(usize, usize)>,
    }

    fn matches_find(
        loaded: &Loaded,
        root: &Value,
        pattern: &Value,
        within: &Option<String>,
        all: bool,
    ) -> Result<Vec<(Vec<Segment>, HashMap<String, Value>)>, loga::Error> {
        fn matches_collect(
            id_key: Option<&str>,
            pattern: &Value,
            value: &Value,
            path: &mut Vec<Segment>,
            out: &mut Vec<(Vec<Segment>, HashMap<String, Value>)>,
        ) {
            let mut bindings = HashMap::new();
            if pattern_match(id_key, pattern, value, false, &mut bindings) {
                out.push((path.clone(), bindings));
                return;
            }
            match value {
                Value::Object(o) => {
                    for (k, v) in o {
                        path.push(Segment::Key(k.clone()));
                        matches_collect(id_key, pattern, v, path, out);
                        path.pop();
                    }
                },
                Value::Array(a) => {
                    for (i, v) in a.iter().enumerate() {
                        path.push(Segment::Index(i));
                        matches_collect(id_key, pattern, v, path, out);
                        path.pop();
                    }
                },
                _ => { },
            }
        }

        pattern_validate(pattern, false)?;
        let mut path = match within {
            Some(w) => reference_path(loaded, &reference_parse(w)?)?.0,
            None => vec![],
        };
        let mut at = root;
        for segment in &path {
            at = match segment {
                Segment::Key(k) => &at[k.as_str()],
                Segment::Index(i) => &at[*i],
            };
        }
        let mut out = vec![];
        matches_collect(loaded.id_key.as_deref(), pattern, at, &mut path, &mut out);
        if out.is_empty() {
            return Err(loga::err_with("The pattern matches nothing", ea!(pattern = pattern)));
        }
        if out.len() > 1 && !all {
            let references =
                out.iter().map(|(p, _)| reference_at(loaded, p, None).0).collect::<Vec<_>>().join(", ");
            return Err(
                loga::err_with(
                    "The pattern matches more than once; pass `all` to edit every match",
                    ea!(count = out.len(), matches = references),
                ),
            );
        }
        return Ok(out);
    }

    fn place_resolve(
        loaded: &Loaded,
        root: &Value,
        reference: &str,
        place: Place,
        index: Option<usize>,
    ) -> Result<(Vec<Segment>, usize), loga::Error> {
        let (mut path, range) = reference_path(loaded, &reference_parse(reference)?)?;
        if range.is_some() {
            return Err(loga::err_with("Insertion references can't have a slice", ea!(reference = reference)));
        }
        match place {
            Place::Into => {
                let mut at = root;
                for segment in &path {
                    at = match segment {
                        Segment::Key(k) => &at[k.as_str()],
                        Segment::Index(i) => &at[*i],
                    };
                }
                let Value::Array(elements) = at else {
                    return Err(
                        loga::err_with(
                            "`into` needs a reference to an array (e.g. `#12.variant.seq`)",
                            ea!(reference = reference),
                        ),
                    );
                };
                let at = index.unwrap_or(elements.len());
                if at > elements.len() {
                    return Err(loga::err_with("The index is past the end of the array", ea!(index = at)));
                }
                return Ok((path, at));
            },
            Place::Before | Place::After => {
                let Some(Segment::Index(i)) = path.pop() else {
                    return Err(
                        loga::err_with(
                            "`before`/`after` need a reference to an array element",
                            ea!(reference = reference),
                        ),
                    );
                };
                return Ok((path, if place == Place::After {
                    i + 1
                } else {
                    i
                }));
            },
        }
    }

    fn array_at<'a>(root: &'a mut Value, path: &[Segment]) -> &'a mut Vec<Value> {
        let Value::Array(elements) = value_walk(root, path) else {
            unreachable!();
        };
        return elements;
    }

    let mut root = root_serialize(loaded);
    let mut regions = vec![];
    let mut report = serde_json::Map::new();
    match op {
        Op::Set(set) => {
            let (path, range) = reference_path(loaded, &reference_parse(&set.reference)?)?;
            let at = value_walk(&mut root, &path);
            let mut slice = None;
            match range {
                None => *at = set.value.clone(),
                Some((begin, end)) => match (at, &set.value) {
                    (Value::Array(elements), Value::Array(new)) => {
                        let end = end.min(elements.len());
                        let begin = begin.min(end);
                        slice = Some((begin, new.len()));
                        elements.splice(begin .. end, new.iter().cloned());
                    },
                    (Value::String(text), Value::String(new)) => {
                        let end = end.min(text.chars().count());
                        let begin = begin.min(end);
                        let byte = |i: usize| text.char_indices().nth(i).map(|(b, _)| b).unwrap_or(text.len());
                        text.replace_range(byte(begin) .. byte(end), new);
                    },
                    (at, new) => {
                        return Err(
                            loga::err_with(
                                "A slice can only be replaced by an array in an array or a string in a string",
                                ea!(at = at, new = new),
                            ),
                        );
                    },
                },
            }
            regions.push(Region {
                path: path,
                slice: slice,
                fresh: false,
            });
        },
        Op::Delete(delete) => {
            let (mut path, range) = reference_path(loaded, &reference_parse(&delete.reference)?)?;
            if let Some((begin, end)) = range {
                match value_walk(&mut root, &path) {
                    Value::Array(elements) => {
                        let end = end.min(elements.len());
                        elements.drain(begin.min(end) .. end);
                    },
                    Value::String(text) => {
                        let end = end.min(text.chars().count());
                        let begin = begin.min(end);
                        let byte = |i: usize| text.char_indices().nth(i).map(|(b, _)| b).unwrap_or(text.len());
                        text.replace_range(byte(begin) .. byte(end), "");
                    },
                    other => {
                        return Err(
                            loga::err_with(
                                "Only array elements and string characters can be sliced out",
                                ea!(at = other),
                            ),
                        );
                    },
                }
            } else {
                let Some(last) = path.pop() else {
                    return Err(loga::err("The root of the file can't be deleted"));
                };
                match (value_walk(&mut root, &path), &last) {
                    (Value::Array(elements), Segment::Index(index)) => {
                        elements.remove(*index);
                    },
                    (Value::Object(entries), Segment::Key(key)) => {
                        entries.shift_remove(key);
                    },
                    _ => unreachable!(),
                }
            }
            report.insert("deleted".to_string(), Value::String(delete.reference.clone()));
        },
        Op::Insert(insert) => {
            let (path, at) = place_resolve(loaded, &root, &insert.reference, insert.place, insert.index)?;
            array_at(&mut root, &path).insert(at, insert.value.clone());
            let mut element = path.clone();
            element.push(Segment::Index(at));
            regions.push(Region {
                path: element,
                slice: None,
                fresh: false,
            });
        },
        Op::Replace(replace) => {
            fn template_validate(template: &Value) -> Result<(), loga::Error> {
                match node(template, "template")? {
                    Node::Hole(_) | Node::Literal(_) => return Ok(()),
                    Node::Plain(Value::Object(o)) => {
                        for v in o.values() {
                            template_validate(v)?;
                        }
                    },
                    Node::Plain(Value::Array(a)) => {
                        for v in a {
                            template_validate(v)?;
                        }
                    },
                    Node::Plain(_) => { },
                }
                return Ok(());
            }

            template_validate(&replace.template)?;
            let found = matches_find(loaded, &root, &replace.pattern, &replace.within, replace.all)?;
            for (path, bindings) in found {
                fn template_fill(
                    template: &Value,
                    bindings: &HashMap<String, Value>,
                ) -> Result<Value, loga::Error> {
                    match node(template, "template").unwrap() {
                        Node::Hole(name) => return bindings
                            .get(name)
                            .cloned()
                            .ok_or_else(
                                || loga::err_with(
                                    "The template uses a hole the pattern doesn't bind",
                                    ea!(hole = name),
                                ),
                            ),
                        Node::Literal(literal) => return Ok(literal.clone()),
                        Node::Plain(Value::Object(o)) => {
                            let mut out = serde_json::Map::new();
                            for (k, v) in o {
                                out.insert(k.clone(), template_fill(v, bindings)?);
                            }
                            return Ok(Value::Object(out));
                        },
                        Node::Plain(Value::Array(a)) => return Ok(
                            Value::Array(a.iter().map(|v| template_fill(v, bindings)).collect::<Result<_, _>>()?),
                        ),
                        Node::Plain(other) => return Ok(other.clone()),
                    }
                }

                *value_walk(&mut root, &path) = template_fill(&replace.template, &bindings)?;
                regions.push(Region {
                    path: path,
                    slice: None,
                    fresh: false,
                });
            }
        },
        Op::DeleteMatching(delete) => {
            let found = matches_find(loaded, &root, &delete.pattern, &delete.within, delete.all)?;
            let mut deleted = vec![];
            for (path, _) in found.iter().rev() {
                let mut parent = path.clone();
                let Some(Segment::Index(i)) = parent.pop() else {
                    return Err(
                        loga::err_with(
                            "A match isn't an array element, so it can't be deleted",
                            ea!(reference = reference_at(loaded, path, None).0),
                        ),
                    );
                };
                deleted.push(Value::String(reference_at(loaded, path, None).0));
                array_at(&mut root, &parent).remove(i);
            }
            deleted.reverse();
            report.insert("deleted".to_string(), Value::Array(deleted));
        },
        Op::Copy(copy) => {
            let value = match &copy.from_file {
                Some(file) => {
                    let source = load(&mut Syntaxes::default(), file)?;
                    let (path, _) = reference_path(&source, &reference_parse(&copy.from)?)?;
                    value_walk(&mut root_serialize(&source), &path).take()
                },
                None => {
                    let (path, _) = reference_path(loaded, &reference_parse(&copy.from)?)?;
                    value_walk(&mut root.clone(), &path).take()
                },
            };
            let (path, at) = place_resolve(loaded, &root, &copy.reference, copy.place, copy.index)?;
            array_at(&mut root, &path).insert(at, value);
            let mut element = path.clone();
            element.push(Segment::Index(at));
            regions.push(Region {
                path: element,
                slice: None,
                fresh: true,
            });
        },
        Op::Move(m) => {
            let (mut source, _) = reference_path(loaded, &reference_parse(&m.from)?)?;
            let Some(Segment::Index(source_index)) = source.pop() else {
                return Err(loga::err_with("`move` needs a reference to an array element", ea!(from = m.from)));
            };
            let (mut path, mut at) = place_resolve(loaded, &root, &m.reference, m.place, m.index)?;
            let mut moved = source.clone();
            moved.push(Segment::Index(source_index));
            if path.starts_with(&moved) {
                return Err(
                    loga::err_with(
                        "`move` can't put an element inside itself",
                        ea!(from = m.from, reference = m.reference),
                    ),
                );
            }
            if path.len() > source.len() && path.starts_with(&source) {
                if let Segment::Index(i) = &mut path[source.len()] {
                    if *i > source_index {
                        *i -= 1;
                    }
                }
            }
            if path == source && at > source_index {
                at -= 1;
            }
            let value = array_at(&mut root, &source).remove(source_index);
            array_at(&mut root, &path).insert(at, value);
            let mut element = path.clone();
            element.push(Segment::Index(at));
            regions.push(Region {
                path: element,
                slice: None,
                fresh: false,
            });
        },
        Op::Extract(extract) => {
            alligatorus_types(loaded, "extract", ["bind_literal", "scope_use_literal", "literal_str", "seq"])?;
            let Some(id_key) = loaded.id_key.clone() else {
                return Err(
                    loga::err_with(
                        "`extract` is an alligatorus-only command, and this file's syntax has no ids",
                        ea!(file = loaded.file.display()),
                    ),
                );
            };
            let element = |variant: Value| {
                let mut element = serde_json::Map::new();
                element.insert(id_key.clone(), Value::from(-1));
                element.insert("variant".to_string(), variant);
                return Value::Object(element);
            };
            let (path, range) = reference_path(loaded, &reference_parse(&extract.reference)?)?;
            if range.is_some() {
                return Err(
                    loga::err_with("`extract` takes an expression, not a slice", ea!(reference = extract.reference)),
                );
            }
            let Some(statement) = ({
                let mut found = None;
                for i in (0 .. path.len()).rev() {
                    match &path[i] {
                        Segment::Key(k) if k == "stage" || k == "lower" => break,
                        Segment::Index(_) => {
                            if i == 0 {
                                continue;
                            }
                            match &path[i - 1] {
                                Segment::Key(k) if k == "seq" || k == "v1" => {
                                    found = Some(i);
                                    break;
                                },
                                _ => { },
                            }
                        },
                        _ => { },
                    }
                }
                found
            }) else {
                return Err(
                    loga::err_with(
                        "The expression isn't inside a statement list (a `seq` or the module) in its own phase",
                        ea!(reference = extract.reference),
                    ),
                );
            };
            let list = path[..statement].to_vec();
            let Segment::Index(position) = path[statement] else {
                unreachable!();
            };
            let expression = value_walk(&mut root.clone(), &path).take();
            let shape = strip_ids(Some(&id_key), &expression);
            let literal = |name: &str| element(serde_json::json!({
                "literal": {
                    "str": name
                }
            }));
            let usage = element(serde_json::json!({
                "scope_use": literal(&extract.name)
            }));
            let mut replaced = vec![path.clone()];
            if extract.all {
                let elements = array_at(&mut root, &list).clone();
                for (offset, element) in elements.iter().enumerate().skip(position) {
                    let mut element_path = list.clone();
                    element_path.push(Segment::Index(offset));
                    let mut stack = vec![(element_path, element)];
                    while let Some((at, value)) = stack.pop() {
                        if at != path && strip_ids(Some(&id_key), value) == shape {
                            replaced.push(at);
                            continue;
                        }
                        match value {
                            Value::Object(o) => {
                                for (k, v) in o {
                                    if k == "stage" || k == "lower" {
                                        continue;
                                    }
                                    let mut p = at.clone();
                                    p.push(Segment::Key(k.clone()));
                                    stack.push((p, v));
                                }
                            },
                            Value::Array(a) => {
                                for (i, v) in a.iter().enumerate() {
                                    let mut p = at.clone();
                                    p.push(Segment::Index(i));
                                    stack.push((p, v));
                                }
                            },
                            _ => { },
                        }
                    }
                }
            }
            for at in &replaced {
                *value_walk(&mut root, at) = usage.clone();
            }
            let bind = element(serde_json::json!({
                "bind": {
                    "name": literal(&extract.name),
                    "value": expression
                }
            }));
            array_at(&mut root, &list).insert(position, bind);
            let mut regions_now = vec![];
            for mut at in replaced {
                if at.len() > statement && at[..statement] == list[..] {
                    if let Segment::Index(i) = at[statement] {
                        at[statement] = Segment::Index(i + 1);
                    }
                }
                regions_now.push(Region {
                    path: at,
                    slice: None,
                    fresh: true,
                });
            }
            report.insert("replaced".to_string(), regions_now.len().into());
            regions.extend(regions_now);
            let mut bind_path = list.clone();
            bind_path.push(Segment::Index(position));
            regions.push(Region {
                path: bind_path,
                slice: None,
                fresh: false,
            });
        },
    }
    {
        let mut document = match match_document_strict(&loaded.syntax, &root) {
            Ok(d) => d,
            Err(e) => {
                return Err(
                    loga::err_with(
                        format!(
                            "The edited file doesn't match the syntax, so it wasn't written:\n{}",
                            e.mismatch_format()
                        ),
                        ea!(file = loaded.file.display()),
                    ),
                );
            },
        };
        let unmatched = unmatched_lines(&loaded.syntax, &document);
        if !unmatched.is_empty() {
            return Err(
                loga::err_with(
                    "The edited file has JSON that matches no type of the syntax, so it wasn't written",
                    ea!(unmatched = unmatched.iter().map(|l| l.to_string()).collect::<Vec<_>>().join("\n")),
                ),
            );
        }
        let mut containing = vec![];
        let mut inside = vec![];
        let mut seen = HashSet::new();
        let mut next = 1;
        for (index, atom) in document.atoms.iter().enumerate() {
            let atom_path = back_atom_segments(&loaded.syntax, &document, index);
            let region = regions.iter().find(|r| atom_path.starts_with(&r.path) && match r.slice {
                None => true,
                Some((begin, count)) => match atom_path.get(r.path.len()) {
                    Some(Segment::Index(i)) => (begin .. begin + count).contains(i),
                    _ => false,
                },
            });
            if let Some(region) = region {
                inside.push((index, region.fresh));
            } else if regions.iter().any(|r| r.path.starts_with(&atom_path)) {
                containing.push((index, false));
            } else {
                seen.extend(atom.back_ids.iter().copied());
            }
            for id in &atom.back_ids {
                next = next.max(id + 1);
            }
        }
        for (index, fresh) in containing.into_iter().chain(inside) {
            let atom = &mut document.atoms[index];
            for i in 0 .. atom.back_ids.len() {
                let id = atom.back_ids[i];
                if !fresh && id >= 0 && seen.insert(id) {
                    continue;
                }
                atom.back_ids[i] = next;
                seen.insert(next);
                if atom.unique_id == Some(id) {
                    atom.unique_id = Some(next);
                }
                next += 1;
            }
        }
        loaded.document = document;
    }
    let references =
        regions.iter().map(|r| Value::String(reference_at(loaded, &r.path, None).0)).collect::<Vec<_>>();
    if !references.is_empty() {
        report.insert("references".to_string(), Value::Array(references));
    }
    return Ok(Value::Object(report));
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpCopy {
    pub from: String,
    #[serde(default)]
    pub from_file: Option<PathBuf>,
    #[serde(default)]
    pub index: Option<usize>,
    pub place: Place,
    pub reference: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpDelete {
    pub reference: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpDeleteMatching {
    #[serde(default)]
    pub all: bool,
    pub pattern: Value,
    #[serde(default)]
    pub within: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpExtract {
    #[serde(default)]
    pub all: bool,
    pub name: String,
    pub reference: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpInsert {
    #[serde(default)]
    pub index: Option<usize>,
    pub place: Place,
    pub reference: String,
    pub value: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpMove {
    pub from: String,
    #[serde(default)]
    pub index: Option<usize>,
    pub place: Place,
    pub reference: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpReplace {
    #[serde(default)]
    pub all: bool,
    pub pattern: Value,
    pub template: Value,
    #[serde(default)]
    pub within: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpSet {
    pub reference: String,
    pub value: Value,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    After,
    Before,
    Into,
}
