use {
    crate::{
        Loaded,
        reference_at,
    },
    loga::ea,
    merman_core::reference::Segment,
    serde_json::Value,
    std::{
        collections::{
            HashMap,
            HashSet,
        },
        hash::{
            BuildHasher,
            Hash,
            Hasher,
        },
    },
};

pub fn diff_documents<'v>(la: &Loaded, a: &'v Value, lb: &Loaded, b: &'v Value) -> Result<Vec<Value>, loga::Error> {
    struct Shapes<'k> {
        hasher: std::hash::RandomState,
        hashes: HashMap<usize, u64>,
        id_key: Option<&'k str>,
        opaque: HashSet<usize>,
    }

    fn is_id(shapes: &Shapes, holder: &Value, key: &str) -> bool {
        return shapes.id_key == Some(key) && !shapes.opaque.contains(&(holder as *const Value as usize));
    }

    fn node_id(shapes: &Shapes, value: &Value) -> Option<i64> {
        if shapes.opaque.contains(&(value as *const Value as usize)) {
            return None;
        }
        return value.as_object()?.get(shapes.id_key?)?.as_i64();
    }

    fn shape_hash(shapes: &mut Shapes, value: &Value) -> u64 {
        let mut hasher = shapes.hasher.build_hasher();
        match value {
            Value::Object(o) => {
                0u8.hash(&mut hasher);
                for (k, v) in o {
                    if is_id(shapes, value, k) {
                        continue;
                    }
                    k.hash(&mut hasher);
                    shape_hash(shapes, v).hash(&mut hasher);
                }
            },
            Value::Array(a) => {
                1u8.hash(&mut hasher);
                for v in a {
                    shape_hash(shapes, v).hash(&mut hasher);
                }
            },
            other => {
                2u8.hash(&mut hasher);
                other.to_string().hash(&mut hasher);
            },
        }
        let hash = hasher.finish();
        shapes.hashes.insert(value as *const Value as usize, hash);
        return hash;
    }

    #[derive(Clone)]
    struct Place {
        path: Vec<Segment>,
        range: Option<(usize, usize)>,
    }

    struct ChangeRemoved<'a> {
        place: Place,
        value: &'a Value,
    }

    struct ChangeAdded<'a> {
        place: Place,
        value: &'a Value,
    }

    struct ChangeChanged {
        a: Place,
        b: Place,
    }

    struct ChangeMoved {
        a: Place,
        b: Place,
    }

    enum Change<'a> {
        Added(ChangeAdded<'a>),
        Changed(ChangeChanged),
        Moved(ChangeMoved),
        Removed(ChangeRemoved<'a>),
    }

    fn place(path: &[Segment], range: Option<(usize, usize)>) -> Place {
        return Place {
            path: path.to_vec(),
            range: range,
        };
    }

    struct Entry<'v> {
        change: Change<'v>,
        hidden: bool,
        nested: Vec<usize>,
    }

    if la.keys.id != lb.keys.id {
        return Err(
            loga::err_with(
                "The files' syntaxes keep ids under different keys, so their elements can't be compared",
                ea!(a = la.file.display(), b = lb.file.display()),
            ),
        );
    }
    let mut shapes = Shapes {
        hasher: std::hash::RandomState::new(),
        hashes: HashMap::new(),
        id_key: la.keys.id.as_deref(),
        opaque: la.keys.element_keys_opaque(a).into_iter().chain(lb.keys.element_keys_opaque(b)).collect(),
    };
    shape_hash(&mut shapes, a);
    shape_hash(&mut shapes, b);
    let shapes = shapes;
    let mut arena: Vec<Entry<'v>> = vec![];
    let walk_into = |arena: &mut Vec<Entry<'v>>, a: &'v Value, b: &'v Value, pa: &Place, pb: &Place| -> Vec<usize> {
        struct Walk<'v, 's, 'k> {
            out: Vec<Change<'v>>,
            shapes: &'s Shapes<'k>,
        }

        fn diff_walk<
            'v,
        >(walk: &mut Walk<'v, '_, '_>, a: &'v Value, b: &'v Value, pa: &mut Vec<Segment>, pb: &mut Vec<Segment>) {
            let shapes = walk.shapes;
            let hash = |v: &Value| shapes.hashes[&(v as *const Value as usize)];
            if hash(a) == hash(b) {
                return;
            }
            match (a, b) {
                (Value::Object(oa), Value::Object(ob)) if {
                    let keys = |holder: &Value, o: &serde_json::Map<String, Value>| {
                        return o.keys().filter(|k| !is_id(shapes, holder, k)).cloned().collect::<Vec<_>>();
                    };
                    keys(a, oa) == keys(b, ob)
                } => {
                    for (k, va) in oa {
                        if is_id(shapes, a, k) {
                            continue;
                        }
                        pa.push(Segment::Key(k.clone()));
                        pb.push(Segment::Key(k.clone()));
                        diff_walk(walk, va, &ob[k.as_str()], pa, pb);
                        pa.pop();
                        pb.pop();
                    }
                },
                (Value::Array(xa), Value::Array(xb)) => {
                    let ids = |x: &Vec<Value>| x.iter().map(|v| node_id(shapes, v)).collect::<Vec<_>>();
                    let (ia, ib) = (ids(xa), ids(xb));
                    let ib_set = ib.iter().flatten().copied().collect::<std::collections::HashSet<_>>();
                    let shared = ia.iter().flatten().filter(|i| ib_set.contains(i)).count();
                    let by_id =
                        ia.iter().chain(&ib).all(|i| i.is_some()) && shared * 2 >= xa.len().min(xb.len()) &&
                            shared > 0;
                    let ha = if by_id {
                        ia.iter().map(|i| i.unwrap() as u64).collect::<Vec<_>>()
                    } else {
                        xa.iter().map(hash).collect::<Vec<_>>()
                    };
                    let hb = if by_id {
                        ib.iter().map(|i| i.unwrap() as u64).collect::<Vec<_>>()
                    } else {
                        xb.iter().map(hash).collect::<Vec<_>>()
                    };
                    let mut equal_pairs = vec![];
                    let mut prefix = 0;
                    while prefix < ha.len() && prefix < hb.len() && ha[prefix] == hb[prefix] {
                        equal_pairs.push((prefix, prefix));
                        prefix += 1;
                    }
                    let mut suffix = 0;
                    while suffix < ha.len() - prefix && suffix < hb.len() - prefix &&
                        ha[ha.len() - 1 - suffix] == hb[hb.len() - 1 - suffix] {
                        equal_pairs.push((ha.len() - 1 - suffix, hb.len() - 1 - suffix));
                        suffix += 1;
                    }
                    let (ma, mb) = (&ha[prefix .. ha.len() - suffix], &hb[prefix .. hb.len() - suffix]);
                    if (ma.len() + 1) * (mb.len() + 1) > 16_000_000 {
                        walk.out.push(Change::Changed(ChangeChanged {
                            a: place(pa, Some((prefix, prefix + ma.len()))),
                            b: place(pb, Some((prefix, prefix + mb.len()))),
                        }));
                        if by_id {
                            for (ea, eb) in equal_pairs {
                                pa.push(Segment::Index(ea));
                                pb.push(Segment::Index(eb));
                                diff_walk(walk, &xa[ea], &xb[eb], pa, pb);
                                pa.pop();
                                pb.pop();
                            }
                        }
                        return;
                    }
                    let mut table = vec![
                        0u32;
                        (ma.len() + 1) * (mb.len() + 1)
                    ];
                    let width = mb.len() + 1;
                    for i in (0 .. ma.len()).rev() {
                        for j in (0 .. mb.len()).rev() {
                            table[i * width + j] = if ma[i] == mb[j] {
                                table[(i + 1) * width + j + 1] + 1
                            } else {
                                table[(i + 1) * width + j].max(table[i * width + j + 1])
                            };
                        }
                    }
                    let (mut i, mut j) = (0, 0);
                    let mut pending_a = vec![];
                    let mut pending_b = vec![];
                    let flush =
                        |
                            walk: &mut Walk<'v, '_, '_>,
                            pending_a: &mut Vec<usize>,
                            pending_b: &mut Vec<usize>,
                            pa: &mut Vec<Segment>,
                            pb: &mut Vec<Segment>,
                        | {
                            const DIFF_SHALLOW: usize = 4;

                            fn shallow_hash(shapes: &Shapes, value: &Value, depth: usize) -> u64 {
                                let mut hasher = shapes.hasher.build_hasher();
                                match value {
                                    Value::Object(o) => {
                                        0u8.hash(&mut hasher);
                                        for (k, v) in o {
                                            if is_id(shapes, value, k) {
                                                continue;
                                            }
                                            k.hash(&mut hasher);
                                            if depth > 0 {
                                                shallow_hash(shapes, v, depth - 1).hash(&mut hasher);
                                            }
                                        }
                                    },
                                    Value::Array(a) => {
                                        1u8.hash(&mut hasher);
                                        if depth > 0 {
                                            for v in a {
                                                shallow_hash(shapes, v, depth - 1).hash(&mut hasher);
                                            }
                                        }
                                    },
                                    Value::String(text) => {
                                        2u8.hash(&mut hasher);
                                        text.hash(&mut hasher);
                                    },
                                    other => {
                                        3u8.hash(&mut hasher);
                                        other.to_string().hash(&mut hasher);
                                    },
                                }
                                return hasher.finish();
                            }

                            let shallow_a =
                                pending_a
                                    .iter()
                                    .map(|k| shallow_hash(shapes, &xa[prefix + k], DIFF_SHALLOW))
                                    .collect::<Vec<_>>();
                            let shallow_b =
                                pending_b
                                    .iter()
                                    .map(|k| shallow_hash(shapes, &xb[prefix + k], DIFF_SHALLOW))
                                    .collect::<Vec<_>>();
                            let mut used_b = vec![
                                false;
                                pending_b.len()
                            ];
                            let mut from = 0;
                            for (ka, sha) in shallow_a.iter().enumerate() {
                                let id_a = node_id(shapes, &xa[prefix + pending_a[ka]]);
                                let by_id = id_a.and_then(|id| (0 .. pending_b.len()).find(|kb| {
                                    return !used_b[*kb] &&
                                        node_id(shapes, &xb[prefix + pending_b[*kb]]) == Some(id);
                                }));
                                let found =
                                    by_id.or_else(
                                        || (from ..
                                            pending_b.len()).find(|kb| !used_b[*kb] && shallow_b[*kb] == *sha),
                                    );
                                match found {
                                    Some(kb) => {
                                        used_b[kb] = true;
                                        from = kb + 1;
                                        pa.push(Segment::Index(prefix + pending_a[ka]));
                                        pb.push(Segment::Index(prefix + pending_b[kb]));
                                        diff_walk(
                                            walk,
                                            &xa[prefix + pending_a[ka]],
                                            &xb[prefix + pending_b[kb]],
                                            pa,
                                            pb,
                                        );
                                        pa.pop();
                                        pb.pop();
                                    },
                                    None => {
                                        pa.push(Segment::Index(prefix + pending_a[ka]));
                                        walk.out.push(Change::Removed(ChangeRemoved {
                                            place: place(pa, None),
                                            value: &xa[prefix + pending_a[ka]],
                                        }));
                                        pa.pop();
                                    },
                                }
                            }
                            for (kb, used) in used_b.iter().enumerate() {
                                if *used {
                                    continue;
                                }
                                pb.push(Segment::Index(prefix + pending_b[kb]));
                                walk.out.push(Change::Added(ChangeAdded {
                                    place: place(pb, None),
                                    value: &xb[prefix + pending_b[kb]],
                                }));
                                pb.pop();
                            }
                            pending_a.clear();
                            pending_b.clear();
                        };
                    while i < ma.len() || j < mb.len() {
                        if i < ma.len() && j < mb.len() && ma[i] == mb[j] {
                            flush(walk, &mut pending_a, &mut pending_b, pa, pb);
                            equal_pairs.push((prefix + i, prefix + j));
                            i += 1;
                            j += 1;
                        } else if j >= mb.len() ||
                            (i < ma.len() && table[(i + 1) * width + j] >= table[i * width + j + 1]) {
                            pending_a.push(i);
                            i += 1;
                        } else {
                            pending_b.push(j);
                            j += 1;
                        }
                    }
                    flush(walk, &mut pending_a, &mut pending_b, pa, pb);
                    if by_id {
                        equal_pairs.sort();
                        for (ea, eb) in equal_pairs {
                            pa.push(Segment::Index(ea));
                            pb.push(Segment::Index(eb));
                            diff_walk(walk, &xa[ea], &xb[eb], pa, pb);
                            pa.pop();
                            pb.pop();
                        }
                    }
                },
                _ => {
                    walk.out.push(Change::Changed(ChangeChanged {
                        a: place(pa, None),
                        b: place(pb, None),
                    }));
                },
            }
        }

        let mut walk = Walk {
            shapes: &shapes,
            out: vec![],
        };
        diff_walk(&mut walk, a, b, &mut pa.path.clone(), &mut pb.path.clone());
        let start = arena.len();
        arena.extend(walk.out.into_iter().map(|change| Entry {
            change: change,
            nested: vec![],
            hidden: false,
        }));
        return (start .. arena.len()).collect();
    };
    let roots = walk_into(&mut arena, a, b, &place(&[], None), &place(&[], None));
    loop {
        let mut added = HashMap::new();
        for (index, entry) in arena.iter().enumerate() {
            if let (false, Change::Added(change)) = (entry.hidden, &entry.change) {
                if let Some(id) = node_id(&shapes, change.value) {
                    added.entry(id).or_insert(index);
                }
            }
        }
        let mut pairs = vec![];
        for (index, entry) in arena.iter().enumerate() {
            if let (false, Change::Removed(removed)) = (entry.hidden, &entry.change) {
                if let Some(to) = node_id(&shapes, removed.value).and_then(|id| added.remove(&id)) {
                    pairs.push((index, to));
                }
            }
        }
        if pairs.is_empty() {
            break;
        }
        for (from, to) in pairs {
            let (Change::Removed(removed), Change::Added(added)) = (&arena[from].change, &arena[to].change) else {
                unreachable!();
            };
            let (pa, va, pb, vb) = (removed.place.clone(), removed.value, added.place.clone(), added.value);
            arena[from].hidden = true;
            let nested = walk_into(&mut arena, va, vb, &pa, &pb);
            arena[to].change = Change::Moved(ChangeMoved {
                a: pa,
                b: pb,
            });
            arena[to].nested = nested;
        }
    }
    let hash = |v: &Value| shapes.hashes[&(v as *const Value as usize)];
    let mut added = HashMap::<u64, Vec<usize>>::new();
    for (index, entry) in arena.iter().enumerate() {
        if let (false, Change::Added(change)) = (entry.hidden, &entry.change) {
            added.entry(hash(change.value)).or_default().push(index);
        }
    }
    for from in 0 .. arena.len() {
        let Change::Removed(removed) = &arena[from].change else {
            continue;
        };
        if arena[from].hidden {
            continue;
        }
        let Some(to) = added.get_mut(&hash(removed.value)).filter(|c| !c.is_empty()).map(|c| c.remove(0)) else {
            continue;
        };
        let Change::Added(change) = &arena[to].change else {
            unreachable!();
        };
        arena[to].change = Change::Moved(ChangeMoved {
            a: removed.place.clone(),
            b: change.place.clone(),
        });
        arena[from].hidden = true;
    }
    let mut out = vec![];
    let mut stack = roots.into_iter().rev().collect::<Vec<_>>();
    while let Some(index) = stack.pop() {
        let entry = &arena[index];
        if entry.hidden {
            continue;
        }
        let at_a = |p: &Place| Value::String(reference_at(la, &p.path, p.range).0);
        let at_b = |p: &Place| Value::String(reference_at(lb, &p.path, p.range).0);
        out.push(match &entry.change {
            Change::Removed(removed) => serde_json::json!({
                "change": "removed",
                "a": at_a(&removed.place)
            }),
            Change::Added(added) => serde_json::json!({
                "change": "added",
                "b": at_b(&added.place)
            }),
            Change::Changed(changed) => serde_json::json!({
                "change": "changed",
                "a": at_a(&changed.a),
                "b": at_b(&changed.b)
            }),
            Change::Moved(moved) => serde_json::json!({
                "change": "moved",
                "a": at_a(&moved.a),
                "b": at_b(&moved.b)
            }),
        });
        stack.extend(entry.nested.iter().rev());
    }
    return Ok(out);
}
