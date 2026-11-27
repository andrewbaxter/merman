use {
    crate::{
        Loaded,
        locate_json,
    },
    merman_core::reference::Segment,
    serde_json::Value,
    std::{
        collections::HashMap,
        hash::{
            BuildHasher,
            Hash,
            Hasher,
        },
    },
};

const DIFF_SHALLOW: usize = 4;

pub struct Shapes {
    pub hasher: std::hash::RandomState,
    pub hashes: HashMap<usize, u64>,
}

pub fn shape_hash(shapes: &mut Shapes, value: &Value) -> u64 {
    let mut hasher = shapes.hasher.build_hasher();
    match value {
        Value::Object(o) => {
            0u8.hash(&mut hasher);
            for (k, v) in o {
                if k == "id" && v.is_i64() {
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

fn shallow_hash(shapes: &Shapes, value: &Value, depth: usize) -> u64 {
    let mut hasher = shapes.hasher.build_hasher();
    match value {
        Value::Object(o) => {
            0u8.hash(&mut hasher);
            for (k, v) in o {
                if k == "id" && v.is_i64() {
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

pub struct Side<'a> {
    pub loaded: &'a Loaded,
    pub path: Vec<Segment>,
}

fn reference(side: &Side, path: &[Segment], range: Option<(usize, usize)>) -> Value {
    return Value::String(locate_json(&side.loaded.syntax, &side.loaded.document, path, range).0);
}

pub fn diff_walk(shapes: &Shapes, a: &Value, b: &Value, sa: &mut Side, sb: &mut Side, out: &mut Vec<Value>) {
    let hash = |v: &Value| shapes.hashes[&(v as *const Value as usize)];
    if hash(a) == hash(b) {
        return;
    }
    match (a, b) {
        (Value::Object(oa), Value::Object(ob)) if {
            let keys = |o: &serde_json::Map<String, Value>| {
                return o
                    .iter()
                    .filter(|(k, v)| !(*k == "id" && v.is_i64()))
                    .map(|(k, _)| k.clone())
                    .collect::<Vec<_>>();
            };
            keys(oa) == keys(ob)
        } => {
            for (k, va) in oa {
                if k == "id" && va.is_i64() {
                    continue;
                }
                sa.path.push(Segment::Key(k.clone()));
                sb.path.push(Segment::Key(k.clone()));
                diff_walk(shapes, va, &ob[k.as_str()], sa, sb, out);
                sa.path.pop();
                sb.path.pop();
            }
        },
        (Value::Array(xa), Value::Array(xb)) => {
            let ids =
                |x: &Vec<Value>| x.iter().map(|v| v.get("id").and_then(|i| i.as_i64())).collect::<Vec<_>>();
            let (ia, ib) = (ids(xa), ids(xb));
            let ib_set = ib.iter().flatten().copied().collect::<std::collections::HashSet<_>>();
            let shared = ia.iter().flatten().filter(|i| ib_set.contains(i)).count();
            let by_id =
                ia.iter().chain(&ib).all(|i| i.is_some()) && shared * 2 >= xa.len().min(xb.len()) && shared > 0;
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
                out.push(serde_json::json!({
                    "change": "changed",
                    "a": reference(sa, &sa.path, Some((prefix, prefix + ma.len()))),
                    "b": reference(sb, &sb.path, Some((prefix, prefix + mb.len())))
                }));
                if by_id {
                    for (pa, pb) in equal_pairs {
                        sa.path.push(Segment::Index(pa));
                        sb.path.push(Segment::Index(pb));
                        diff_walk(shapes, &xa[pa], &xb[pb], sa, sb, out);
                        sa.path.pop();
                        sb.path.pop();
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
            let mut flush = |pending_a: &mut Vec<usize>, pending_b: &mut Vec<usize>, sa: &mut Side, sb: &mut Side| {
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
                    let id_a = xa[prefix + pending_a[ka]].get("id").and_then(|i| i.as_i64());
                    let by_id = id_a.and_then(|id| (0 .. pending_b.len()).find(|kb| {
                        return !used_b[*kb] &&
                            xb[prefix + pending_b[*kb]].get("id").and_then(|i| i.as_i64()) == Some(id);
                    }));
                    let found =
                        by_id.or_else(
                            || (from .. pending_b.len()).find(|kb| !used_b[*kb] && shallow_b[*kb] == *sha),
                        );
                    match found {
                        Some(kb) => {
                            used_b[kb] = true;
                            from = kb + 1;
                            sa.path.push(Segment::Index(prefix + pending_a[ka]));
                            sb.path.push(Segment::Index(prefix + pending_b[kb]));
                            diff_walk(shapes, &xa[prefix + pending_a[ka]], &xb[prefix + pending_b[kb]], sa, sb, out);
                            sa.path.pop();
                            sb.path.pop();
                        },
                        None => {
                            sa.path.push(Segment::Index(prefix + pending_a[ka]));
                            out.push(serde_json::json!({
                                "change": "removed",
                                "a": reference(sa, &sa.path, None),
                                "hash": hash(&xa[prefix + pending_a[ka]]).to_string()
                            }));
                            sa.path.pop();
                        },
                    }
                }
                for (kb, used) in used_b.iter().enumerate() {
                    if *used {
                        continue;
                    }
                    sb.path.push(Segment::Index(prefix + pending_b[kb]));
                    out.push(serde_json::json!({
                        "change": "added",
                        "b": reference(sb, &sb.path, None),
                        "hash": hash(&xb[prefix + pending_b[kb]]).to_string()
                    }));
                    sb.path.pop();
                }
                pending_a.clear();
                pending_b.clear();
            };
            while i < ma.len() || j < mb.len() {
                if i < ma.len() && j < mb.len() && ma[i] == mb[j] {
                    flush(&mut pending_a, &mut pending_b, sa, sb);
                    equal_pairs.push((prefix + i, prefix + j));
                    i += 1;
                    j += 1;
                } else if j >= mb.len() || (i < ma.len() && table[(i + 1) * width + j] >= table[i * width + j + 1]) {
                    pending_a.push(i);
                    i += 1;
                } else {
                    pending_b.push(j);
                    j += 1;
                }
            }
            flush(&mut pending_a, &mut pending_b, sa, sb);
            if by_id {
                equal_pairs.sort();
                for (pa, pb) in equal_pairs {
                    sa.path.push(Segment::Index(pa));
                    sb.path.push(Segment::Index(pb));
                    diff_walk(shapes, &xa[pa], &xb[pb], sa, sb, out);
                    sa.path.pop();
                    sb.path.pop();
                }
            }
        },
        _ => {
            out.push(serde_json::json!({
                "change": "changed",
                "a": reference(sa, &sa.path, None),
                "b": reference(sb, &sb.path, None)
            }));
        },
    }
}
