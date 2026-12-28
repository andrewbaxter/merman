use {
    crate::{
        spec::SpecBack,
        syntax::{
            GROUP_JSON,
            GROUP_JSON_PAIRS,
            Syntax,
        },
    },
    serde_json::Value,
    std::collections::{
        BTreeSet,
        HashSet,
    },
};

fn element_keys_chain<'a>(value: &'a Value, keys: &[String]) -> Option<&'a Value> {
    let mut at = value;
    for key in keys {
        at = at.as_object()?.get(key)?;
    }
    return Some(at);
}

fn element_keys_chain_mut<'a>(value: &'a mut Value, keys: &[String]) -> &'a mut Value {
    let mut at = value;
    for key in keys {
        at = at.as_object_mut().and_then(|o| o.get_mut(key)).expect("an annotation's keys were checked");
    }
    return at;
}

pub struct ElementKeys {
    pub annotations: Vec<ElementKeysAnnotation>,
    pub id: Option<String>,
}

impl ElementKeys {
    fn element_keys_annotation(&self, value: &Value) -> Option<&ElementKeysAnnotation> {
        self.element_keys_id(value)?;
        return self.annotations.iter().find(|a| {
            return element_keys_chain(value, &a.payload).is_some() &&
                a.child.as_ref().map_or(true, |child| element_keys_chain(value, child).is_some());
        });
    }

    pub fn element_keys_child<'a>(&self, value: &'a Value) -> Option<&'a Value> {
        let child = self.element_keys_annotation(value)?.child.as_ref()?;
        return element_keys_chain(value, child);
    }

    pub fn element_keys_id(&self, value: &Value) -> Option<i64> {
        return value.as_object()?.get(self.id.as_ref()?)?.as_i64();
    }

    pub fn element_keys_new(syntax: &Syntax) -> Result<ElementKeys, String> {
        let mut id_keys = BTreeSet::new();
        let mut other_keys = BTreeSet::new();
        let mut loose_id = false;
        let mut data_keys = false;
        let mut builtin = vec![syntax.type_json_root, syntax.type_gap, syntax.type_suffix_gap, syntax.type_gap_pair];
        builtin.extend(&syntax.groups[GROUP_JSON]);
        builtin.extend(&syntax.groups[GROUP_JSON_PAIRS]);
        let types =
            syntax
                .types
                .iter()
                .enumerate()
                .filter(|(id, _)| !builtin.contains(id))
                .map(|(_, t)| t)
                .collect::<Vec<_>>();
        let mut stack = types.iter().map(|t| &t.back).collect::<Vec<_>>();
        while let Some(spec) = stack.pop() {
            match spec {
                SpecBack::FixedRecord(entries) => {
                    for entry in entries {
                        match &entry.value {
                            Some(SpecBack::Id(_)) => {
                                id_keys.insert(entry.key.as_str());
                            },
                            Some(value) => {
                                other_keys.insert(entry.key.as_str());
                                stack.push(value);
                            },
                            None => {
                                other_keys.insert(entry.key.as_str());
                            },
                        }
                    }
                },
                SpecBack::FixedArray(elements) | SpecBack::FixedSubArray(elements) => {
                    for element in elements {
                        if let SpecBack::Id(_) = element {
                            loose_id = true;
                        }
                        stack.push(element);
                    }
                },
                SpecBack::Pair(pair) => {
                    for side in [&*pair.key, &*pair.value] {
                        if let SpecBack::Id(_) = side {
                            loose_id = true;
                        }
                        stack.push(side);
                    }
                },
                SpecBack::Record(_) => data_keys = true,
                _ => { },
            }
        }
        if loose_id {
            return Err(
                "The syntax has an id that isn't the value of a fixed record entry, so ids have no key".to_string(),
            );
        }
        let mut id_keys = id_keys.into_iter();
        let id = match id_keys.next() {
            Some(id) => {
                if let Some(second) = id_keys.next() {
                    return Err(format!("The syntax keeps ids under more than one key: {}, {}", id, second));
                }
                if other_keys.contains(id) {
                    return Err(format!("The syntax's id key `{}` also names entries that aren't ids", id));
                }
                if data_keys {
                    return Err(
                        format!(
                            "The syntax has ids (key `{}`) and records with data keys, so a data key could be read as an id",
                            id
                        ),
                    );
                }
                Some(id.to_string())
            },
            None => None,
        };
        let mut annotations = vec![];
        for t in types {
            fn keys_to(back: &SpecBack, field: &str, id_key: &str, top: bool) -> Option<Vec<String>> {
                let SpecBack::FixedRecord(entries) = back else {
                    return None;
                };
                if top && !entries.iter().any(|e| e.key == id_key && matches!(e.value, Some(SpecBack::Id(_)))) {
                    return None;
                }
                for entry in entries {
                    match &entry.value {
                        Some(SpecBack::Atom(a)) if a.id == field => return Some(vec![entry.key.clone()]),
                        Some(SpecBack::Array(a)) if a.id == field => return Some(vec![entry.key.clone()]),
                        Some(inner @ SpecBack::FixedRecord(_)) => {
                            if let Some(mut keys) = keys_to(inner, field, id_key, false) {
                                keys.insert(0, entry.key.clone());
                                return Some(keys);
                            }
                        },
                        _ => { },
                    }
                }
                return None;
            }

            let Some(field) = &t.annotation else {
                continue;
            };
            let Some(id_key) = &id else {
                return Err(format!("The type `{}` has annotations, but the syntax has no ids", t.id));
            };
            let unreachable = |field: &str| {
                return format!(
                    "The field `{}` of type `{}` isn't reached from the element's id through fixed record keys",
                    field,
                    t.id
                );
            };
            let payload = keys_to(&t.back, field, id_key, true).ok_or_else(|| unreachable(field))?;
            let child = match &t.transparent {
                Some(field) => Some(keys_to(&t.back, field, id_key, true).ok_or_else(|| unreachable(field))?),
                None => None,
            };
            annotations.push(ElementKeysAnnotation {
                child: child,
                payload: payload,
            });
        }
        return Ok(ElementKeys {
            annotations: annotations,
            id: id,
        });
    }

    pub fn element_keys_opaque(&self, root: &Value) -> HashSet<usize> {
        let mut out = HashSet::new();
        let mut stack = vec![root];
        while let Some(value) = stack.pop() {
            if out.contains(&(value as *const Value as usize)) {
                continue;
            }
            if let Some(annotation) = self.element_keys_annotation(value) {
                fn mark(value: &Value, out: &mut HashSet<usize>) {
                    out.insert(value as *const Value as usize);
                    match value {
                        Value::Object(o) => {
                            for v in o.values() {
                                mark(v, out);
                            }
                        },
                        Value::Array(a) => {
                            for v in a {
                                mark(v, out);
                            }
                        },
                        _ => { },
                    }
                }

                mark(element_keys_chain(value, &annotation.payload).unwrap(), &mut out);
            }
            match value {
                Value::Object(o) => stack.extend(o.values()),
                Value::Array(a) => stack.extend(a.iter()),
                _ => { },
            }
        }
        return out;
    }

    pub fn element_keys_seal(&self, value: &mut Value) {
        if let Some(annotation) = self.element_keys_annotation(value) {
            let payload = element_keys_chain_mut(value, &annotation.payload.clone());
            *payload = Value::String(payload.to_string());
        }
        match value {
            Value::Object(o) => {
                for v in o.values_mut() {
                    self.element_keys_seal(v);
                }
            },
            Value::Array(a) => {
                for v in a {
                    self.element_keys_seal(v);
                }
            },
            _ => { },
        }
    }

    pub fn element_keys_shape(&self, value: &Value) -> Value {
        fn shape(keys: &ElementKeys, opaque: &HashSet<usize>, value: &Value) -> Value {
            if opaque.contains(&(value as *const Value as usize)) {
                return value.clone();
            }
            if let Some(child) = keys.element_keys_child(value) {
                return shape(keys, opaque, child);
            }
            match value {
                Value::Object(o) => return Value::Object(
                    o
                        .iter()
                        .filter(|(k, _)| keys.id.as_deref() != Some(k.as_str()))
                        .map(|(k, v)| (k.clone(), shape(keys, opaque, v)))
                        .collect(),
                ),
                Value::Array(a) => return Value::Array(
                    a
                        .iter()
                        .filter(|v| !keys.element_keys_standalone(v))
                        .map(|v| shape(keys, opaque, v))
                        .collect(),
                ),
                other => return other.clone(),
            }
        }

        return shape(self, &self.element_keys_opaque(value), value);
    }

    pub fn element_keys_standalone(&self, value: &Value) -> bool {
        return self.element_keys_annotation(value).is_some_and(|a| a.child.is_none());
    }

    pub fn element_keys_unseal(&self, value: &mut Value) {
        if let Some(annotation) = self.element_keys_annotation(value) {
            let payload = element_keys_chain_mut(value, &annotation.payload.clone());
            let Value::String(text) = payload else {
                panic!("an annotation payload wasn't sealed");
            };
            *payload = serde_json::from_str(text).expect("a sealed payload is JSON text");
            return self.element_keys_unseal_under(value, &annotation.payload.clone());
        }
        match value {
            Value::Object(o) => {
                for v in o.values_mut() {
                    self.element_keys_unseal(v);
                }
            },
            Value::Array(a) => {
                for v in a {
                    self.element_keys_unseal(v);
                }
            },
            _ => { },
        }
    }

    fn element_keys_unseal_under(&self, value: &mut Value, payload: &[String]) {
        let Value::Object(o) = value else {
            return;
        };
        for (k, v) in o.iter_mut() {
            match payload.split_first() {
                Some((first, rest)) if first == k => {
                    if !rest.is_empty() {
                        self.element_keys_unseal_under(v, rest);
                    }
                },
                _ => self.element_keys_unseal(v),
            }
        }
    }
}

pub struct ElementKeysAnnotation {
    pub child: Option<Vec<String>>,
    pub payload: Vec<String>,
}
