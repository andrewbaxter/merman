//! Patterns and templates: JSON where an object with the single key `$hole` or
//! `$literal` is an operator and every other value is structural.
//! `{"$hole": NAME}` in a pattern binds the value there (a second use must equal
//! the first, ids aside) and in a template substitutes it; `{"$literal": V}` is V
//! itself, uninterpreted. An object matches objects having at least its keys, an
//! array matches arrays of the same length, a scalar matches an equal scalar (with
//! `regex`, a string matches strings the regular expression matches). Any other
//! `$` key is an error, so nothing in the file's own JSON can be read as an
//! operator.
use {
    loga::ea,
    merman_core::elements::ElementKeys,
    serde_json::Value,
    std::collections::{
        HashMap,
        HashSet,
    },
};

pub enum Node<'a> {
    Hole(&'a str),
    Literal(&'a Value),
    Plain(&'a Value),
    Rest(&'a str),
}

pub fn node<'a>(value: &'a Value, what: &str) -> Result<Node<'a>, loga::Error> {
    let Value::Object(o) = value else {
        return Ok(Node::Plain(value));
    };
    let operators = o.keys().filter(|k| k.starts_with('$')).collect::<Vec<_>>();
    if operators.is_empty() {
        return Ok(Node::Plain(value));
    }
    if o.len() != 1 {
        return Err(
            loga::err_with(
                format!("An operator object in the {} has exactly one key", what),
                ea!(keys = o.keys().cloned().collect::<Vec<_>>().join(", ")),
            ),
        );
    }
    let (key, inner) = o.iter().next().unwrap();
    if key == "$hole" {
        let Value::String(name) = inner else {
            return Err(
                loga::err_with(format!("`$hole` in the {} names the hole with a string", what), ea!(value = inner)),
            );
        };
        return Ok(Node::Hole(name));
    }
    if key == "$literal" {
        return Ok(Node::Literal(inner));
    }
    if key == "$rest" {
        let Value::String(name) = inner else {
            return Err(
                loga::err_with(format!("`$rest` in the {} names the hole with a string", what), ea!(value = inner)),
            );
        };
        return Ok(Node::Rest(name));
    }
    return Err(
        loga::err_with(
            format!("Unknown operator in the {}; the operators are `$hole`, `$rest` and `$literal`", what),
            ea!(key = key),
        ),
    );
}

pub fn pattern_match(
    keys: &PatternKeys,
    pattern: &Value,
    value: &Value,
    regex: bool,
    bindings: &mut HashMap<String, Value>,
    through: &mut bool,
) -> bool {
    fn nested(
        keys: &PatternKeys,
        pattern: &Value,
        value: &Value,
        regex: bool,
        bindings: &mut HashMap<String, Value>,
        through: &mut bool,
    ) -> bool {
        let saved = (bindings.clone(), *through);
        if pattern_match(keys, pattern, value, regex, bindings, through) {
            return true;
        }
        let Some(child) = keys.keys.element_keys_child(value) else {
            return false;
        };
        (*bindings, *through) = saved;
        if nested(keys, pattern, child, regex, bindings, through) {
            *through = true;
            return true;
        }
        return false;
    }

    fn elements_match(
        keys: &PatternKeys,
        p: &[Value],
        v: &[&Value],
        regex: bool,
        bindings: &mut HashMap<String, Value>,
        through: &mut bool,
    ) -> bool {
        let Some(at) = p.iter().position(|e| matches!(node(e, "pattern"), Ok(Node::Rest(_)))) else {
            return p.len() == v.len() && p.iter().zip(v).all(|(pv, vv)| nested(keys, pv, vv, regex, bindings, through));
        };
        let Node::Rest(name) = node(&p[at], "pattern").unwrap() else {
            unreachable!();
        };
        let after = p.len() - at - 1;
        if v.len() < at + after ||
            !p[..at].iter().zip(&v[..at]).all(|(pv, vv)| nested(keys, pv, vv, regex, bindings, through)) ||
            !p[at + 1..]
                .iter()
                .zip(&v[v.len() - after..])
                .all(|(pv, vv)| nested(keys, pv, vv, regex, bindings, through)) {
            return false;
        }
        let rest = Value::Array(v[at .. v.len() - after].iter().map(|vv| (*vv).clone()).collect());
        match bindings.get(name) {
            Some(bound) => return keys.keys.element_keys_shape(bound) == keys.keys.element_keys_shape(&rest),
            None => {
                bindings.insert(name.to_string(), rest);
                return true;
            },
        }
    }

    let opaque = keys.opaque.contains(&(value as *const Value as usize));
    match node(pattern, "pattern").unwrap() {
        Node::Hole(name) => match bindings.get(name) {
            Some(bound) if opaque => return bound == value,
            Some(bound) => return keys.keys.element_keys_shape(bound) == keys.keys.element_keys_shape(value),
            None => {
                bindings.insert(name.to_string(), value.clone());
                return true;
            },
        },
        Node::Literal(literal) => return literal == value,
        Node::Rest(_) => unreachable!("validated: `$rest` is only an element of an array"),
        Node::Plain(pattern) if opaque => return pattern == value,
        Node::Plain(pattern) => match (pattern, value) {
            (Value::Object(p), Value::Object(v)) => {
                return p
                    .iter()
                    .all(|(k, pv)| v.get(k).is_some_and(|vv| nested(keys, pv, vv, regex, bindings, through)));
            },
            (Value::Array(p), Value::Array(v)) => {
                let saved = (bindings.clone(), *through);
                if elements_match(keys, p, &v.iter().collect::<Vec<_>>(), regex, bindings, through) {
                    return true;
                }
                let code = v.iter().filter(|vv| !keys.keys.element_keys_standalone(vv)).collect::<Vec<_>>();
                if code.len() == v.len() {
                    return false;
                }
                (*bindings, *through) = saved;
                if elements_match(keys, p, &code, regex, bindings, through) {
                    *through = true;
                    return true;
                }
                return false;
            },
            (Value::String(p), Value::String(v)) if regex => return regex::Regex::new(p).unwrap().is_match(v),
            _ => return pattern == value,
        },
    }
}

/// Every operator object well formed and, with `regex`, every plain string a valid
/// regular expression.
pub fn pattern_validate(pattern: &Value, regex: bool) -> Result<(), loga::Error> {
    match node(pattern, "pattern")? {
        Node::Hole(_) | Node::Literal(_) => return Ok(()),
        Node::Rest(name) => {
            return Err(loga::err_with("A `$rest` hole stands outside an array of the pattern", ea!(hole = name)));
        },
        Node::Plain(Value::Object(o)) => {
            for v in o.values() {
                pattern_validate(v, regex)?;
            }
        },
        Node::Plain(Value::Array(a)) => {
            let mut rests = 0;
            for v in a {
                if matches!(node(v, "pattern")?, Node::Rest(_)) {
                    rests += 1;
                    continue;
                }
                pattern_validate(v, regex)?;
            }
            if rests > 1 {
                return Err(
                    loga::err_with("An array of the pattern has more than one `$rest` hole", ea!(count = rests)),
                );
            }
        },
        Node::Plain(Value::String(p)) if regex => {
            regex::Regex::new(
                p,
            ).map_err(|e| loga::err_with("Bad regular expression in the pattern", ea!(pattern = p, err = e)))?;
        },
        Node::Plain(_) => { },
    }
    return Ok(());
}

pub struct PatternKeys<'a> {
    pub keys: &'a ElementKeys,
    pub opaque: &'a HashSet<usize>,
}

pub fn template_fill(template: &Value, bindings: &HashMap<String, Value>) -> Result<Value, loga::Error> {
    match node(template, "template").unwrap() {
        Node::Hole(name) => return bindings
            .get(name)
            .cloned()
            .ok_or_else(|| loga::err_with("The template uses a hole the pattern doesn't bind", ea!(hole = name))),
        Node::Literal(literal) => return Ok(literal.clone()),
        Node::Rest(name) => {
            return Err(loga::err_with("A `$rest` hole stands outside an array of the template", ea!(hole = name)));
        },
        Node::Plain(Value::Object(o)) => {
            let mut out = serde_json::Map::new();
            for (k, v) in o {
                out.insert(k.clone(), template_fill(v, bindings)?);
            }
            return Ok(Value::Object(out));
        },
        Node::Plain(Value::Array(a)) => {
            let mut out = vec![];
            for v in a {
                if let Node::Rest(name) = node(v, "template").unwrap() {
                    let Some(Value::Array(rest)) = bindings.get(name) else {
                        return Err(
                            loga::err_with(
                                "The template uses a `$rest` hole the pattern doesn't bind",
                                ea!(hole = name),
                            ),
                        );
                    };
                    out.extend(rest.iter().cloned());
                    continue;
                }
                out.push(template_fill(v, bindings)?);
            }
            return Ok(Value::Array(out));
        },
        Node::Plain(other) => return Ok(other.clone()),
    }
}

pub fn template_validate(template: &Value) -> Result<(), loga::Error> {
    match node(template, "template")? {
        Node::Hole(_) | Node::Literal(_) => return Ok(()),
        Node::Rest(name) => {
            return Err(loga::err_with("A `$rest` hole stands outside an array of the template", ea!(hole = name)));
        },
        Node::Plain(Value::Object(o)) => {
            for v in o.values() {
                template_validate(v)?;
            }
        },
        Node::Plain(Value::Array(a)) => {
            for v in a {
                if matches!(node(v, "template")?, Node::Rest(_)) {
                    continue;
                }
                template_validate(v)?;
            }
        },
        Node::Plain(_) => { },
    }
    return Ok(());
}
