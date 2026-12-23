#[cfg(test)]
mod tests {
    use {
        serde_json::{
            Value,
            json,
        },
        super::merge_documents,
    };

    fn base() -> Value {
        return doc(json!([{
            "id": 1,
            "x": 1
        }, {
            "id": 2,
            "x": 2
        }]));
    }

    fn conflict_ids(base: &Value, ours: &Value, theirs: &Value) -> Vec<Option<i64>> {
        return merge_documents(Some("id"), base, ours, theirs).unwrap_err().into_iter().map(|c| c.id).collect();
    }

    fn doc(body: Value) -> Value {
        return json!({
            "id": 0,
            "name": "root",
            "body": body
        });
    }

    #[test]
    fn merge_conflicting_change() {
        let ours = doc(json!([{
            "id": 1,
            "x": 10
        }, {
            "id": 2,
            "x": 2
        }]));
        let theirs = doc(json!([{
            "id": 1,
            "x": 20
        }, {
            "id": 2,
            "x": 2
        }]));
        let conflicts = merge_documents(Some("id"), &base(), &ours, &theirs).unwrap_err();
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].id, Some(1));
        assert_eq!(conflicts[0].base, Some(json!({
            "id": 1,
            "x": 1
        })));
        assert_eq!(conflicts[0].ours, Some(json!({
            "id": 1,
            "x": 10
        })));
        assert_eq!(conflicts[0].theirs, Some(json!({
            "id": 1,
            "x": 20
        })));
    }

    #[test]
    fn merge_delete_nested_vs_unchanged() {
        let base = doc(json!([{
            "id": 1,
            "x": {
                "id": 3,
                "y":[{
                    "id": 4
                }]
            }
        }]));
        let ours = doc(json!([]));
        let theirs = doc(json!([{
            "id": 1,
            "x": {
                "id": 3,
                "y":[{
                    "id": 4,
                    "z": 1
                }]
            }
        }]));
        assert_eq!(merge_documents(Some("id"), &base, &ours, &base).unwrap(), ours);
        assert_eq!(conflict_ids(&base, &ours, &theirs), vec![Some(4)]);
    }

    #[test]
    fn merge_delete_vs_change() {
        let ours = doc(json!([{
            "id": 1,
            "x": 1
        }]));
        let theirs = doc(json!([{
            "id": 1,
            "x": 1
        }, {
            "id": 2,
            "x": 20
        }]));
        assert_eq!(conflict_ids(&base(), &ours, &theirs), vec![Some(2)]);
        assert_eq!(conflict_ids(&base(), &theirs, &ours), vec![Some(2)]);
    }

    #[test]
    fn merge_delete_vs_unchanged() {
        let ours = doc(json!([{
            "id": 1,
            "x": 1
        }]));
        assert_eq!(merge_documents(Some("id"), &base(), &ours, &base()).unwrap(), ours);
        assert_eq!(merge_documents(Some("id"), &base(), &base(), &ours).unwrap(), ours);
    }

    #[test]
    fn merge_disjoint_changes() {
        let ours = doc(json!([{
            "id": 1,
            "x": 10
        }, {
            "id": 2,
            "x": 2
        }]));
        let theirs = doc(json!([{
            "id": 1,
            "x": 1
        }, {
            "id": 2,
            "x": 20,
            "y": true
        }]));
        assert_eq!(merge_documents(Some("id"), &base(), &ours, &theirs).unwrap(), doc(json!([{
            "id": 1,
            "x": 10
        }, {
            "id": 2,
            "x": 20,
            "y": true
        }])));
    }

    #[test]
    fn merge_id_collision() {
        let ours = doc(json!([{
            "id": 1,
            "x": 1
        }, {
            "id": 2,
            "x": 2
        }, {
            "id": 3,
            "x": "ours"
        }]));
        let theirs = doc(json!([{
            "id": 1,
            "x": 1
        }, {
            "id": 2,
            "x": 2
        }, {
            "id": 3,
            "x": "theirs"
        }]));
        assert_eq!(merge_documents(Some("id"), &base(), &ours, &theirs).unwrap(), doc(json!([{
            "id": 1,
            "x": 1
        }, {
            "id": 2,
            "x": 2
        }, {
            "id": 3,
            "x": "ours"
        }, {
            "id": 4,
            "x": "theirs"
        }])));
    }

    #[test]
    fn merge_identical_insertion() {
        let both = doc(json!([{
            "id": 1,
            "x": 1
        }, {
            "id": 3,
            "x": 3
        }, {
            "id": 2,
            "x": 2
        }]));
        assert_eq!(merge_documents(Some("id"), &base(), &both, &both.clone()).unwrap(), both);
        let theirs = doc(json!([{
            "id": 1,
            "x": 1
        }, {
            "id": 2,
            "x": 2
        }, {
            "id": 3,
            "x": 3
        }]));
        let merged = merge_documents(Some("id"), &base(), &both, &theirs).unwrap();
        assert_eq!(merged["body"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn merge_insert_beside_deletion() {
        let ours = doc(json!([{
            "id": 2,
            "x": 2
        }]));
        let theirs = doc(json!([{
            "id": 1,
            "x": 1
        }, {
            "id": 3,
            "x": 3
        }, {
            "id": 2,
            "x": 2
        }]));
        assert_eq!(merge_documents(Some("id"), &base(), &ours, &theirs).unwrap(), doc(json!([{
            "id": 3,
            "x": 3
        }, {
            "id": 2,
            "x": 2
        }])));
    }

    #[test]
    fn merge_insertions_same_parent() {
        let ours = doc(json!([{
            "id": 1,
            "x": 1
        }, {
            "id": 3,
            "x": 3
        }, {
            "id": 2,
            "x": 2
        }]));
        let theirs = doc(json!([{
            "id": 5,
            "x": 5
        }, {
            "id": 1,
            "x": 1
        }, {
            "id": 4,
            "x": 4
        }, {
            "id": 2,
            "x": 2
        }, {
            "id": 6,
            "x": 6
        }]));
        let merged = merge_documents(Some("id"), &base(), &ours, &theirs).unwrap();
        let order =
            merged["body"].as_array().unwrap().iter().map(|e| e["id"].as_i64().unwrap()).collect::<Vec<_>>();
        assert_eq!(order, vec![5, 1, 3, 4, 2, 6]);
    }

    #[test]
    fn merge_one_side() {
        let ours = doc(json!([{
            "id": 1,
            "x": 10
        }, {
            "id": 2,
            "x": 2
        }]));
        assert_eq!(merge_documents(Some("id"), &base(), &ours, &base()).unwrap(), ours);
        assert_eq!(merge_documents(Some("id"), &base(), &base(), &ours).unwrap(), ours);
    }

    #[test]
    fn merge_plain_json() {
        let base = json!({
            "a": 1,
            "b": 2,
            "c":[1, 2],
            "d": {
                "e": 1
            }
        });
        let ours = json!({
            "a": 10,
            "b": 2,
            "c":[1, 2],
            "d": {
                "e": 1,
                "f": 1
            }
        });
        let theirs = json!({
            "b": 20,
            "c":[1, 2],
            "d": {
                "e": 1,
                "g": 2
            },
            "h": null
        });
        assert_eq!(conflict_ids(&base, &ours, &theirs), vec![None]);
        let theirs = json!({
            "a": 1,
            "b": 20,
            "c":[1, 2, 3],
            "d": {
                "e": 1,
                "g": 2
            },
            "h": null
        });
        let merged = merge_documents(Some("id"), &base, &ours, &theirs).unwrap();
        assert_eq!(
            serde_json::to_string(&merged).unwrap(),
            r#"{"a":10,"b":20,"c":[1,2,3],"d":{"e":1,"f":1,"g":2},"h":null}"#
        );
        let ours = json!({
            "a": 1,
            "b": 2,
            "c":[0, 1, 2],
            "d": {
                "e": 1
            }
        });
        assert_eq!(conflict_ids(&base, &ours, &theirs), vec![None]);
    }

    #[test]
    fn merge_reorder_conflict() {
        let swapped = json!([{
            "id": 2,
            "x": 2
        }, {
            "id": 1,
            "x": 1
        }]);
        let ours = doc(swapped.clone());
        assert_eq!(merge_documents(Some("id"), &base(), &ours, &base()).unwrap(), ours);
        let three = json!([{
            "id": 1,
            "x": 1
        }, {
            "id": 2,
            "x": 2
        }, {
            "id": 3,
            "x": 3
        }]);
        let theirs = doc(json!([{
            "id": 1,
            "x": 1
        }, {
            "id": 3,
            "x": 3
        }, {
            "id": 2,
            "x": 2
        }]));
        let ours = doc(json!([{
            "id": 2,
            "x": 2
        }, {
            "id": 1,
            "x": 1
        }, {
            "id": 3,
            "x": 3
        }]));
        assert_eq!(conflict_ids(&doc(three), &ours, &theirs), vec![Some(0)]);
    }

    #[test]
    fn merge_same_change() {
        let changed = doc(json!([{
            "id": 1,
            "x": 10
        }, {
            "id": 2,
            "x": 2
        }]));
        assert_eq!(merge_documents(Some("id"), &base(), &changed, &changed).unwrap(), changed);
    }
}

use {
    serde_json::{
        Map,
        Value,
        json,
    },
    std::collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
};

pub fn merge_documents(
    key: Option<&str>,
    base: &Value,
    ours: &Value,
    theirs: &Value,
) -> Result<Value, Vec<MergeConflict>> {
    struct MergeSide {
        document: Value,
        elements: BTreeMap<i64, Value>,
        root: Value,
        shells: BTreeMap<i64, Value>,
    }

    fn merge_side(key: Option<&str>, document: Value, duplicates: &mut BTreeSet<i64>) -> MergeSide {
        fn merge_elements(
            key: Option<&str>,
            value: &Value,
            elements: &mut BTreeMap<i64, Value>,
            duplicates: &mut BTreeSet<i64>,
        ) {
            if let Some(id) = merge_element_id(key, value) {
                if elements.insert(id, value.clone()).is_some() {
                    duplicates.insert(id);
                }
            }
            match value {
                Value::Object(o) => {
                    for v in o.values() {
                        merge_elements(key, v, elements, duplicates);
                    }
                },
                Value::Array(a) => {
                    for v in a {
                        merge_elements(key, v, elements, duplicates);
                    }
                },
                _ => { },
            }
        }

        fn merge_split(key: Option<&str>, value: &Value, top: bool, shells: &mut BTreeMap<i64, Value>) -> Value {
            if !top {
                if let Some(id) = merge_element_id(key, value) {
                    let shell = merge_split(key, value, true, shells);
                    shells.insert(id, shell);
                    return merge_placeholder(key, id);
                }
            }
            match value {
                Value::Object(o) => {
                    return Value::Object(
                        o.iter().map(|(k, v)| (k.clone(), merge_split(key, v, false, shells))).collect(),
                    );
                },
                Value::Array(a) => return Value::Array(
                    a.iter().map(|v| merge_split(key, v, false, shells)).collect(),
                ),
                other => return other.clone(),
            }
        }

        let mut elements = BTreeMap::new();
        merge_elements(key, &document, &mut elements, duplicates);
        let mut shells = BTreeMap::new();
        let root = merge_split(key, &document, false, &mut shells);
        return MergeSide {
            document: document,
            elements: elements,
            shells: shells,
            root: root,
        };
    }

    let mut duplicates = BTreeSet::new();
    let base = merge_side(key, base.clone(), &mut duplicates);
    let ours = merge_side(key, ours.clone(), &mut duplicates);
    let mut theirs = merge_side(key, theirs.clone(), &mut duplicates);
    let mut conflicts = duplicates.into_iter().map(Some).collect::<BTreeSet<_>>();
    let mut root = None;
    let mut merged = BTreeMap::new();
    if conflicts.is_empty() {
        let mut next =
            [&base, &ours, &theirs]
                .iter()
                .filter_map(|side| side.elements.keys().last())
                .max()
                .map_or(0, |id| id + 1);
        let mut renumber = HashMap::new();
        for (id, value) in &theirs.elements {
            if !base.elements.contains_key(id) && ours.elements.get(id).is_some_and(|o| o != value) {
                renumber.insert(*id, next);
                next += 1;
            }
        }
        if !renumber.is_empty() {
            fn merge_renumber(key: Option<&str>, value: &mut Value, renumber: &HashMap<i64, i64>) {
                if let Some(fresh) = merge_element_id(key, value).and_then(|id| renumber.get(&id)) {
                    value[key.expect("an element id was read with this key")] = json!(fresh);
                }
                match value {
                    Value::Object(o) => {
                        for v in o.values_mut() {
                            merge_renumber(key, v, renumber);
                        }
                    },
                    Value::Array(a) => {
                        for v in a {
                            merge_renumber(key, v, renumber);
                        }
                    },
                    _ => { },
                }
            }

            let mut document = theirs.document;
            merge_renumber(key, &mut document, &renumber);
            theirs = merge_side(key, document, &mut BTreeSet::new());
        }
        match merge_value(key, &base.root, &ours.root, &theirs.root, false) {
            Ok(r) => root = Some(r),
            Err(()) => {
                conflicts.insert(None);
            },
        }
        let ids =
            base
                .shells
                .keys()
                .chain(ours.shells.keys())
                .chain(theirs.shells.keys())
                .copied()
                .collect::<BTreeSet<_>>();
        for id in ids {
            match merge_option(key, base.shells.get(&id), ours.shells.get(&id), theirs.shells.get(&id), true) {
                Ok(Some(shell)) => {
                    merged.insert(id, shell);
                },
                Ok(None) => { },
                Err(()) => {
                    conflicts.insert(Some(id));
                },
            }
        }
    }
    if let (true, Some(root)) = (conflicts.is_empty(), root) {
        fn merge_rebuild(
            key: Option<&str>,
            value: &Value,
            top: bool,
            merged: &BTreeMap<i64, Value>,
            used: &mut HashSet<i64>,
            conflicts: &mut BTreeSet<Option<i64>>,
        ) -> Value {
            if !top {
                if let Some(id) = merge_element_id(key, value) {
                    let shell = match merged.get(&id) {
                        Some(shell) if used.insert(id) => shell,
                        _ => {
                            conflicts.insert(Some(id));
                            return value.clone();
                        },
                    };
                    return merge_rebuild(key, shell, true, merged, used, conflicts);
                }
            }
            match value {
                Value::Object(o) => {
                    return Value::Object(
                        o
                            .iter()
                            .map(|(k, v)| (k.clone(), merge_rebuild(key, v, false, merged, used, conflicts)))
                            .collect(),
                    );
                },
                Value::Array(a) => {
                    return Value::Array(
                        a.iter().map(|v| merge_rebuild(key, v, false, merged, used, conflicts)).collect(),
                    );
                },
                other => return other.clone(),
            }
        }

        let mut used = HashSet::new();
        let document = merge_rebuild(key, &root, false, &merged, &mut used, &mut conflicts);
        conflicts.extend(merged.keys().filter(|id| !used.contains(*id)).map(|id| Some(*id)));
        if conflicts.is_empty() {
            return Ok(document);
        }
    }
    let full = |side: &MergeSide, id: Option<i64>| match id {
        Some(id) => side.elements.get(&id).cloned(),
        None => Some(side.document.clone()),
    };
    return Err(conflicts.into_iter().map(|id| MergeConflict {
        id: id,
        base: full(&base, id),
        ours: full(&ours, id),
        theirs: full(&theirs, id),
    }).collect());
}

fn merge_element_id(key: Option<&str>, value: &Value) -> Option<i64> {
    return value.as_object()?.get(key?)?.as_i64().filter(|id| *id >= 0);
}

fn merge_option(
    key: Option<&str>,
    base: Option<&Value>,
    ours: Option<&Value>,
    theirs: Option<&Value>,
    top: bool,
) -> Result<Option<Value>, ()> {
    if ours == theirs || base == theirs {
        return Ok(ours.cloned());
    }
    if base == ours {
        return Ok(theirs.cloned());
    }
    match (base, ours, theirs) {
        (Some(base), Some(ours), Some(theirs)) => return merge_value(key, base, ours, theirs, top).map(Some),
        _ => return Err(()),
    }
}

fn merge_placeholder(key: Option<&str>, id: i64) -> Value {
    let mut placeholder = Map::new();
    placeholder.insert(key.expect("an element id was read with this key").to_string(), json!(id));
    return Value::Object(placeholder);
}

fn merge_value(key: Option<&str>, base: &Value, ours: &Value, theirs: &Value, top: bool) -> Result<Value, ()> {
    if ours == theirs || base == theirs {
        return Ok(ours.clone());
    }
    if base == ours {
        return Ok(theirs.clone());
    }
    if !top && [base, ours, theirs].iter().any(|v| merge_element_id(key, v).is_some()) {
        return Err(());
    }
    match (base, ours, theirs) {
        (Value::Object(base), Value::Object(ours), Value::Object(theirs)) => {
            let mut out = Map::new();
            for entry in ours.keys().chain(theirs.keys().filter(|k| !ours.contains_key(*k))) {
                if let Some(v) = merge_option(key, base.get(entry), ours.get(entry), theirs.get(entry), false)? {
                    out.insert(entry.clone(), v);
                }
            }
            return Ok(Value::Object(out));
        },
        (Value::Array(base), Value::Array(ours), Value::Array(theirs)) => {
            let ids =
                |a: &Vec<Value>| a.iter().map(|v| merge_element_id(key, v)).collect::<Option<Vec<i64>>>();
            let (Some(base), Some(ours), Some(theirs)) = (ids(base), ids(ours), ids(theirs)) else {
                return Err(());
            };
            let base_set = base.iter().copied().collect::<HashSet<_>>();
            let survives = |id: &i64| base_set.contains(id) && ours.contains(id) && theirs.contains(id);
            let surviving = |a: &Vec<i64>| a.iter().copied().filter(survives).collect::<Vec<_>>();
            let (order_base, order_ours, order_theirs) = (surviving(&base), surviving(&ours), surviving(&theirs));
            let order = if order_ours == order_theirs || order_base == order_theirs {
                order_ours
            } else if order_base == order_ours {
                order_theirs
            } else {
                return Err(());
            };
            let mut groups = HashMap::<Option<i64>, Vec<i64>>::new();
            let mut placed = HashSet::new();
            for side in [&ours, &theirs] {
                let mut anchor = None;
                for id in side {
                    if base_set.contains(id) {
                        if survives(id) {
                            anchor = Some(*id);
                        }
                    } else if placed.insert(*id) {
                        groups.entry(anchor).or_default().push(*id);
                    }
                }
            }
            let mut out = groups.remove(&None).unwrap_or_default();
            for id in order {
                out.push(id);
                out.extend(groups.remove(&Some(id)).unwrap_or_default());
            }
            return Ok(Value::Array(out.into_iter().map(|id| merge_placeholder(key, id)).collect()));
        },
        _ => return Err(()),
    }
}

#[derive(Debug)]
pub struct MergeConflict {
    pub base: Option<Value>,
    pub id: Option<i64>,
    pub ours: Option<Value>,
    pub theirs: Option<Value>,
}
