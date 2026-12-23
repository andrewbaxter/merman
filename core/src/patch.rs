use {
    crate::{
        back::{
            BackLocation,
            back_locations,
        },
        context::Context,
        cursor::back_of_field,
        document::{
            AtomId,
            Field,
        },
        matcher::{
            match_group_into,
            match_pair_into,
        },
        reference::Segment,
        spec::SpecBack,
    },
    serde::{
        Deserialize,
        Serialize,
    },
    serde_json::{
        Map,
        Value,
    },
    std::collections::HashSet,
};

pub fn literal_field_text(value: &Value, number_only: bool) -> Option<String> {
    match value {
        Value::Number(n) => return Some(n.to_string()),
        Value::Null if !number_only => return Some("null".to_string()),
        Value::Bool(b) if !number_only => return Some(b.to_string()),
        Value::String(text) => {
            let prefix = if number_only {
                crate::matcher::INVALID_NUMBER_PREFIX
            } else {
                crate::matcher::INVALID_LITERAL_PREFIX
            };
            return text.strip_prefix(prefix).map(|t| t.to_string());
        },
        _ => return None,
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Patch {
    Key(PatchKey),
    Set(PatchSet),
    Splice(PatchSplice),
    SpliceRecord(PatchSpliceRecord),
    Text(PatchText),
}

pub fn patch_apply_json(root: &mut Value, patch: &Patch) -> Result<Patch, String> {
    fn json_at<'a>(value: &'a mut Value, path: &[Segment]) -> Result<&'a mut Value, String> {
        let mut at = value;
        for (i, segment) in path.iter().enumerate() {
            at = match (segment, at) {
                (Segment::Key(key), Value::Object(o)) => o
                    .get_mut(key)
                    .ok_or_else(|| format!("No key {:?} at {}", key, path_format(&path[..i])))?,
                (Segment::Index(index), Value::Array(a)) => a
                    .get_mut(*index)
                    .ok_or_else(|| format!("No element {} at {}", index, path_format(&path[..i])))?,
                _ => return Err(format!("Nothing at {}", path_format(&path[..=i]))),
            };
        }
        return Ok(at);
    }

    match patch {
        Patch::Splice(splice) => {
            let (path, index, remove) = (&splice.path, splice.index, splice.remove);
            let Value::Array(elements) = json_at(root, path)? else {
                return Err(format!("{} isn't an array", path_format(path)));
            };
            if index + remove > elements.len() {
                return Err(format!("{} has no elements {} to {}", path_format(path), index, index + remove));
            }
            let removed = elements.splice(index .. index + remove, splice.add.iter().cloned()).collect();
            return Ok(Patch::Splice(PatchSplice {
                path: path.clone(),
                index: index,
                remove: splice.add.len(),
                add: removed,
            }));
        },
        Patch::SpliceRecord(splice) => {
            let (path, index, remove) = (&splice.path, splice.index, splice.remove);
            let Value::Object(o) = json_at(root, path)? else {
                return Err(format!("{} isn't an object", path_format(path)));
            };
            if index + remove > o.len() {
                return Err(format!("{} has no entries {} to {}", path_format(path), index, index + remove));
            }
            let mut keys = HashSet::new();
            for (i, key) in o.keys().enumerate() {
                if i < index || i >= index + remove {
                    keys.insert(key.clone());
                }
            }
            for (key, _) in &splice.add {
                if !keys.insert(key.clone()) {
                    return Err(format!("{} would have the key {:?} twice", path_format(path), key));
                }
            }
            let mut entries: Vec<(String, Value)> = std::mem::take(o).into_iter().collect();
            let removed = entries.splice(index .. index + remove, splice.add.iter().cloned()).collect();
            *o = entries.into_iter().collect::<Map<String, Value>>();
            return Ok(Patch::SpliceRecord(PatchSpliceRecord {
                path: path.clone(),
                index: index,
                remove: splice.add.len(),
                add: removed,
            }));
        },
        Patch::Text(text_patch) => {
            let (path, index, remove) = (&text_patch.path, text_patch.index, text_patch.remove);
            let Value::String(text) = json_at(root, path)? else {
                return Err(format!("{} isn't a string", path_format(path)));
            };
            if index + remove > text.len() || !text.is_char_boundary(index) ||
                !text.is_char_boundary(index + remove) {
                return Err(format!("{} has no text {} to {}", path_format(path), index, index + remove));
            }
            let removed = text[index .. index + remove].to_string();
            text.replace_range(index .. index + remove, &text_patch.add);
            return Ok(Patch::Text(PatchText {
                path: path.clone(),
                index: index,
                remove: text_patch.add.len(),
                add: removed,
            }));
        },
        Patch::Key(key_patch) => {
            let (path, index) = (&key_patch.path, key_patch.index);
            let Value::Object(o) = json_at(root, path)? else {
                return Err(format!("{} isn't an object", path_format(path)));
            };
            if index >= o.len() {
                return Err(format!("{} has no entry {}", path_format(path), index));
            }
            if o.keys().enumerate().any(|(i, k)| i != index && *k == key_patch.key) {
                return Err(format!("{} would have the key {:?} twice", path_format(path), key_patch.key));
            }
            let mut entries: Vec<(String, Value)> = std::mem::take(o).into_iter().collect();
            let old = std::mem::replace(&mut entries[index].0, key_patch.key.clone());
            *o = entries.into_iter().collect::<Map<String, Value>>();
            return Ok(Patch::Key(PatchKey {
                path: path.clone(),
                index: index,
                key: old,
            }));
        },
        Patch::Set(set) => {
            let at = json_at(root, &set.path)?;
            let old = std::mem::replace(at, set.value.clone());
            return Ok(Patch::Set(PatchSet {
                path: set.path.clone(),
                value: old,
                target: set.target,
            }));
        },
    }
}

pub fn patch_merge(previous: &mut (Patch, Patch), next: &(Patch, Patch)) -> bool {
    match (previous, next) {
        ((Patch::Text(text), Patch::Text(undo)), (Patch::Text(next_text), Patch::Text(next_undo))) if
            text.path == next_text.path => {
            if next_text.index == text.index + text.add.len() {
                text.remove += next_text.remove;
                text.add.push_str(&next_text.add);
                undo.remove += next_text.add.len();
                undo.add.push_str(&next_undo.add);
                return true;
            }
            if next_text.index + next_text.remove == text.index {
                text.index = next_text.index;
                undo.index = next_text.index;
                text.remove += next_text.remove;
                text.add.insert_str(0, &next_text.add);
                undo.remove += next_text.add.len();
                undo.add.insert_str(0, &next_undo.add);
                return true;
            }
            return false;
        },
        ((Patch::Key(key), _), (Patch::Key(next_key), _)) if
            key.path == next_key.path && key.index == next_key.index => {
            key.key = next_key.key.clone();
            return true;
        },
        ((Patch::Set(set), _), (Patch::Set(next_set), _)) if
            set.path == next_set.path && set.target == next_set.target => {
            set.value = next_set.value.clone();
            return true;
        },
        _ => return false,
    }
}

pub enum PatchApplied {
    Done,
    Reload(Value),
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PatchKey {
    pub path: Vec<Segment>,
    pub index: usize,
    pub key: String,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PatchSet {
    pub path: Vec<Segment>,
    pub target: SetTarget,
    pub value: Value,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PatchSplice {
    pub path: Vec<Segment>,
    pub index: usize,
    pub remove: usize,
    pub add: Vec<Value>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PatchSpliceRecord {
    pub path: Vec<Segment>,
    pub index: usize,
    pub remove: usize,
    pub add: Vec<(String, Value)>,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PatchText {
    pub path: Vec<Segment>,
    pub index: usize,
    pub remove: usize,
    pub add: String,
}

fn path_format(path: &[Segment]) -> String {
    let mut out = String::from("#");
    for segment in path {
        match segment {
            Segment::Key(key) => out.push_str(&format!(".{:?}", key)),
            Segment::Index(index) => out.push_str(&format!("[{}]", index)),
        }
    }
    return out;
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SetTarget {
    Atom(SetTargetAtom),
    Document,
    Field,
}

//# genemichaels-norm-skip
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SetTargetAtom {
    pub skip: usize,
}

impl Context {
    pub fn patch_apply(&mut self, patch: &Patch) -> Result<PatchApplied, String> {
        match patch {
            Patch::Splice(splice) => {
                let (path, index, remove, add) = (&splice.path, &splice.index, &splice.remove, &splice.add);
                let (atom, field, offset) =
                    self.patch_field(path, |b| matches!(b, SpecBack::Array(_) | SpecBack::SubArray(_)))?;
                let back = &self.syntax.syntax_type(self.document.document_atom(atom).type_).back;
                let Some(SpecBack::Array(a) | SpecBack::SubArray(a)) = back_of_field(back, &field) else {
                    unreachable!();
                };
                let group = a.element.clone();
                let Some(index) = index.checked_sub(offset) else {
                    return Err(format!("{} has no elements from {}", path_format(path), index));
                };
                let length = self.array_field_len(atom, &field);
                if index + remove > length {
                    return Err(format!("{} has no elements {} to {}", path_format(path), index, index + remove));
                }
                let mut atoms = vec![];
                for value in add {
                    atoms.push(self.patch_match(&group, None, value)?);
                }
                self.change_array(atom, &field, index, *remove, atoms);
                return Ok(PatchApplied::Done);
            },
            Patch::SpliceRecord(splice) => {
                let (path, index, remove, add) = (&splice.path, &splice.index, &splice.remove, &splice.add);
                let (atom, field, _) = self.patch_field(path, |b| matches!(b, SpecBack::Record(_)))?;
                let back = &self.syntax.syntax_type(self.document.document_atom(atom).type_).back;
                let Some(SpecBack::Record(a)) = back_of_field(back, &field) else {
                    unreachable!();
                };
                let group = a.element.clone();
                let length = self.array_field_len(atom, &field);
                if index + remove > length {
                    return Err(format!("{} has no entries {} to {}", path_format(path), index, index + remove));
                }
                let mut atoms = vec![];
                for (key, value) in add {
                    atoms.push(self.patch_match(&group, Some(key), value)?);
                }
                self.change_array(atom, &field, *index, *remove, atoms);
                return Ok(PatchApplied::Done);
            },
            Patch::Text(text_patch) => {
                let (path, index, remove, add) =
                    (&text_patch.path, &text_patch.index, &text_patch.remove, &text_patch.add);
                let (atom, field, _) = self.patch_field(path, |b| matches!(b, SpecBack::String(_)))?;
                let text = self.document.document_primitive(atom, &field);
                if index + remove > text.len() || !text.is_char_boundary(*index) ||
                    !text.is_char_boundary(index + remove) {
                    return Err(format!("{} has no text {} to {}", path_format(path), index, index + remove));
                }
                self.change_primitive(atom, &field, *index, *remove, add);
                return Ok(PatchApplied::Done);
            },
            Patch::Key(key_patch) => {
                let (path, index, key) = (&key_patch.path, &key_patch.index, &key_patch.key);
                let (atom, field, _) = self.patch_field(path, |b| matches!(b, SpecBack::Record(_)))?;
                let Some(Field::Array(elements)) = self.document.document_atom(atom).fields.get(&field) else {
                    unreachable!();
                };
                let Some(pair) = elements.get(*index).copied() else {
                    return Err(format!("{} has no entry {}", path_format(path), index));
                };
                let SpecBack::Pair(spec) =
                    &self.syntax.syntax_type(self.document.document_atom(pair).type_).back else {
                        return Err(format!("Entry {} of {} isn't a key/value pair", index, path_format(path)));
                    };
                let SpecBack::String(key_field) = &*spec.key else {
                    return Err(format!("Entry {} of {} has a fixed key", index, path_format(path)));
                };
                let key_field = key_field.id.clone();
                let length = self.document.document_primitive(pair, &key_field).len();
                self.change_primitive(pair, &key_field, 0, length, key);
                return Ok(PatchApplied::Done);
            },
            Patch::Set(set) => match &set.target {
                SetTarget::Document => return Ok(PatchApplied::Reload(set.value.clone())),
                SetTarget::Atom(atom_target) => {
                    let path = &set.path;
                    let atoms: Vec<AtomId> =
                        back_locations(&self.syntax, &self.document, path).into_iter().filter_map(|l| match l {
                            BackLocation::Atom(a) => Some(a),
                            BackLocation::Field(_) => None,
                        }).collect();
                    let Some(old) = atoms.get(atom_target.skip).copied() else {
                        return Err(format!("No atom at {}", path_format(path)));
                    };
                    let Some(parent) = self.document.document_atom(old).parent.clone() else {
                        return Err(format!("The atom at {} has no parent", path_format(path)));
                    };
                    let back = &self.syntax.syntax_type(self.document.document_atom(parent.atom).type_).back;
                    let Some(SpecBack::Atom(f)) = back_of_field(back, &parent.field) else {
                        return Err(format!("The atom at {} isn't in an atom field", path_format(path)));
                    };
                    let group = f.type_.clone();
                    let new = self.patch_match(&group, None, &set.value)?;
                    self.change_atom(parent.atom, &parent.field, new);
                    return Ok(PatchApplied::Done);
                },
                SetTarget::Field => {
                    let (path, value) = (&set.path, &set.value);
                    let (atom, field, _) =
                        self.patch_field(
                            path,
                            |b| matches!(b, SpecBack::Number(_) | SpecBack::Literal(_) | SpecBack::Optional(_)),
                        )?;
                    let back = &self.syntax.syntax_type(self.document.document_atom(atom).type_).back;
                    match back_of_field(back, &field) {
                        Some(SpecBack::Optional(f)) => {
                            let (some_key, none_key, group) =
                                (f.some_key.clone(), f.none_key.clone(), f.element.clone());
                            let Value::Object(o) = value else {
                                return Err(format!("{} must be an object", path_format(path)));
                            };
                            let new = match (o.get(&some_key), o.get(&none_key)) {
                                (Some(v), None) if o.len() == 1 => vec![self.patch_match(&group, None, v)?],
                                (None, Some(Value::Null)) if o.len() == 1 => vec![],
                                _ => return Err(
                                    format!(
                                        "{} must be {{{}: ...}} or {{{}: null}}",
                                        path_format(path),
                                        some_key,
                                        none_key
                                    ),
                                ),
                            };
                            let length = self.array_field_len(atom, &field);
                            self.change_array(atom, &field, 0, length, new);
                        },
                        Some(back @ (SpecBack::Number(_) | SpecBack::Literal(_))) => {
                            let number = matches!(back, SpecBack::Number(_));
                            let text =
                                literal_field_text(
                                    value,
                                    number,
                                ).ok_or_else(
                                    || format!("{} isn't a valid value for the field at {}", value, path_format(path)),
                                )?;
                            let length = self.document.document_primitive(atom, &field).len();
                            self.change_primitive(atom, &field, 0, length, &text);
                        },
                        _ => unreachable!(),
                    }
                    return Ok(PatchApplied::Done);
                },
            },
        }
    }

    fn patch_field(
        &self,
        path: &[Segment],
        want: impl Fn(&SpecBack) -> bool,
    ) -> Result<(AtomId, String, usize), String> {
        for location in back_locations(&self.syntax, &self.document, path) {
            let BackLocation::Field(location) = location else {
                continue;
            };
            let back = &self.syntax.syntax_type(self.document.document_atom(location.atom).type_).back;
            if back_of_field(back, &location.field).is_some_and(&want) {
                return Ok((location.atom, location.field, location.offset));
            }
        }
        return Err(format!("No field of the right kind at {}", path_format(path)));
    }

    fn patch_match(&mut self, group: &str, key: Option<&str>, value: &Value) -> Result<AtomId, String> {
        let syntax = self.syntax.clone();
        let matched = match key {
            Some(key) => match_pair_into(&syntax, &mut self.document, group, key, value),
            None => match_group_into(&syntax, &mut self.document, group, value),
        };
        let atom = matched.map_err(|e| format!("The value doesn't fit there:\n{}", e.mismatch_format()))?;
        self.atom_visual.resize(self.document.atoms.len(), None);
        self.ids_take_existing(atom);
        return Ok(atom);
    }
}
