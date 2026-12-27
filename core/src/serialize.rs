use {
    crate::{
        document::{
            AtomId,
            Document,
            Field,
        },
        matcher::{
            INVALID_LITERAL_PREFIX,
            INVALID_NUMBER_PREFIX,
        },
        spec::SpecBack,
        syntax::{
            Syntax,
            TYPE_ROOT,
        },
    },
    serde_json::{
        Map,
        Number,
        Value,
    },
};

pub fn serialize_atom(syntax: &Syntax, document: &Document, atom: AtomId) -> Value {
    let a = document.document_atom(atom);
    let mut next_id = 0;
    return write_back(syntax, document, atom, &syntax.syntax_type(a.type_).back, &mut next_id);
}

pub fn serialize_empty(syntax: &Syntax) -> Value {
    let mut document = Document {
        atoms: vec![],
        root: 0,
    };
    let root = document.document_atom_new_empty(syntax, &mut 0, TYPE_ROOT, 0);
    document.root = root;
    return serialize_atom(syntax, &document, root);
}

pub fn serialize_literal(text: &str, number_only: bool) -> Value {
    let value = match text {
        "null" if !number_only => Some(Value::Null),
        "true" if !number_only => Some(Value::Bool(true)),
        "false" if !number_only => Some(Value::Bool(false)),
        _ => text.parse::<Number>().ok().map(Value::Number),
    };
    return value.unwrap_or_else(|| {
        let prefix = if number_only {
            INVALID_NUMBER_PREFIX
        } else {
            INVALID_LITERAL_PREFIX
        };
        return Value::String(format!("{}{}", prefix, text));
    });
}

pub fn serialize_pair(syntax: &Syntax, document: &Document, atom: AtomId) -> (String, Value) {
    let a = document.document_atom(atom);
    let SpecBack::Pair(pair) = &syntax.syntax_type(a.type_).back else {
        panic!("serializing a non-pair atom as a record entry");
    };
    let mut next_id = 0;
    let Value::String(key) = write_back(syntax, document, atom, &pair.key, &mut next_id) else {
        panic!("pair key back did not produce a string; syntax validation should have caught this");
    };
    return (key, write_back(syntax, document, atom, &pair.value, &mut next_id));
}

fn write_back(syntax: &Syntax, document: &Document, atom: AtomId, back: &SpecBack, next_id: &mut usize) -> Value {
    let a = document.document_atom(atom);
    let field = |id: &str| {
        return a.fields.get(id).unwrap_or_else(|| panic!("atom is missing field `{}`", id));
    };
    match back {
        SpecBack::FixedString(s) => return Value::String(s.clone()),
        SpecBack::FixedLiteral(s) => return serialize_literal(s, false),
        SpecBack::String(f) => {
            let Field::Primitive(s) = field(&f.id) else {
                panic!("field `{}` is not a primitive", f.id);
            };
            return Value::String(s.clone());
        },
        SpecBack::Number(f) | SpecBack::Literal(f) => {
            let Field::Primitive(s) = field(&f.id) else {
                panic!("field `{}` is not a primitive", f.id);
            };
            return serialize_literal(s, matches!(back, SpecBack::Number(_)));
        },
        SpecBack::Atom(f) => {
            let Field::Atom(child) = field(&f.id) else {
                panic!("field `{}` is not an atom", f.id);
            };
            return serialize_atom(syntax, document, *child);
        },
        SpecBack::Array(f) => {
            let Field::Array(children) = field(&f.id) else {
                panic!("field `{}` is not an array", f.id);
            };
            return Value::Array(children.iter().map(|c| serialize_atom(syntax, document, *c)).collect());
        },
        SpecBack::Optional(f) => {
            let Field::Array(children) = field(&f.id) else {
                panic!("field `{}` is not an array", f.id);
            };
            let mut out = Map::new();
            match children.first() {
                Some(c) => {
                    out.insert(f.some_key.clone(), serialize_atom(syntax, document, *c));
                },
                None => {
                    out.insert(f.none_key.clone(), Value::Null);
                },
            }
            return Value::Object(out);
        },
        SpecBack::Record(f) => {
            let Field::Array(children) = field(&f.id) else {
                panic!("field `{}` is not an array", f.id);
            };
            let mut out = Map::new();
            for c in children {
                let (k, v) = serialize_pair(syntax, document, *c);
                out.insert(k, v);
            }
            return Value::Object(out);
        },
        SpecBack::Pair(_) => panic!("pair back outside a record"),
        SpecBack::FixedArray(elems) => {
            fn write_sub_array(
                syntax: &Syntax,
                document: &Document,
                atom: AtomId,
                specs: &[SpecBack],
                out: &mut Vec<Value>,
                next_id: &mut usize,
            ) {
                let a = document.document_atom(atom);
                for spec in specs {
                    match spec {
                        SpecBack::SubArray(s) => {
                            let Some(Field::Array(elements)) = a.fields.get(&s.id) else {
                                panic!("field `{}` is not an array", s.id);
                            };
                            for e in elements {
                                out.push(serialize_atom(syntax, document, *e));
                            }
                        },
                        SpecBack::FixedSubArray(inner) => write_sub_array(
                            syntax,
                            document,
                            atom,
                            inner,
                            out,
                            next_id,
                        ),
                        _ => out.push(write_back(syntax, document, atom, spec, next_id)),
                    }
                }
            }

            let mut out = vec![];
            write_sub_array(syntax, document, atom, elems, &mut out, next_id);
            return Value::Array(out);
        },
        SpecBack::SubArray(_) | SpecBack::FixedSubArray(_) => {
            panic!("sub arrays are only valid inside an array");
        },
        SpecBack::Id(_) => {
            let value = a.back_ids.get(*next_id).copied().unwrap_or(0);
            *next_id += 1;
            return Value::Number(value.into());
        },
        SpecBack::FixedRecord(entries) => {
            let mut out = Map::new();
            for e in entries {
                let Some(value) = &e.value else {
                    continue;
                };
                out.insert(e.key.clone(), write_back(syntax, document, atom, value, next_id));
            }
            return Value::Object(out);
        },
    }
}
