use {
    crate::{
        back::back_atom_segments,
        document::Document,
        matcher::match_document,
        reference::{
            Reference,
            Segment,
        },
        serialize::serialize_atom,
        syntax::Syntax,
    },
    serde_json::Value,
    std::collections::HashSet,
};

pub fn batch_apply(syntax: &Syntax, mut root: Value, edits: &[BatchEdit]) -> Result<Value, String> {
    for edit in edits {
        fn batch_json_at<'a>(value: &'a mut Value, path: &[Segment]) -> Result<&'a mut Value, String> {
            let mut at = value;
            for segment in path {
                at = match (segment, at) {
                    (Segment::Key(key), Value::Object(o)) => o
                        .get_mut(key)
                        .ok_or_else(|| format!("No key {:?}", key))?,
                    (Segment::Index(index), Value::Array(a)) => a
                        .get_mut(*index)
                        .ok_or_else(|| format!("No element {}", index))?,
                    (segment, _) => return Err(format!("Nothing at {:?}", segment)),
                };
            }
            return Ok(at);
        }

        let document =
            match_document(
                syntax,
                &root,
            ).map_err(|e| format!("The document doesn't match the syntax:\n{}", e.mismatch_format()))?;
        let mut path = match edit.id {
            Some(id) => {
                let atom =
                    document
                        .atoms
                        .iter()
                        .position(|a| a.unique_id == Some(id) || a.back_ids.contains(&id))
                        .ok_or_else(|| format!("No element has the id {}", id))?;
                back_atom_segments(syntax, &document, atom)
            },
            None => vec![],
        };
        let reference = Reference::reference_parse(&format!("#{}", edit.path))?;
        path.extend(reference.path);
        let slice = match reference.range {
            Some((begin, end)) => {
                let Value::Array(elements) = batch_json_at(&mut root, &path)? else {
                    return Err(format!("A slice was edited at {} but it isn't a list", edit.path));
                };
                let Value::Array(add) = &edit.value else {
                    return Err(format!("A slice at {} takes a list of elements", edit.path));
                };
                let end = end.min(elements.len());
                let begin = begin.min(end);
                elements.splice(begin .. end, add.iter().cloned());
                Some((begin, add.len()))
            },
            None => {
                *batch_json_at(&mut root, &path)? = edit.value.clone();
                None
            },
        };
        let mut document =
            match_document(
                syntax,
                &root,
            ).map_err(|e| format!("The edit at {} doesn't match the syntax:\n{}", edit.path, e.mismatch_format()))?;
        batch_ids_assign(syntax, &mut document, &path, slice);
        root = serialize_atom(syntax, &document, document.root);
    }
    return Ok(root);
}

pub fn batch_ids_assign(syntax: &Syntax, document: &mut Document, path: &[Segment], slice: Option<(usize, usize)>) {
    let mut inside = vec![];
    let mut seen = HashSet::new();
    let mut next = 1;
    for (index, atom) in document.atoms.iter().enumerate() {
        let atom_path = back_atom_segments(syntax, document, index);
        let in_region = atom_path.starts_with(path) && match slice {
            None => true,
            Some((begin, count)) => match atom_path.get(path.len()) {
                Some(Segment::Index(i)) => (begin .. begin + count).contains(i),
                _ => false,
            },
        };
        if in_region {
            inside.push(index);
        } else {
            seen.extend(atom.back_ids.iter().copied());
        }
        for id in &atom.back_ids {
            next = next.max(id + 1);
        }
    }
    for index in inside {
        let atom = &mut document.atoms[index];
        for i in 0 .. atom.back_ids.len() {
            let id = atom.back_ids[i];
            if id >= 0 && seen.insert(id) {
                continue;
            }
            atom.back_ids[i] = next;
            if atom.unique_id == Some(id) {
                atom.unique_id = Some(next);
            }
            next += 1;
        }
    }
    return;
}

pub struct BatchEdit {
    pub id: Option<i64>,
    pub path: String,
    pub value: Value,
}
