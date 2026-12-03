use {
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

pub const BUDGET_SHARE: f64 = 0.15;
pub const BUDGET_REPEAT: usize = 200;
pub const BUDGET_TOP: usize = 20_000;

pub fn node_id(id_key: Option<&str>, value: &Value) -> Option<i64> {
    return value.as_object()?.get(id_key?)?.as_i64();
}

pub struct Shapes<'k> {
    pub hasher: std::hash::RandomState,
    pub id_key: Option<&'k str>,
    pub imports: &'k HashMap<usize, String>,
    pub nodes: HashMap<usize, Shape>,
    pub classes: HashMap<u64, Class>,
}

pub struct Shape {
    pub hash: u64,
    pub size: usize,
}

pub struct Class {
    pub count: usize,
    pub example: i64,
    pub size: usize,
}

pub fn shape_walk(shapes: &mut Shapes, value: &Value) -> (u64, usize) {
    let mut hasher = shapes.hasher.build_hasher();
    let mut size = 0;
    match value {
        _ if shapes.imports.contains_key(&(value as *const Value as usize)) => {
            4u8.hash(&mut hasher);
            shapes.imports[&(value as *const Value as usize)].hash(&mut hasher);
        },
        Value::Object(o) => {
            0u8.hash(&mut hasher);
            for (k, v) in o {
                if shapes.id_key == Some(k.as_str()) {
                    continue;
                }
                k.hash(&mut hasher);
                let (h, s) = shape_walk(shapes, v);
                h.hash(&mut hasher);
                size += s;
            }
        },
        Value::Array(a) => {
            1u8.hash(&mut hasher);
            for v in a {
                let (h, s) = shape_walk(shapes, v);
                h.hash(&mut hasher);
                size += s;
            }
        },
        other => {
            2u8.hash(&mut hasher);
            other.to_string().hash(&mut hasher);
        },
    }
    let hash = hasher.finish();
    if let Some(id) = node_id(shapes.id_key, value) {
        size += 1;
        shapes.nodes.insert(value as *const Value as usize, Shape {
            hash: hash,
            size: size,
        });
        let class = shapes.classes.entry(hash).or_insert(Class {
            count: 0,
            example: id,
            size: size,
        });
        class.count += 1;
    }
    return (hash, size);
}

pub fn strings_collect(value: &Value, out: &mut Vec<String>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    match value {
        Value::String(s) => {
            if !out.contains(s) {
                out.push(s.clone());
            }
        },
        Value::Object(o) => {
            for v in o.values() {
                strings_collect(v, out, limit);
            }
        },
        Value::Array(a) => {
            for v in a {
                strings_collect(v, out, limit);
            }
        },
        _ => { },
    }
}

pub fn maximal_walk<
    'a,
>(
    shapes: &Shapes,
    value: &'a Value,
    min: usize,
    occurrences: &mut HashMap<u64, usize>,
    examples: &mut HashMap<u64, &'a Value>,
) {
    if let Some(shape) = shapes.nodes.get(&(value as *const Value as usize)) {
        if shapes.classes[&shape.hash].count >= 2 && shape.size >= min {
            *occurrences.entry(shape.hash).or_insert(0) += 1;
            examples.entry(shape.hash).or_insert(value);
            return;
        }
    }
    match value {
        Value::Object(o) => {
            for v in o.values() {
                maximal_walk(shapes, v, min, occurrences, examples);
            }
        },
        Value::Array(a) => {
            for v in a {
                maximal_walk(shapes, v, min, occurrences, examples);
            }
        },
        _ => { },
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Bind,
    Use,
}

pub struct AlphaFile {
    pub hashes: Vec<u64>,
    pub ids: Vec<i64>,
    pub sizes: Vec<usize>,
}

pub struct AlphaClass {
    pub count: usize,
    pub first_file: usize,
    pub first_id: i64,
}

pub struct Alpha {
    pub hasher: std::hash::RandomState,
    pub classes: HashMap<u64, AlphaClass>,
}

pub struct AlphaWalk<'a, 'r> {
    pub alpha: &'r mut Alpha,
    pub file: AlphaFile,
    pub file_index: usize,
    pub id_key: Option<&'r str>,
    pub imports: &'r HashMap<usize, String>,
    pub names: Vec<(&'a str, Role)>,
    pub roles: &'r HashMap<usize, Role>,
}

pub fn alpha_walk<'a>(walk: &mut AlphaWalk<'a, '_>, value: &'a Value) -> (u64, usize) {
    let mut hasher = walk.alpha.hasher.build_hasher();
    let start = walk.names.len();
    let id = node_id(walk.id_key, value);
    let slot = id.map(|id| {
        walk.file.hashes.push(0);
        walk.file.ids.push(id);
        walk.file.sizes.push(0);
        return walk.file.hashes.len() - 1;
    });
    let mut size = 0;
    match value {
        _ if walk.imports.contains_key(&(value as *const Value as usize)) => {
            4u8.hash(&mut hasher);
            walk.imports[&(value as *const Value as usize)].hash(&mut hasher);
        },
        Value::Object(o) => {
            0u8.hash(&mut hasher);
            for (k, v) in o {
                if walk.id_key == Some(k.as_str()) {
                    continue;
                }
                k.hash(&mut hasher);
                let (h, s) = alpha_walk(walk, v);
                h.hash(&mut hasher);
                size += s;
            }
        },
        Value::Array(a) => {
            1u8.hash(&mut hasher);
            for v in a {
                let (h, s) = alpha_walk(walk, v);
                h.hash(&mut hasher);
                size += s;
            }
        },
        Value::String(text) if walk.roles.contains_key(&(value as *const Value as usize)) => {
            let role = walk.roles[&(value as *const Value as usize)];
            3u8.hash(&mut hasher);
            role.hash(&mut hasher);
            walk.names.push((text.as_str(), role));
        },
        other => {
            2u8.hash(&mut hasher);
            other.to_string().hash(&mut hasher);
        },
    }
    let skeleton = hasher.finish();
    if let (Some(slot), Some(id)) = (slot, id) {
        size += 1;
        let names = &walk.names[start..];
        let bound =
            names
                .iter()
                .filter(|(_, role)| *role == Role::Bind)
                .map(|(name, _)| *name)
                .collect::<HashSet<_>>();
        let mut order = HashMap::new();
        let mut hasher = walk.alpha.hasher.build_hasher();
        skeleton.hash(&mut hasher);
        for (name, _) in names {
            if bound.contains(name) {
                let next = order.len();
                0u8.hash(&mut hasher);
                order.entry(*name).or_insert(next).hash(&mut hasher);
            } else {
                1u8.hash(&mut hasher);
                name.hash(&mut hasher);
            }
        }
        let hash = hasher.finish();
        walk.file.hashes[slot] = hash;
        walk.file.sizes[slot] = size;
        walk.alpha.classes.entry(hash).or_insert(AlphaClass {
            count: 0,
            first_file: walk.file_index,
            first_id: id,
        }).count += 1;
    }
    return (skeleton, size);
}

pub struct AlphaRepeat {
    pub copied: usize,
    pub count: usize,
    pub example: i64,
    pub hash: u64,
    pub size: usize,
}

pub fn nodes_by_id<
    'a,
>(id_key: Option<&str>, value: &'a Value, wanted: &HashSet<i64>, out: &mut HashMap<i64, &'a Value>) {
    if let Some(id) = node_id(id_key, value).filter(|id| wanted.contains(id)) {
        out.entry(id).or_insert(value);
    }
    match value {
        Value::Object(o) => {
            for v in o.values() {
                nodes_by_id(id_key, v, wanted, out);
            }
        },
        Value::Array(a) => {
            for v in a {
                nodes_by_id(id_key, v, wanted, out);
            }
        },
        _ => { },
    }
}
