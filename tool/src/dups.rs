use {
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

pub const BUDGET_SHARE: f64 = 0.15;
pub const BUDGET_REPEAT: usize = 200;
pub const BUDGET_TOP: usize = 20_000;

pub fn node_id(value: &Value) -> Option<i64> {
    let Value::Object(o) = value else {
        return None;
    };
    return o.get("id").and_then(|i| i.as_i64());
}

pub struct Shapes {
    pub hasher: std::hash::RandomState,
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
        Value::Object(o) => {
            0u8.hash(&mut hasher);
            for (k, v) in o {
                if k == "id" && v.is_i64() {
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
    if let Some(id) = node_id(value) {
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
