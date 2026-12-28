//! A matched document: a tree of atoms with named fields.
use {
    crate::{
        cursor::{
            Located,
            LocatedField,
            back_of_field,
        },
        spec::SpecBack,
        syntax::{
            FieldKind,
            Syntax,
            TypeId,
        },
    },
    std::collections::HashMap,
};

#[derive(Clone)]
pub struct Atom {
    pub back_ids: Vec<i64>,
    pub fields: HashMap<String, Field>,
    /// None for the root.
    pub parent: Option<AtomParent>,
    pub path: String,
    pub type_: TypeId,
    pub unique_id: Option<i64>,
}

pub type AtomId = usize;

#[derive(Clone)]
pub struct AtomParent {
    pub atom: AtomId,
    pub field: String,
    /// Index in the array field; 0 for atom fields.
    pub index: usize,
}

#[derive(Clone)]
pub struct Document {
    pub atoms: Vec<Atom>,
    pub root: AtomId,
}

impl Document {
    pub fn document_array_splice(
        &mut self,
        atom: AtomId,
        field: &str,
        index: usize,
        remove: usize,
        add: Vec<AtomId>,
    ) -> Vec<AtomId> {
        let Some(Field::Array(elements)) = self.atoms[atom].fields.get_mut(field) else {
            panic!("field `{}` is not an array", field);
        };
        let removed: Vec<AtomId> = elements.splice(index .. index + remove, add).collect();
        let renumber = elements[index..].to_vec();
        for r in &removed {
            self.atoms[*r].parent = None;
        }
        for (i, a) in renumber.into_iter().enumerate() {
            self.atoms[a].parent = Some(AtomParent {
                atom: atom,
                field: field.to_string(),
                index: index + i,
            });
        }
        return removed;
    }

    pub fn document_atom(&self, id: AtomId) -> &Atom {
        return &self.atoms[id];
    }

    pub fn document_atom_new_empty(
        &mut self,
        syntax: &Syntax,
        ids_next: &mut i64,
        type_: TypeId,
        depth: usize,
    ) -> AtomId {
        fn back_ids(back: &SpecBack, out: &mut Vec<bool>) {
            match back {
                SpecBack::Id(id) => out.push(id.unique),
                SpecBack::Pair(p) => {
                    back_ids(&p.key, out);
                    back_ids(&p.value, out);
                },
                SpecBack::FixedArray(elems) | SpecBack::FixedSubArray(elems) => {
                    for e in elems {
                        back_ids(e, out);
                    }
                },
                SpecBack::FixedRecord(entries) => {
                    for e in entries {
                        if let Some(v) = &e.value {
                            back_ids(v, out);
                        }
                    }
                },
                SpecBack::Array(_) |
                SpecBack::Atom(_) |
                SpecBack::FixedLiteral(_) |
                SpecBack::FixedString(_) |
                SpecBack::Literal(_) |
                SpecBack::Number(_) |
                SpecBack::Optional(_) |
                SpecBack::Record(_) |
                SpecBack::String(_) |
                SpecBack::SubArray(_) => {
                },
            }
        }

        let t = syntax.syntax_type(type_);
        let mut fields = HashMap::new();
        let mut children = vec![];
        let mut field_ids: Vec<&String> = t.fields.keys().collect();
        field_ids.sort();
        for id in field_ids {
            let field = match t.fields[id] {
                FieldKind::Primitive => Field::Primitive(String::new()),
                FieldKind::Array => Field::Array(vec![]),
                FieldKind::Atom => {
                    let Some(SpecBack::Atom(a)) = back_of_field(&t.back, id) else {
                        panic!("atom field `{}` has no atom back", id);
                    };
                    let members = &syntax.groups[&a.type_];
                    let child = if depth < 10 && members.len() == 1 {
                        self.document_atom_new_empty(syntax, ids_next, members[0], depth + 1)
                    } else {
                        self.document_atom_new_empty(syntax, ids_next, syntax.type_gap, 0)
                    };
                    children.push((child, id.clone()));
                    Field::Atom(child)
                },
            };
            fields.insert(id.clone(), field);
        }
        let mut unique = vec![];
        back_ids(&t.back, &mut unique);
        let mut ids = vec![];
        let mut unique_id = None;
        for u in unique {
            let id = *ids_next;
            *ids_next += 1;
            if u {
                unique_id = Some(id);
            }
            ids.push(id);
        }
        let atom = self.atoms.len();
        self.atoms.push(Atom {
            back_ids: ids,
            fields: fields,
            parent: None,
            path: String::new(),
            type_: type_,
            unique_id: unique_id,
        });
        for (child, field) in children {
            self.atoms[child].parent = Some(AtomParent {
                atom: atom,
                field: field,
                index: 0,
            });
        }
        return atom;
    }

    pub fn document_atom_set(&mut self, atom: AtomId, field: &str, value: AtomId) -> AtomId {
        let Some(Field::Atom(child)) = self.atoms[atom].fields.get_mut(field) else {
            panic!("field `{}` is not an atom", field);
        };
        let old = std::mem::replace(child, value);
        self.atoms[old].parent = None;
        self.atoms[value].parent = Some(AtomParent {
            atom: atom,
            field: field.to_string(),
            index: 0,
        });
        return old;
    }

    pub fn document_locate(&self, from: AtomId, path: &[String]) -> Option<Located> {
        let mut at = Located::Atom(from);
        let mut i = 0;
        while i < path.len() {
            match at {
                Located::Atom(a) => {
                    if path[i] != "named" || i + 1 >= path.len() {
                        return None;
                    }
                    let field = path[i + 1].clone();
                    if !self.document_atom(a).fields.contains_key(&field) {
                        return None;
                    }
                    i += 2;
                    at = Located::Field(LocatedField {
                        atom: a,
                        field: field,
                    });
                },
                Located::Field(ref located) => match self
                    .document_atom(located.atom)
                    .fields
                    .get(&located.field)
                    .unwrap() {
                    Field::Array(elements) => {
                        let Ok(index) = path[i].parse::<usize>() else {
                            return None;
                        };
                        if index >= elements.len() {
                            return None;
                        }
                        i += 1;
                        at = Located::Atom(elements[index]);
                    },
                    Field::Atom(child) => {
                        at = Located::Atom(*child);
                    },
                    Field::Primitive(_) => {
                        return Some(at);
                    },
                },
            }
        }
        return Some(at);
    }
}

impl Document {
    pub fn document_primitive<'a>(&'a self, atom: AtomId, field: &str) -> &'a str {
        let Some(Field::Primitive(text)) = self.atoms[atom].fields.get(field) else {
            panic!("field `{}` is not a primitive", field);
        };
        return text;
    }

    pub fn document_primitive_splice(&mut self, atom: AtomId, field: &str, index: usize, remove: usize, add: &str) {
        let Some(Field::Primitive(text)) = self.atoms[atom].fields.get_mut(field) else {
            panic!("field `{}` is not a primitive", field);
        };
        text.replace_range(index .. index + remove, add);
    }

    /// The outermost atoms that matched no type of the syntax: the generic JSON types
    /// the matcher falls back to and the editor's gaps (an unmatched atom's
    /// descendants are unmatched too and not listed). Empty for a document whose root
    /// is JSON (the file is JSON, so JSON types are its types).
    pub fn document_unmatched(&self, syntax: &Syntax) -> Vec<AtomId> {
        if self.atoms[self.root].type_ == syntax.type_json_root {
            return vec![];
        }
        let gaps = [syntax.type_gap, syntax.type_suffix_gap, syntax.type_gap_pair];
        let mut out = vec![];
        let mut stack = vec![self.root];
        while let Some(at) = stack.pop() {
            let atom = &self.atoms[at];
            let matched = !gaps.contains(&atom.type_) && match &atom.parent {
                None => true,
                Some(parent) => {
                    let group =
                        match back_of_field(
                            &syntax.syntax_type(self.atoms[parent.atom].type_).back,
                            &parent.field,
                        ) {
                            Some(SpecBack::Atom(a)) => &a.type_,
                            Some(SpecBack::Array(a) | SpecBack::Record(a) | SpecBack::SubArray(a)) => &a.element,
                            Some(SpecBack::Optional(a)) => &a.element,
                            _ => panic!("field `{}` holds no atoms", parent.field),
                        };
                    syntax.groups[group].contains(&atom.type_)
                },
            };
            if !matched {
                out.push(at);
                continue;
            }
            for field in atom.fields.values() {
                match field {
                    Field::Array(children) => stack.extend(children.iter().copied()),
                    Field::Atom(child) => stack.push(*child),
                    Field::Primitive(_) => { },
                }
            }
        }
        out.sort();
        return out;
    }
}

#[derive(Clone)]
pub enum Field {
    Array(Vec<AtomId>),
    Atom(AtomId),
    Primitive(String),
}
