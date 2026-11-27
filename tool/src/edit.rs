use {
    crate::{
        Loaded,
        load,
        locate_json,
        reference_parse,
        reference_path,
        root_serialize,
        value_walk,
    },
    loga::ea,
    merman_core::{
        back::back_atom_segments,
        matcher::match_document,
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

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Before,
    After,
    Into,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Op {
    Set {
        reference: String,
        value: Value,
    },
    Delete {
        reference: String,
    },
    Insert {
        reference: String,
        place: Place,
        #[serde(default)]
        index: Option<usize>,
        value: Value,
    },
    Replace {
        pattern: Value,
        template: Value,
        #[serde(default)]
        within: Option<String>,
        #[serde(default)]
        all: bool,
    },
    DeleteMatching {
        pattern: Value,
        #[serde(default)]
        within: Option<String>,
        #[serde(default)]
        all: bool,
    },
    Copy {
        #[serde(default)]
        from_file: Option<PathBuf>,
        from: String,
        reference: String,
        place: Place,
        #[serde(default)]
        index: Option<usize>,
    },
    Move {
        from: String,
        reference: String,
        place: Place,
        #[serde(default)]
        index: Option<usize>,
    },
    Extract {
        reference: String,
        name: String,
        #[serde(default)]
        all: bool,
    },
}

pub struct Region {
    pub path: Vec<Segment>,
    pub slice: Option<(usize, usize)>,
    pub fresh: bool,
}

pub fn rematch(loaded: &mut Loaded, root: &Value, regions: &[Region]) -> Result<(), loga::Error> {
    let mut document = match match_document(&loaded.syntax, root) {
        Ok(d) => d,
        Err(e) => {
            return Err(
                loga::err_with(
                    format!("The edited file doesn't match the syntax, so it wasn't written:\n{}", e.mismatch_format()),
                    ea!(file = loaded.file.display()),
                ),
            );
        },
    };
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
    return Ok(());
}

fn strip_ids(value: &Value) -> Value {
    match value {
        Value::Object(o) => return Value::Object(
            o
                .iter()
                .filter(|(k, v)| !(*k == "id" && v.is_i64()))
                .map(|(k, v)| (k.clone(), strip_ids(v)))
                .collect(),
        ),
        Value::Array(a) => return Value::Array(a.iter().map(strip_ids).collect()),
        other => return other.clone(),
    }
}

fn hole_match(pattern: &Value, value: &Value, bindings: &mut HashMap<String, Value>) -> bool {
    match (pattern, value) {
        (Value::String(p), _) if p.starts_with('$') && !p.starts_with("$$") => {
            let name = p[1..].to_string();
            match bindings.get(&name) {
                Some(bound) => return strip_ids(bound) == strip_ids(value),
                None => {
                    bindings.insert(name, value.clone());
                    return true;
                },
            }
        },
        (Value::String(p), Value::String(v)) if p.starts_with("$$") => return p[1..] == *v,
        (Value::Object(p), Value::Object(v)) => {
            return p.iter().all(|(k, pv)| v.get(k).is_some_and(|vv| hole_match(pv, vv, bindings)));
        },
        (Value::Array(p), Value::Array(v)) => {
            return p.len() == v.len() && p.iter().zip(v).all(|(pv, vv)| hole_match(pv, vv, bindings));
        },
        _ => return pattern == value,
    }
}

fn template_fill(template: &Value, bindings: &HashMap<String, Value>) -> Result<Value, loga::Error> {
    match template {
        Value::String(t) if t.starts_with("$$") => return Ok(Value::String(t[1..].to_string())),
        Value::String(t) if t.starts_with('$') => {
            return bindings
                .get(&t[1..])
                .cloned()
                .ok_or_else(|| loga::err_with("The template uses a hole the pattern doesn't bind", ea!(hole = t)));
        },
        Value::Object(o) => {
            let mut out = serde_json::Map::new();
            for (k, v) in o {
                out.insert(k.clone(), template_fill(v, bindings)?);
            }
            return Ok(Value::Object(out));
        },
        Value::Array(a) => return Ok(
            Value::Array(a.iter().map(|v| template_fill(v, bindings)).collect::<Result<_, _>>()?),
        ),
        other => return Ok(other.clone()),
    }
}

fn matches_collect(
    pattern: &Value,
    value: &Value,
    path: &mut Vec<Segment>,
    out: &mut Vec<(Vec<Segment>, HashMap<String, Value>)>,
) {
    let mut bindings = HashMap::new();
    if hole_match(pattern, value, &mut bindings) {
        out.push((path.clone(), bindings));
        return;
    }
    match value {
        Value::Object(o) => {
            for (k, v) in o {
                path.push(Segment::Key(k.clone()));
                matches_collect(pattern, v, path, out);
                path.pop();
            }
        },
        Value::Array(a) => {
            for (i, v) in a.iter().enumerate() {
                path.push(Segment::Index(i));
                matches_collect(pattern, v, path, out);
                path.pop();
            }
        },
        _ => { },
    }
}

fn matches_find(
    loaded: &Loaded,
    root: &Value,
    pattern: &Value,
    within: &Option<String>,
    all: bool,
) -> Result<Vec<(Vec<Segment>, HashMap<String, Value>)>, loga::Error> {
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
    matches_collect(pattern, at, &mut path, &mut out);
    if out.is_empty() {
        return Err(loga::err_with("The pattern matches nothing", ea!(pattern = pattern)));
    }
    if out.len() > 1 && !all {
        let references =
            out
                .iter()
                .map(|(p, _)| locate_json(&loaded.syntax, &loaded.document, p, None).0)
                .collect::<Vec<_>>()
                .join(", ");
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

pub fn op_apply(loaded: &mut Loaded, op: &Op) -> Result<Value, loga::Error> {
    let mut root = root_serialize(loaded);
    let mut regions = vec![];
    let mut report = serde_json::Map::new();
    match op {
        Op::Set { reference, value } => {
            let (path, range) = reference_path(loaded, &reference_parse(reference)?)?;
            let at = value_walk(&mut root, &path);
            let mut slice = None;
            match range {
                None => *at = value.clone(),
                Some((begin, end)) => match (at, value) {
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
        Op::Delete { reference } => {
            let (mut path, range) = reference_path(loaded, &reference_parse(reference)?)?;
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
            report.insert("deleted".to_string(), Value::String(reference.clone()));
        },
        Op::Insert { reference, place, index, value } => {
            let (path, at) = place_resolve(loaded, &root, reference, *place, *index)?;
            array_at(&mut root, &path).insert(at, value.clone());
            let mut element = path.clone();
            element.push(Segment::Index(at));
            regions.push(Region {
                path: element,
                slice: None,
                fresh: false,
            });
        },
        Op::Replace { pattern, template, within, all } => {
            let found = matches_find(loaded, &root, pattern, within, *all)?;
            for (path, bindings) in found {
                *value_walk(&mut root, &path) = template_fill(template, &bindings)?;
                regions.push(Region {
                    path: path,
                    slice: None,
                    fresh: false,
                });
            }
        },
        Op::DeleteMatching { pattern, within, all } => {
            let found = matches_find(loaded, &root, pattern, within, *all)?;
            let mut deleted = vec![];
            for (path, _) in found.iter().rev() {
                let mut parent = path.clone();
                let Some(Segment::Index(i)) = parent.pop() else {
                    return Err(
                        loga::err_with(
                            "A match isn't an array element, so it can't be deleted",
                            ea!(reference = locate_json(&loaded.syntax, &loaded.document, path, None).0),
                        ),
                    );
                };
                deleted.push(Value::String(locate_json(&loaded.syntax, &loaded.document, path, None).0));
                array_at(&mut root, &parent).remove(i);
            }
            deleted.reverse();
            report.insert("deleted".to_string(), Value::Array(deleted));
        },
        Op::Copy { from_file, from, reference, place, index } => {
            let value = match from_file {
                Some(file) => {
                    let source = load(file)?;
                    let (path, _) = reference_path(&source, &reference_parse(from)?)?;
                    value_walk(&mut root_serialize(&source), &path).take()
                },
                None => {
                    let (path, _) = reference_path(loaded, &reference_parse(from)?)?;
                    value_walk(&mut root.clone(), &path).take()
                },
            };
            let (path, at) = place_resolve(loaded, &root, reference, *place, *index)?;
            array_at(&mut root, &path).insert(at, value);
            let mut element = path.clone();
            element.push(Segment::Index(at));
            regions.push(Region {
                path: element,
                slice: None,
                fresh: true,
            });
        },
        Op::Move { from, reference, place, index } => {
            let (mut source, _) = reference_path(loaded, &reference_parse(from)?)?;
            let Some(Segment::Index(source_index)) = source.pop() else {
                return Err(loga::err_with("`move` needs a reference to an array element", ea!(from = from)));
            };
            let value = array_at(&mut root, &source).remove(source_index);
            rematch(loaded, &root, &[])?;
            let (path, at) = place_resolve(loaded, &root, reference, *place, *index)?;
            array_at(&mut root, &path).insert(at, value);
            let mut element = path.clone();
            element.push(Segment::Index(at));
            regions.push(Region {
                path: element,
                slice: None,
                fresh: false,
            });
        },
        Op::Extract { reference, name, all } => {
            let (path, range) = reference_path(loaded, &reference_parse(reference)?)?;
            if range.is_some() {
                return Err(
                    loga::err_with("`extract` takes an expression, not a slice", ea!(reference = reference)),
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
                        ea!(reference = reference),
                    ),
                );
            };
            let list = path[..statement].to_vec();
            let Segment::Index(position) = path[statement] else {
                unreachable!();
            };
            let expression = value_walk(&mut root.clone(), &path).take();
            let shape = strip_ids(&expression);
            let literal = |name: &str| serde_json::json!({
                "id": - 1,
                "variant": {
                    "literal": {
                        "str": name
                    }
                }
            });
            let usage = serde_json::json!({
                "id": - 1,
                "variant": {
                    "scope_use": literal(name)
                }
            });
            let mut replaced = vec![path.clone()];
            if *all {
                let elements = array_at(&mut root, &list).clone();
                for (offset, element) in elements.iter().enumerate().skip(position) {
                    let mut element_path = list.clone();
                    element_path.push(Segment::Index(offset));
                    let mut stack = vec![(element_path, element)];
                    while let Some((at, value)) = stack.pop() {
                        if at != path && strip_ids(value) == shape {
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
            let bind = serde_json::json!({
                "id": - 1,
                "variant": {
                    "bind": {
                        "name": literal(name),
                        "value": expression
                    }
                }
            });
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
    rematch(loaded, &root, &regions)?;
    let references =
        regions
            .iter()
            .map(|r| Value::String(locate_json(&loaded.syntax, &loaded.document, &r.path, None).0))
            .collect::<Vec<_>>();
    if !references.is_empty() {
        report.insert("references".to_string(), Value::Array(references));
    }
    return Ok(Value::Object(report));
}
