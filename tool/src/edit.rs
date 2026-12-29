use {
    crate::{
        Loaded,
        Syntaxes,
        alligatorus_types,
        load,
        pattern::{
            PatternKeys,
            pattern_match,
            pattern_validate,
            template_fill,
            template_validate,
        },
        reference_at,
        reference_path,
        reference_resolve,
        root_serialize,
        sexpr::{
            SexprMode,
            SexprSlot,
            sexpr_element_slot,
            sexpr_read,
        },
        unmatched_lines,
        value_at,
        value_walk,
    },
    loga::ea,
    merman_core::{
        back::back_atom_segments,
        document::Document,
        matcher::match_document_strict,
        reference::{
            Reference,
            Segment,
        },
        syntax::{
            Syntax,
            TypeId,
        },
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

pub fn match_is_atom(loaded: &Loaded, path: &[Segment], atom_type: Option<TypeId>) -> bool {
    let Some(t) = atom_type else {
        return true;
    };
    return matches!(
        merman_core::back::back_locations(&loaded.syntax, &loaded.document, path).first(),
        Some(merman_core::back::BackLocation::Atom(a)) if loaded.document.document_atom(*a).type_ == t
    );
}

pub struct Match {
    pub bindings: HashMap<String, Value>,
    pub path: Vec<Segment>,
    pub through: bool,
}

pub fn matches_collect(
    keys: &PatternKeys,
    pattern: &Value,
    value: &Value,
    path: &mut Vec<Segment>,
    out: &mut Vec<Match>,
) {
    if keys.opaque.contains(&(value as *const Value as usize)) {
        return;
    }
    let mut bindings = HashMap::new();
    let mut through = false;
    if pattern_match(keys, pattern, value, false, &mut bindings, &mut through) {
        out.push(Match {
            bindings: bindings,
            path: path.clone(),
            through: through,
        });
        return;
    }
    match value {
        Value::Object(o) => {
            for (k, v) in o {
                path.push(Segment::Key(k.clone()));
                matches_collect(keys, pattern, v, path, out);
                path.pop();
            }
        },
        Value::Array(a) => {
            for (i, v) in a.iter().enumerate() {
                path.push(Segment::Index(i));
                matches_collect(keys, pattern, v, path, out);
                path.pop();
            }
        },
        _ => { },
    }
}

#[derive(Clone, Copy)]
pub enum Notation {
    Json,
    Sexpr,
}

pub fn notation_pattern(
    loaded: &Loaded,
    notation: Notation,
    value: &Value,
) -> Result<(Value, Option<TypeId>), loga::Error> {
    match notation {
        Notation::Json => return Ok((value.clone(), None)),
        Notation::Sexpr => {
            let Value::String(text) = value else {
                return Err(
                    loga::err_with("An s-expression edit has a pattern that isn't a string", ea!(value = value)),
                );
            };
            let read = sexpr_read(&loaded.syntax, text, SexprSlot::Any, SexprMode::Pattern, None)?;
            return Ok((read.value, match read.slot {
                SexprSlot::Type(t) => Some(t),
                _ => None,
            }));
        },
    }
}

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

pub fn op_apply(loaded: &mut Loaded, op: &Op, notation: Notation) -> Result<Value, loga::Error> {
    fn notation_read(
        loaded: &Loaded,
        notation: Notation,
        value: &Value,
        slot: impl FnOnce() -> Result<(SexprSlot, Option<(TypeId, Vec<i64>)>), loga::Error>,
        mode: SexprMode,
    ) -> Result<Value, loga::Error> {
        match notation {
            Notation::Json => return Ok(value.clone()),
            Notation::Sexpr => {
                let Value::String(text) = value else {
                    return Err(
                        loga::err_with("An s-expression edit has a value that isn't a string", ea!(value = value)),
                    );
                };
                let (slot, keep) = slot()?;
                return Ok(sexpr_read(&loaded.syntax, text, slot, mode, keep)?.value);
            },
        }
    }

    fn sexpr_path_slot(
        syntax: &Syntax,
        document: &Document,
        path: &[Segment],
    ) -> Result<(SexprSlot, Option<(TypeId, Vec<i64>)>), loga::Error> {
        use {
            crate::sexpr::{
                SexprSlotField,
                sexpr_atom_slot,
            },
            merman_core::back::{
                BackLocation,
                back_locations,
            },
        };

        match back_locations(syntax, document, path).into_iter().next() {
            Some(BackLocation::Atom(a)) => return Ok(
                (
                    sexpr_atom_slot(syntax, document, a),
                    Some((document.document_atom(a).type_, document.document_atom(a).back_ids.clone())),
                ),
            ),
            Some(BackLocation::Field(f)) => return Ok((SexprSlot::Field(SexprSlotField {
                type_: document.document_atom(f.atom).type_,
                field: f.field,
            }), None)),
            None => return Err(
                loga::err("The reference names JSON inside an atom that is neither an atom nor a field"),
            ),
        }
    }

    struct Region {
        fresh: bool,
        path: Vec<Segment>,
        slice: Option<(usize, usize)>,
    }

    fn matches_find(
        loaded: &Loaded,
        root: &Value,
        pattern: &Value,
        atom_type: Option<TypeId>,
        within: &Option<String>,
        all: bool,
    ) -> Result<Vec<Match>, loga::Error> {
        pattern_validate(pattern, false)?;
        let mut path = match within {
            Some(w) => reference_path(loaded, &reference_resolve(loaded, w)?)?.0,
            None => vec![],
        };
        let at = value_at(root, &path);
        let mut out = vec![];
        matches_collect(&PatternKeys {
            keys: &loaded.keys,
            opaque: &loaded.keys.element_keys_opaque(root),
        }, pattern, at, &mut path, &mut out);
        out.retain(|m| match_is_atom(loaded, &m.path, atom_type));
        if out.is_empty() {
            return Err(loga::err_with("The pattern matches nothing", ea!(pattern = pattern)));
        }
        if out.len() > 1 && !all {
            let references =
                out.iter().map(|m| reference_at(loaded, &m.path, None).0).collect::<Vec<_>>().join(", ");
            return Err(
                loga::err_with("The pattern matches more than once", ea!(count = out.len(), matches = references)),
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
        let (mut path, range) = reference_path(loaded, &reference_resolve(loaded, reference)?)?;
        if range.is_some() {
            return Err(loga::err_with("Insertion references can't have a slice", ea!(reference = reference)));
        }
        match place {
            Place::Into => {
                let at = value_at(root, &path);
                let Value::Array(elements) = at else {
                    return Err(
                        loga::err_with(
                            "The `into` reference isn't an array",
                            ea!(reference = reference, value = match at {
                                Value::Object(o) => format!(
                                    "an object with keys [{}]",
                                    o.keys().cloned().collect::<Vec<_>>().join(", ")
                                ),
                                Value::String(_) => "a string".to_string(),
                                Value::Number(_) => "a number".to_string(),
                                Value::Bool(_) => "a boolean".to_string(),
                                Value::Null => "null".to_string(),
                                Value::Array(_) => unreachable!(),
                            }),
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
                let Some(Segment::Index(i)) = path.last().cloned() else {
                    let resolved = Reference {
                        id: None,
                        path: path,
                        range: None,
                    }.reference_format();
                    return Err(
                        loga::err_with(
                            "The `before`/`after` reference isn't an array element",
                            ea!(reference = reference, path = resolved),
                        ),
                    );
                };
                path.pop();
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
            let (path, range) = reference_path(loaded, &reference_resolve(loaded, &set.reference)?)?;
            let value =
                notation_read(
                    loaded,
                    notation,
                    &set.value,
                    || sexpr_path_slot(&loaded.syntax, &loaded.document, &path),
                    SexprMode::Value,
                )?;
            let at = value_walk(&mut root, &path);
            let mut slice = None;
            match range {
                None => *at = value,
                Some((begin, end)) => match (at, &value) {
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
            let (mut path, range) = reference_path(loaded, &reference_resolve(loaded, &delete.reference)?)?;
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
            let many = match (notation, &insert.value) {
                (Notation::Sexpr, Value::String(text)) => text.trim_start().starts_with('['),
                _ => false,
            };
            let values = match many {
                true => {
                    let Value::Array(values) =
                        notation_read(
                            loaded,
                            notation,
                            &insert.value,
                            || Ok((sexpr_path_slot(&loaded.syntax, &loaded.document, &path)?.0, None)),
                            SexprMode::Value,
                        )? else {
                            unreachable!();
                        };
                    values
                },
                false => vec![
                    notation_read(
                        loaded,
                        notation,
                        &insert.value,
                        || Ok(
                            (
                                sexpr_element_slot(
                                    &loaded.syntax,
                                    &sexpr_path_slot(&loaded.syntax, &loaded.document, &path)?.0,
                                )?,
                                None,
                            ),
                        ),
                        SexprMode::Value,
                    )?,
                ],
            };
            let count = values.len();
            array_at(&mut root, &path).splice(at .. at, values);
            for index in at .. at + count {
                let mut element = path.clone();
                element.push(Segment::Index(index));
                regions.push(Region {
                    path: element,
                    slice: None,
                    fresh: false,
                });
            }
        },
        Op::Replace(replace) => {
            let (pattern, atom_type) = notation_pattern(loaded, notation, &replace.pattern)?;
            let template =
                notation_read(
                    loaded,
                    notation,
                    &replace.template,
                    || Ok((SexprSlot::Any, None)),
                    SexprMode::Template,
                )?;
            template_validate(&template)?;
            let found = matches_find(loaded, &root, &pattern, atom_type, &replace.within, replace.all)?;
            if let Some(m) = found.iter().find(|m| m.through) {
                return Err(
                    loga::err_with(
                        "The pattern matches through annotations the replacement would drop",
                        ea!(reference = reference_at(loaded, &m.path, None).0),
                    ),
                );
            }
            for m in found {
                let mut filled = template_fill(&template, &m.bindings)?;
                if let (Notation::Sexpr, Some(id_key)) = (notation, loaded.keys.id.as_deref()) {
                    fn ids_keep(id_key: &str, old: &Value, new: &mut Value) {
                        match (old, new) {
                            (Value::Object(old), Value::Object(new)) => {
                                let same_node =
                                    old.len() == new.len() && old.iter().all(|(k, v)| match (v, new.get(k)) {
                                        (Value::Object(a), Some(Value::Object(b))) => a.len() == b.len() &&
                                            a.keys().all(|key| b.contains_key(key)),
                                        (_, Some(_)) => true,
                                        (_, None) => false,
                                    });
                                if !same_node {
                                    return;
                                }
                                if let (Some(id), Some(slot)) = (old.get(id_key), new.get_mut(id_key)) {
                                    if slot.as_i64() == Some(-1) {
                                        *slot = id.clone();
                                    }
                                }
                                for (k, v) in old {
                                    if k != id_key {
                                        ids_keep(id_key, v, new.get_mut(k).unwrap());
                                    }
                                }
                            },
                            (Value::Array(old), Value::Array(new)) if old.len() == new.len() => {
                                for (o, n) in old.iter().zip(new.iter_mut()) {
                                    ids_keep(id_key, o, n);
                                }
                            },
                            _ => { },
                        }
                    }

                    ids_keep(id_key, value_at(&root, &m.path), &mut filled);
                }
                *value_walk(&mut root, &m.path) = filled;
                regions.push(Region {
                    path: m.path,
                    slice: None,
                    fresh: false,
                });
            }
        },
        Op::DeleteMatching(delete) => {
            let (pattern, atom_type) = notation_pattern(loaded, notation, &delete.pattern)?;
            let found = matches_find(loaded, &root, &pattern, atom_type, &delete.within, delete.all)?;
            let mut deleted = vec![];
            for m in found.iter().rev() {
                let mut path = m.path.clone();
                let mut depth = path.len();
                while depth > 0 {
                    depth -= 1;
                    let holder = value_at(&root, &path[..depth]);
                    if loaded
                        .keys
                        .element_keys_child(holder)
                        .is_some_and(|child| std::ptr::eq(child, value_at(&root, &path))) {
                        path.truncate(depth);
                    }
                }
                let mut parent = path.clone();
                let Some(Segment::Index(i)) = parent.pop() else {
                    return Err(
                        loga::err_with(
                            "A match isn't an array element, so it can't be deleted",
                            ea!(reference = reference_at(loaded, &path, None).0),
                        ),
                    );
                };
                deleted.push(Value::String(reference_at(loaded, &path, None).0));
                array_at(&mut root, &parent).remove(i);
            }
            deleted.reverse();
            report.insert("deleted".to_string(), Value::Array(deleted));
        },
        Op::Copy(copy) => {
            let value = match &copy.from_file {
                Some(file) => {
                    let source = load(&mut Syntaxes::default(), file)?;
                    let (path, _) = reference_path(&source, &reference_resolve(&source, &copy.from)?)?;
                    value_walk(&mut root_serialize(&source), &path).take()
                },
                None => {
                    let (path, _) = reference_path(loaded, &reference_resolve(loaded, &copy.from)?)?;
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
            let (mut source, _) = reference_path(loaded, &reference_resolve(loaded, &m.from)?)?;
            let Some(Segment::Index(source_index)) = source.pop() else {
                return Err(loga::err_with("The `move` source isn't an array element", ea!(from = m.from)));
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
            let Some(id_key) = loaded.keys.id.clone() else {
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
            let (path, range) = reference_path(loaded, &reference_resolve(loaded, &extract.reference)?)?;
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
            let opaque = loaded.keys.element_keys_opaque(&root);
            if opaque.contains(&(value_at(&root, &path) as *const Value as usize)) {
                return Err(
                    loga::err_with(
                        "`extract` takes an expression, and this is inside an annotation",
                        ea!(reference = extract.reference),
                    ),
                );
            }
            let expression = value_at(&root, &path).clone();
            let shape = loaded.keys.element_keys_shape(&expression);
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
                let Value::Array(elements) = value_at(&root, &list) else {
                    unreachable!();
                };
                for (offset, element) in elements.iter().enumerate().skip(position) {
                    let mut element_path = list.clone();
                    element_path.push(Segment::Index(offset));
                    let mut stack = vec![(element_path, element)];
                    while let Some((at, value)) = stack.pop() {
                        if at == path || opaque.contains(&(value as *const Value as usize)) {
                            continue;
                        }
                        if loaded.keys.element_keys_child(value).is_none() &&
                            loaded.keys.element_keys_shape(value) == shape {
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
        let mut next =
            loaded.document.atoms.iter().flat_map(|atom| atom.back_ids.iter().copied()).max().unwrap_or(0).max(0) +
                1;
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
