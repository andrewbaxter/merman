use {
    loga::ea,
    merman_core::{
        cursor::back_of_field,
        document::{
            AtomId,
            Document,
            Field,
        },
        matcher::{
            Mismatch,
            match_group_into,
            match_pair_into,
            match_type_into,
        },
        serialize::serialize_literal,
        spec::SpecBack,
        syntax::{
            FieldKind,
            GROUP_ANY,
            GROUP_JSON,
            GROUP_JSON_PAIRS,
            Syntax,
            TYPE_ROOT,
            TypeId,
        },
    },
    serde_json::{
        Map,
        Value,
    },
    std::collections::HashMap,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum BareClass {
    Literal,
    Number,
    Str,
    Symbol,
}

struct Node {
    ids: Option<Vec<i64>>,
    ids_ownless: bool,
    kind: NodeKind,
    offset: usize,
}

enum NodeKind {
    Array(Vec<Node>),
    Hole(String),
    List(NodeList),
    Number(String),
    Rest(String),
    Str(String),
    Symbol(String),
}

struct NodeList {
    args: Vec<Node>,
    head: String,
}

pub fn sexpr_atom_slot(syntax: &Syntax, document: &Document, atom: AtomId) -> SexprSlot {
    let Some(parent) = &document.document_atom(atom).parent else {
        return SexprSlot::Type(document.document_atom(atom).type_);
    };
    let parent_type = syntax.syntax_type(document.document_atom(parent.atom).type_);
    match back_of_field(&parent_type.back, &parent.field).unwrap() {
        SpecBack::Atom(f) => return SexprSlot::Group(f.type_.clone()),
        SpecBack::Array(f) | SpecBack::Record(f) | SpecBack::SubArray(f) => {
            return SexprSlot::Group(f.element.clone());
        },
        SpecBack::Optional(f) => return SexprSlot::Group(f.element.clone()),
        _ => unreachable!(),
    }
}

fn sexpr_bare(syntax: &Syntax, type_: TypeId) -> Option<(String, BareClass)> {
    let t = syntax.syntax_type(type_);
    if t.fields.len() != 1 {
        return None;
    }
    let (field, kind) = t.fields.iter().next().unwrap();
    if !matches!(kind, FieldKind::Primitive) {
        return None;
    }
    let class = match back_of_field(&t.back, field).unwrap() {
        SpecBack::String(f) => match f.pattern {
            Some(_) => BareClass::Symbol,
            None => BareClass::Str,
        },
        SpecBack::Number(_) => BareClass::Number,
        SpecBack::Literal(_) => BareClass::Literal,
        _ => unreachable!(),
    };
    return Some((field.clone(), class));
}

fn sexpr_bare_types(syntax: &Syntax, candidates: &[TypeId], kind: &NodeKind) -> Vec<TypeId> {
    let (text, token_class) = match kind {
        NodeKind::Symbol(s) => (s, BareClass::Symbol),
        NodeKind::Number(s) => (s, BareClass::Number),
        NodeKind::Str(s) => (s, BareClass::Str),
        _ => return vec![],
    };
    return candidates.iter().copied().filter(|t| {
        let Some((field, class)) = sexpr_bare(syntax, *t) else {
            return false;
        };
        let fits = match class {
            BareClass::Literal => token_class == BareClass::Number ||
                (token_class == BareClass::Symbol && matches!(text.as_str(), "null" | "true" | "false")),
            class => class == token_class,
        };
        return fits && syntax.syntax_primitive_valid(*t, &field, text);
    }).collect();
}

fn sexpr_candidates(syntax: &Syntax, slot: &SexprSlot) -> Vec<TypeId> {
    match slot {
        SexprSlot::Any => {
            let mut out =
                syntax
                    .groups
                    .iter()
                    .filter(
                        |(group, _)| ![GROUP_JSON, GROUP_JSON_PAIRS, GROUP_ANY].contains(&group.as_str()) &&
                            !syntax.types.iter().any(|t| t.id == **group),
                    )
                    .flat_map(|(_, members)| members.iter().copied())
                    .collect::<Vec<_>>();
            out.sort();
            out.dedup();
            return out;
        },
        SexprSlot::Group(group) => return syntax.groups.get(group).cloned().unwrap_or_default(),
        SexprSlot::Type(t) => return vec![*t],
        SexprSlot::Field(..) => return vec![],
    }
}

pub fn sexpr_element_slot(syntax: &Syntax, slot: &SexprSlot) -> Result<SexprSlot, loga::Error> {
    if let SexprSlot::Field(slot_field) = slot {
        match back_of_field(&syntax.syntax_type(slot_field.type_).back, &slot_field.field).unwrap() {
            SpecBack::Array(f) | SpecBack::Record(f) | SpecBack::SubArray(f) => {
                return Ok(SexprSlot::Group(f.element.clone()));
            },
            SpecBack::Optional(f) => return Ok(SexprSlot::Group(f.element.clone())),
            _ => { },
        }
    }
    return Err(loga::err_with("The reference isn't an array field", ea!(slot = sexpr_slot_text(syntax, slot))));
}

fn sexpr_fields(back: &SpecBack, out: &mut Vec<String>) {
    match back {
        SpecBack::String(f) | SpecBack::Number(f) | SpecBack::Literal(f) => out.push(f.id.clone()),
        SpecBack::Atom(f) => out.push(f.id.clone()),
        SpecBack::Array(f) | SpecBack::Record(f) | SpecBack::SubArray(f) => out.push(f.id.clone()),
        SpecBack::Optional(f) => out.push(f.id.clone()),
        SpecBack::Pair(p) => {
            sexpr_fields(&p.key, out);
            sexpr_fields(&p.value, out);
        },
        SpecBack::FixedArray(elems) | SpecBack::FixedSubArray(elems) => {
            for e in elems {
                sexpr_fields(e, out);
            }
        },
        SpecBack::FixedRecord(entries) => {
            for e in entries {
                if let Some(v) = &e.value {
                    sexpr_fields(v, out);
                }
            }
        },
        SpecBack::Id(_) | SpecBack::FixedString(_) | SpecBack::FixedLiteral(_) => { },
    }
}

fn sexpr_first_id_unique(back: &SpecBack) -> Option<bool> {
    match back {
        SpecBack::Id(id) => return Some(id.unique),
        SpecBack::Pair(p) => return sexpr_first_id_unique(&p.key).or_else(|| sexpr_first_id_unique(&p.value)),
        SpecBack::FixedArray(elems) | SpecBack::FixedSubArray(elems) => {
            return elems.iter().find_map(sexpr_first_id_unique);
        },
        SpecBack::FixedRecord(entries) => {
            return entries.iter().filter_map(|e| e.value.as_ref()).find_map(sexpr_first_id_unique);
        },
        _ => return None,
    }
}

fn sexpr_is_number(text: &str) -> bool {
    return serde_json::from_str::<serde_json::Number>(text).is_ok();
}

pub fn sexpr_read(
    syntax: &Syntax,
    text: &str,
    slot: SexprSlot,
    mode: SexprMode,
    keep: Option<(TypeId, Vec<i64>)>,
) -> Result<SexprRead, loga::Error> {
    fn sexpr_error(text: &str, offset: usize, message: String) -> loga::Error {
        let before = &text[..offset];
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().unwrap().chars().count() + 1;
        return loga::err_with(message, ea!(line = line, column = column));
    }

    struct Reader<'a> {
        holes: HashMap<String, SexprSlot>,
        id_holes: usize,
        keep: Option<(TypeId, Vec<i64>)>,
        mode: SexprMode,
        slots: Vec<Option<Vec<i64>>>,
        syntax: &'a Syntax,
        text: &'a str,
    }

    impl<'a> Reader<'a> {
        fn atom(&mut self, node: &Node, slot: &SexprSlot) -> Result<(Value, TypeId), loga::Error> {
            let candidates = sexpr_candidates(self.syntax, slot);
            match &node.kind {
                NodeKind::List(list) => {
                    let head = &list.head;
                    let args = &list.args;
                    let Some(t) = self.syntax.types.iter().position(|t| t.id == *head) else {
                        return Err(self.error(node, format!("The syntax has no type `{}`", head)));
                    };
                    if !matches!(slot, SexprSlot::Any) && !candidates.contains(&t) {
                        return Err(
                            self.error(
                                node,
                                format!("`{}` stands where {} is", head, sexpr_slot_text(self.syntax, slot)),
                            ),
                        );
                    }
                    let fields = {
                        let mut out = vec![];
                        sexpr_fields(&self.syntax.syntax_type(t).back, &mut out);
                        out
                    };
                    if args.len() != fields.len() {
                        return Err(
                            self.error(
                                node,
                                format!(
                                    "`{}` has {} fields ({}), not {}",
                                    head,
                                    fields.len(),
                                    fields.join(", "),
                                    args.len()
                                ),
                            ),
                        );
                    }
                    let values = fields.into_iter().zip(args).collect::<HashMap<_, _>>();
                    return Ok((self.type_value(node, t, &values)?, t));
                },
                NodeKind::Symbol(text) | NodeKind::Number(text) | NodeKind::Str(text) => {
                    let types = sexpr_bare_types(self.syntax, &candidates, &node.kind);
                    let [t] = types[..] else {
                        return Err(
                            self.error(
                                node,
                                format!(
                                    "`{}` stands where {} is and picks {} types{}",
                                    text,
                                    sexpr_slot_text(self.syntax, slot),
                                    types.len(),
                                    types
                                        .iter()
                                        .map(|t| format!(" `{}`", self.syntax.syntax_type(*t).id))
                                        .collect::<String>()
                                ),
                            ),
                        );
                    };
                    let (field, _) = sexpr_bare(self.syntax, t).unwrap();
                    let bare = Node {
                        ids: None,
                        ids_ownless: false,
                        kind: match &node.kind {
                            NodeKind::Symbol(s) => NodeKind::Symbol(s.clone()),
                            NodeKind::Number(s) => NodeKind::Number(s.clone()),
                            NodeKind::Str(s) => NodeKind::Str(s.clone()),
                            _ => unreachable!(),
                        },
                        offset: node.offset,
                    };
                    let values = [(field, &bare)].into_iter().collect::<HashMap<_, _>>();
                    return Ok((self.type_value(node, t, &values)?, t));
                },
                NodeKind::Array(_) => {
                    return Err(
                        self.error(node, format!("`[` stands where {} is", sexpr_slot_text(self.syntax, slot))),
                    );
                },
                NodeKind::Hole(_) => unreachable!(),
                NodeKind::Rest(name) => {
                    return Err(
                        self.error(
                            node,
                            format!("Rest hole `$${}` stands where {} is", name, sexpr_slot_text(self.syntax, slot)),
                        ),
                    );
                },
            }
        }

        fn back_value(
            &mut self,
            node: &Node,
            t: TypeId,
            back: &SpecBack,
            values: &HashMap<String, &Node>,
            next_id: &mut usize,
        ) -> Result<Value, loga::Error> {
            match back {
                SpecBack::FixedString(s) => return Ok(Value::String(s.clone())),
                SpecBack::FixedLiteral(s) => return Ok(serialize_literal(s, false)),
                SpecBack::Id(_) => {
                    let index = *next_id;
                    *next_id += 1;
                    if let Some(Some(ids)) = self.slots.last() {
                        return Ok(Value::Number(ids[index].into()));
                    }
                    match self.mode {
                        SexprMode::Pattern => {
                            self.id_holes += 1;
                            return Ok(serde_json::json!({
                                "$hole": format !("@{}", self.id_holes)
                            }));
                        },
                        SexprMode::Template | SexprMode::Value => return Ok(Value::Number((-1).into())),
                    }
                },
                SpecBack::String(f) | SpecBack::Number(f) | SpecBack::Literal(f) => {
                    return self.field_value(values[&f.id], t, &f.id);
                },
                SpecBack::Atom(f) => return self.field_value(values[&f.id], t, &f.id),
                SpecBack::Array(f) | SpecBack::Record(f) => return self.field_value(values[&f.id], t, &f.id),
                SpecBack::Optional(f) => return self.field_value(values[&f.id], t, &f.id),
                SpecBack::Pair(_) => {
                    return Err(self.error(node, format!("`{}` is a record entry", self.syntax.syntax_type(t).id)));
                },
                SpecBack::FixedRecord(entries) => {
                    let mut out = Map::new();
                    for e in entries {
                        let Some(value) = &e.value else {
                            continue;
                        };
                        out.insert(e.key.clone(), self.back_value(node, t, value, values, next_id)?);
                    }
                    return Ok(Value::Object(out));
                },
                SpecBack::FixedArray(elems) => {
                    let mut out = vec![];
                    self.sub_array_value(node, t, elems, values, next_id, &mut out)?;
                    return Ok(Value::Array(out));
                },
                SpecBack::SubArray(_) | SpecBack::FixedSubArray(_) => {
                    unreachable!("sub arrays are only valid inside an array");
                },
            }
        }

        fn describe(&self, node: &Node) -> String {
            match &node.kind {
                NodeKind::Array(_) => return "`[...]`".to_string(),
                NodeKind::Hole(name) => return format!("`${}`", name),
                NodeKind::Rest(name) => return format!("`$${}`", name),
                NodeKind::List(list) => return format!("`({} ...)`", list.head),
                NodeKind::Number(text) | NodeKind::Symbol(text) => return format!("`{}`", text),
                NodeKind::Str(text) => return format!("`{}`", serde_json::to_string(text).unwrap()),
            }
        }

        fn element_value(&mut self, node: &Node, slot: &SexprSlot) -> Result<Value, loga::Error> {
            match &node.kind {
                NodeKind::Hole(name) => return self.hole(node, name, slot),
                NodeKind::Rest(name) => {
                    self.hole(node, name, slot)?;
                    return Ok(serde_json::json!({
                        "$rest": name
                    }));
                },
                _ => return Ok(self.atom(node, slot)?.0),
            }
        }

        fn error(&self, node: &Node, message: String) -> loga::Error {
            return sexpr_error(self.text, node.offset, message);
        }

        fn field_value(&mut self, node: &Node, t: TypeId, field: &str) -> Result<Value, loga::Error> {
            let slot = SexprSlot::Field(SexprSlotField {
                type_: t,
                field: field.to_string(),
            });
            if let NodeKind::Hole(name) = &node.kind {
                if let SpecBack::Atom(f) = back_of_field(&self.syntax.syntax_type(t).back, field).unwrap() {
                    return self.hole(node, name, &SexprSlot::Group(f.type_.clone()));
                }
                return self.hole(node, name, &slot);
            }
            if node.ids.is_some() && !matches!(node.kind, NodeKind::List(..)) {
                if !matches!(back_of_field(&self.syntax.syntax_type(t).back, field).unwrap(), SpecBack::Atom(_)) {
                    return Err(
                        self.error(
                            node,
                            format!("{} has ids, and field `{}` is a primitive", self.describe(node), field),
                        ),
                    );
                }
            }
            match back_of_field(&self.syntax.syntax_type(t).back, field).unwrap() {
                SpecBack::String(_) => {
                    let (NodeKind::Symbol(text) | NodeKind::Str(text)) = &node.kind else {
                        return Err(
                            self.error(
                                node,
                                format!("{} stands where string field `{}` is", self.describe(node), field),
                            ),
                        );
                    };
                    if !self.syntax.syntax_primitive_valid(t, field, text) {
                        return Err(
                            self.error(
                                node,
                                format!(
                                    "`{}` doesn't match the pattern of field `{}` of `{}`",
                                    text,
                                    field,
                                    self.syntax.syntax_type(t).id
                                ),
                            ),
                        );
                    }
                    return Ok(Value::String(text.clone()));
                },
                back @ (SpecBack::Number(_) | SpecBack::Literal(_)) => {
                    let number_only = matches!(back, SpecBack::Number(_));
                    let (NodeKind::Number(text) | NodeKind::Symbol(text)) = &node.kind else {
                        return Err(
                            self.error(
                                node,
                                format!("{} stands where number field `{}` is", self.describe(node), field),
                            ),
                        );
                    };
                    let value = serialize_literal(text, number_only);
                    if value.is_string() {
                        return Err(self.error(node, format!("`{}` isn't a {} for field `{}`", text, if number_only {
                            "number"
                        } else {
                            "number, `null`, `true` or `false`"
                        }, field)));
                    }
                    return Ok(value);
                },
                SpecBack::Atom(f) => return Ok(self.atom(node, &SexprSlot::Group(f.type_.clone()))?.0),
                SpecBack::Array(f) | SpecBack::SubArray(f) => {
                    let NodeKind::Array(elements) = &node.kind else {
                        return Err(
                            self.error(
                                node,
                                format!("{} stands where array field `{}` is", self.describe(node), field),
                            ),
                        );
                    };
                    let slot = SexprSlot::Group(f.element.clone());
                    return Ok(
                        Value::Array(
                            elements.iter().map(|e| self.element_value(e, &slot)).collect::<Result<_, _>>()?,
                        ),
                    );
                },
                SpecBack::Optional(f) => {
                    let NodeKind::Array(elements) = &node.kind else {
                        return Err(
                            self.error(
                                node,
                                format!("{} stands where array field `{}` is", self.describe(node), field),
                            ),
                        );
                    };
                    let mut out = Map::new();
                    match &elements[..] {
                        [] => {
                            out.insert(f.none_key.clone(), Value::Null);
                        },
                        [element] => {
                            if let NodeKind::Rest(name) = &element.kind {
                                return Err(
                                    self.error(
                                        element,
                                        format!("Rest hole `$${}` stands in optional field `{}`", name, field),
                                    ),
                                );
                            }
                            out.insert(
                                f.some_key.clone(),
                                self.element_value(element, &SexprSlot::Group(f.element.clone()))?,
                            );
                        },
                        _ => return Err(
                            self.error(
                                node,
                                format!("Optional field `{}` has at most one element, not {}", field, elements.len()),
                            ),
                        ),
                    }
                    return Ok(Value::Object(out));
                },
                SpecBack::Record(f) => {
                    let NodeKind::Array(elements) = &node.kind else {
                        return Err(
                            self.error(
                                node,
                                format!("{} stands where array field `{}` is", self.describe(node), field),
                            ),
                        );
                    };
                    let mut out = Map::new();
                    for element in elements {
                        let slot = SexprSlot::Group(f.element.clone());
                        let NodeKind::List(list) = &element.kind else {
                            return Err(
                                self.error(
                                    element,
                                    format!(
                                        "{} stands where a `{}` record entry is",
                                        self.describe(element),
                                        f.element
                                    ),
                                ),
                            );
                        };
                        let head = &list.head;
                        let args = &list.args;
                        let candidates = sexpr_candidates(self.syntax, &slot);
                        let Some(t) =
                            self
                                .syntax
                                .types
                                .iter()
                                .position(|t| t.id == *head)
                                .filter(|t| candidates.contains(t)) else {
                                return Err(
                                    self.error(
                                        element,
                                        format!("`{}` stands where {} is", head, sexpr_slot_text(self.syntax, &slot)),
                                    ),
                                );
                            };
                        let SpecBack::Pair(pair) = &self.syntax.syntax_type(t).back else {
                            unreachable!();
                        };
                        let fields = {
                            let mut names = vec![];
                            sexpr_fields(&self.syntax.syntax_type(t).back, &mut names);
                            names
                        };
                        if args.len() != fields.len() {
                            return Err(
                                self.error(
                                    element,
                                    format!(
                                        "`{}` has {} fields ({}), not {}",
                                        head,
                                        fields.len(),
                                        fields.join(", "),
                                        args.len()
                                    ),
                                ),
                            );
                        }
                        let values = fields.into_iter().zip(args).collect::<HashMap<_, _>>();
                        let mut next_id = 0;
                        let Value::String(key) = self.back_value(element, t, &pair.key, &values, &mut next_id)? else {
                            unreachable!("pair keys are strings");
                        };
                        let value = self.back_value(element, t, &pair.value, &values, &mut next_id)?;
                        out.insert(key, value);
                    }
                    return Ok(Value::Object(out));
                },
                _ => unreachable!(),
            }
        }

        fn hole(&mut self, node: &Node, name: &str, slot: &SexprSlot) -> Result<Value, loga::Error> {
            if self.mode == SexprMode::Value {
                return Err(self.error(node, format!("Hole `${}` is in a value", name)));
            }
            self.holes.entry(name.to_string()).or_insert_with(|| slot.clone());
            return Ok(serde_json::json!({
                "$hole": name
            }));
        }

        fn sub_array_value(
            &mut self,
            node: &Node,
            t: TypeId,
            elems: &[SpecBack],
            values: &HashMap<String, &Node>,
            next_id: &mut usize,
            out: &mut Vec<Value>,
        ) -> Result<(), loga::Error> {
            for e in elems {
                match e {
                    SpecBack::SubArray(f) => {
                        let field = values[&f.id];
                        let NodeKind::Array(elements) = &field.kind else {
                            return Err(
                                self.error(
                                    field,
                                    format!("{} stands where array field `{}` is", self.describe(field), f.id),
                                ),
                            );
                        };
                        for element in elements {
                            out.push(self.element_value(element, &SexprSlot::Group(f.element.clone()))?);
                        }
                    },
                    SpecBack::FixedSubArray(inner) => self.sub_array_value(node, t, inner, values, next_id, out)?,
                    e => out.push(self.back_value(node, t, e, values, next_id)?),
                }
            }
            return Ok(());
        }

        fn type_value(
            &mut self,
            node: &Node,
            t: TypeId,
            values: &HashMap<String, &Node>,
        ) -> Result<Value, loga::Error> {
            fn sexpr_id_count(back: &SpecBack) -> usize {
                match back {
                    SpecBack::Id(_) => return 1,
                    SpecBack::Pair(p) => return sexpr_id_count(&p.key) + sexpr_id_count(&p.value),
                    SpecBack::FixedArray(elems) | SpecBack::FixedSubArray(elems) => {
                        return elems.iter().map(sexpr_id_count).sum();
                    },
                    SpecBack::FixedRecord(entries) => {
                        return entries.iter().filter_map(|e| e.value.as_ref()).map(sexpr_id_count).sum();
                    },
                    _ => return 0,
                }
            }

            let back = &self.syntax.syntax_type(t).back;
            let count = sexpr_id_count(back);
            let kept = self.keep.take().filter(|(kept_type, _)| *kept_type == t).map(|(_, ids)| ids);
            if let Some(ids) = &node.ids {
                if ids.len() != count {
                    return Err(
                        self.error(
                            node,
                            format!("`{}` has {} ids, not {}", self.syntax.syntax_type(t).id, count, ids.len()),
                        ),
                    );
                }
                let ownless = sexpr_first_id_unique(back) == Some(false);
                if node.ids_ownless != ownless {
                    return Err(self.error(node, match ownless {
                        true => format!("`{}` has no id of its own, written `@/ID...`", self.syntax.syntax_type(t).id),
                        false => format!("`{}` has an id of its own, written `@ID...`", self.syntax.syntax_type(t).id),
                    }));
                }
            }
            self.slots.push(node.ids.clone().or(kept));
            let mut next_id = 0;
            let value = self.back_value(node, t, back, values, &mut next_id);
            self.slots.pop();
            return value;
        }
    }

    let node = {
        struct Lexer<'a> {
            at: usize,
            text: &'a str,
        }

        impl<'a> Lexer<'a> {
            fn ids(&mut self) -> Result<(Option<Vec<i64>>, bool), loga::Error> {
                if self.peek() != Some('@') {
                    return Ok((None, false));
                }
                self.at += 1;
                let start = self.at;
                let run = self.run();
                let ownless = run.starts_with('/');
                let mut ids = vec![];
                for part in run.strip_prefix('/').unwrap_or(&run).split('/') {
                    ids.push(
                        part
                            .parse::<i64>()
                            .map_err(
                                |_| sexpr_error(
                                    self.text,
                                    start,
                                    format!("`@{}` isn't a list of ids separated by `/`", run),
                                ),
                            )?,
                    );
                }
                return Ok((Some(ids), ownless));
            }

            fn node(&mut self) -> Result<Node, loga::Error> {
                self.skip_space();
                let offset = self.at;
                let Some(c) = self.peek() else {
                    return Err(
                        sexpr_error(self.text, offset, "The text ends where a value is expected".to_string()),
                    );
                };
                match c {
                    '(' => {
                        self.at += 1;
                        let head = self.run();
                        if head.is_empty() {
                            return Err(
                                sexpr_error(self.text, self.at, "`(` isn't followed by a type id".to_string()),
                            );
                        }
                        let (ids, ids_ownless) = self.ids()?;
                        let mut args = vec![];
                        loop {
                            self.skip_space();
                            match self.peek() {
                                Some(')') => {
                                    self.at += 1;
                                    break;
                                },
                                None => return Err(
                                    sexpr_error(self.text, offset, "This `(` is never closed".to_string()),
                                ),
                                Some(_) => args.push(self.node()?),
                            }
                        }
                        return Ok(Node {
                            ids: ids,
                            ids_ownless: ids_ownless,
                            kind: NodeKind::List(NodeList {
                                args: args,
                                head: head,
                            }),
                            offset: offset,
                        });
                    },
                    '[' => {
                        self.at += 1;
                        let mut elements = vec![];
                        loop {
                            self.skip_space();
                            match self.peek() {
                                Some(']') => {
                                    self.at += 1;
                                    break;
                                },
                                None => return Err(
                                    sexpr_error(self.text, offset, "This `[` is never closed".to_string()),
                                ),
                                Some(_) => elements.push(self.node()?),
                            }
                        }
                        return Ok(Node {
                            ids: None,
                            ids_ownless: false,
                            kind: NodeKind::Array(elements),
                            offset: offset,
                        });
                    },
                    ')' | ']' => {
                        return Err(sexpr_error(self.text, offset, format!("`{}` closes nothing", c)));
                    },
                    '"' => {
                        let mut end = self.at + 1;
                        let bytes = self.text.as_bytes();
                        loop {
                            match bytes.get(end) {
                                None => return Err(
                                    sexpr_error(self.text, offset, "This string is never closed".to_string()),
                                ),
                                Some(b'\\') => end += 2,
                                Some(b'"') => break,
                                Some(_) => end += 1,
                            }
                        }
                        let quoted = &self.text[self.at ..= end];
                        let decoded =
                            serde_json::from_str::<String>(
                                quoted,
                            ).map_err(|e| sexpr_error(self.text, offset, format!("Bad JSON string: {}", e)))?;
                        self.at = end + 1;
                        let (ids, ids_ownless) = self.ids()?;
                        return Ok(Node {
                            ids: ids,
                            ids_ownless: ids_ownless,
                            kind: NodeKind::Str(decoded),
                            offset: offset,
                        });
                    },
                    '$' => {
                        self.at += 1;
                        let rest = self.peek() == Some('$');
                        if rest {
                            self.at += 1;
                        }
                        let name = self.run();
                        if name.is_empty() {
                            return Err(
                                sexpr_error(self.text, offset, "`$` isn't followed by a hole name".to_string()),
                            );
                        }
                        return Ok(Node {
                            ids: None,
                            ids_ownless: false,
                            kind: match rest {
                                true => NodeKind::Rest(name),
                                false => NodeKind::Hole(name),
                            },
                            offset: offset,
                        });
                    },
                    '@' => {
                        return Err(sexpr_error(self.text, offset, "`@` isn't preceded by a value".to_string()));
                    },
                    _ => {
                        let run = self.run();
                        let (ids, ids_ownless) = self.ids()?;
                        let kind = if sexpr_is_number(&run) {
                            NodeKind::Number(run)
                        } else {
                            NodeKind::Symbol(run)
                        };
                        return Ok(Node {
                            ids: ids,
                            ids_ownless: ids_ownless,
                            kind: kind,
                            offset: offset,
                        });
                    },
                }
            }

            fn peek(&self) -> Option<char> {
                return self.text[self.at..].chars().next();
            }

            fn run(&mut self) -> String {
                let start = self.at;
                while let Some(c) = self.peek() {
                    if !sexpr_symbol_char(c) {
                        break;
                    }
                    self.at += c.len_utf8();
                }
                return self.text[start .. self.at].to_string();
            }

            fn skip_space(&mut self) {
                while let Some(c) = self.peek() {
                    if !c.is_whitespace() {
                        break;
                    }
                    self.at += c.len_utf8();
                }
            }
        }

        let mut lexer = Lexer {
            at: 0,
            text: text,
        };
        let node = lexer.node()?;
        lexer.skip_space();
        if lexer.at < text.len() {
            return Err(sexpr_error(text, lexer.at, "There's text after the value".to_string()));
        }
        node
    };
    let mut reader = Reader {
        holes: HashMap::new(),
        keep: keep,
        slots: vec![],
        id_holes: 0,
        mode: mode,
        syntax: syntax,
        text: text,
    };
    let (value, slot) = match (&node.kind, &slot) {
        (NodeKind::Hole(name), _) => (reader.hole(&node, name, &slot)?, slot),
        (_, SexprSlot::Field(slot_field)) => (
            reader.field_value(&node, slot_field.type_, &slot_field.field)?,
            slot,
        ),
        (_, _) => {
            let (value, t) = reader.atom(&node, &slot)?;
            (value, SexprSlot::Type(t))
        },
    };
    return Ok(SexprRead {
        holes: reader.holes,
        slot: slot,
        value: value,
    });
}

pub fn sexpr_slot_text(syntax: &Syntax, slot: &SexprSlot) -> String {
    match slot {
        SexprSlot::Any => return "an atom".to_string(),
        SexprSlot::Field(slot_field) => {
            return format!("field `{}` of `{}`", slot_field.field, syntax.syntax_type(slot_field.type_).id);
        },
        SexprSlot::Group(g) => return format!("a `{}` atom", g),
        SexprSlot::Type(t) => return format!("a `{}` atom", syntax.syntax_type(*t).id),
    }
}

fn sexpr_symbol_char(c: char) -> bool {
    return !c.is_whitespace() && !matches!(c, '(' | ')' | '[' | ']' | '"' | '@' | '$');
}

pub fn sexpr_write(
    syntax: &Syntax,
    document: &Document,
    write: SexprWrite,
    ids: bool,
    depth: Option<usize>,
) -> Result<String, loga::Error> {
    fn sexpr_is_symbol(text: &str) -> bool {
        return !text.is_empty() && text.chars().all(sexpr_symbol_char) && !sexpr_is_number(text);
    }

    struct Out {
        kind: OutKind,
        len: usize,
    }

    fn out_atom(
        syntax: &Syntax,
        document: &Document,
        atom: AtomId,
        slot: &SexprSlot,
        ids: bool,
        depth: Option<usize>,
    ) -> Out {
        let a = document.document_atom(atom);
        let t = syntax.syntax_type(a.type_);
        let id_text = if ids && !a.back_ids.is_empty() {
            format!("@{}{}", match sexpr_first_id_unique(&t.back) {
                Some(false) => "/",
                _ => "",
            }, a.back_ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join("/"))
        } else {
            String::new()
        };
        if let Some((field, class)) = sexpr_bare(syntax, a.type_) {
            let Some(Field::Primitive(text)) = a.fields.get(&field) else {
                unreachable!();
            };
            let kind = match class {
                BareClass::Str => Some(NodeKind::Str(text.clone())),
                BareClass::Symbol if sexpr_is_symbol(text) => Some(NodeKind::Symbol(text.clone())),
                BareClass::Number | BareClass::Literal if sexpr_is_number(text) => Some(
                    NodeKind::Number(text.clone()),
                ),
                BareClass::Literal if sexpr_is_symbol(text) => Some(NodeKind::Symbol(text.clone())),
                _ => None,
            };
            if let Some(kind) = kind {
                if sexpr_bare_types(syntax, &sexpr_candidates(syntax, slot), &kind) == [a.type_] {
                    let token = match &kind {
                        NodeKind::Str(s) => serde_json::to_string(s).unwrap(),
                        NodeKind::Symbol(s) | NodeKind::Number(s) => s.clone(),
                        _ => unreachable!(),
                    };
                    return out_token(format!("{}{}", token, id_text));
                }
            }
        }
        let mut children = vec![out_token(format!("{}{}", t.id, id_text))];
        if depth == Some(0) {
            children.push(out_token("…".to_string()));
            return out_group(OutKind::List, children);
        }
        let depth = depth.map(|d| d - 1);
        let mut fields = vec![];
        sexpr_fields(&t.back, &mut fields);
        for field in fields {
            let back = back_of_field(&t.back, &field).unwrap();
            children.push(match (back, a.fields.get(&field).unwrap()) {
                (back, Field::Primitive(text)) => out_primitive(back, text),
                (SpecBack::Atom(f), Field::Atom(child)) => {
                    out_atom(syntax, document, *child, &SexprSlot::Group(f.type_.clone()), ids, depth)
                },
                (back, Field::Array(elements)) => {
                    let element = match back {
                        SpecBack::Array(f) | SpecBack::Record(f) | SpecBack::SubArray(f) => &f.element,
                        SpecBack::Optional(f) => &f.element,
                        _ => unreachable!(),
                    };
                    let slot = SexprSlot::Group(element.clone());
                    out_group(
                        OutKind::Array,
                        elements.iter().map(|e| out_atom(syntax, document, *e, &slot, ids, depth)).collect(),
                    )
                },
                _ => unreachable!(),
            });
        }
        return out_group(OutKind::List, children);
    }

    fn out_group(kind: fn(Vec<Out>) -> OutKind, children: Vec<Out>) -> Out {
        let len = children.iter().map(|c| c.len).sum::<usize>() + children.len().saturating_sub(1) + 2;
        return Out {
            kind: kind(children),
            len: len,
        };
    }

    fn out_primitive(back: &SpecBack, text: &str) -> Out {
        match back {
            SpecBack::String(_) => {
                if sexpr_is_symbol(text) {
                    return out_token(text.to_string());
                }
                return out_token(serde_json::to_string(text).unwrap());
            },
            _ => return out_token(text.to_string()),
        }
    }

    fn out_text(out: &Out) -> String {
        fn out_render(out: &Out, indent: usize, text: &mut String) {
            const SEXPR_WIDTH: usize = 100;
            match &out.kind {
                OutKind::Token(t) => text.push_str(t),
                OutKind::List(children) => {
                    text.push('(');
                    let flat = indent + out.len <= SEXPR_WIDTH;
                    let mut inline = true;
                    for (i, child) in children.iter().enumerate() {
                        inline = inline && (flat || matches!(child.kind, OutKind::Token(_)));
                        if i > 0 {
                            if inline {
                                text.push(' ');
                            } else {
                                text.push('\n');
                                text.push_str(&" ".repeat(indent + 2));
                            }
                        }
                        out_render(child, indent + 2, text);
                    }
                    text.push(')');
                },
                OutKind::Array(children) => {
                    text.push('[');
                    let flat = indent + out.len <= SEXPR_WIDTH;
                    for (i, child) in children.iter().enumerate() {
                        if i > 0 {
                            if flat {
                                text.push(' ');
                            } else {
                                text.push('\n');
                                text.push_str(&" ".repeat(indent + 1));
                            }
                        }
                        out_render(child, indent + 1, text);
                    }
                    text.push(']');
                },
            }
        }

        let mut text = String::new();
        out_render(out, 0, &mut text);
        return text;
    }

    fn out_token(text: String) -> Out {
        return Out {
            len: text.chars().count(),
            kind: OutKind::Token(text),
        };
    }

    enum OutKind {
        Array(Vec<Out>),
        List(Vec<Out>),
        Token(String),
    }

    match write {
        SexprWrite::Atom(atom) => {
            let slot = sexpr_atom_slot(syntax, document, atom);
            return Ok(out_text(&out_atom(syntax, document, atom, &slot, ids, depth)));
        },
        SexprWrite::Field(write_field) => {
            let a = document.document_atom(write_field.atom);
            let back = back_of_field(&syntax.syntax_type(a.type_).back, &write_field.field).unwrap();
            match a.fields.get(&write_field.field).unwrap() {
                Field::Primitive(text) => {
                    if write_field.range.is_some() {
                        return Err(loga::err("A slice of a primitive has no s-expression"));
                    }
                    return Ok(out_text(&out_primitive(back, text)));
                },
                Field::Atom(child) => {
                    let slot = sexpr_atom_slot(syntax, document, *child);
                    return Ok(out_text(&out_atom(syntax, document, *child, &slot, ids, depth)));
                },
                Field::Array(elements) => {
                    let slot = sexpr_element_slot(syntax, &SexprSlot::Field(SexprSlotField {
                        type_: a.type_,
                        field: write_field.field.clone(),
                    }))?;
                    let (begin, end) = write_field.range.unwrap_or((0, elements.len()));
                    let end = end.min(elements.len());
                    return Ok(
                        out_text(
                            &out_group(
                                OutKind::Array,
                                elements[begin.min(end) .. end]
                                    .iter()
                                    .map(|e| out_atom(syntax, document, *e, &slot, ids, depth))
                                    .collect(),
                            ),
                        ),
                    );
                },
            }
        },
        SexprWrite::Value(write_value) => {
            fn value_out(syntax: &Syntax, slot: &SexprSlot, value: &Value, ids: bool) -> Result<Out, loga::Error> {
                let mut document = Document {
                    atoms: vec![],
                    root: TYPE_ROOT,
                };
                let mismatch = |e: Mismatch| {
                    return loga::err_with(
                        format!("The value doesn't match the syntax:\n{}", e.mismatch_format()),
                        ea!(slot = sexpr_slot_text(syntax, slot)),
                    );
                };
                match slot {
                    SexprSlot::Any => unreachable!("a value standing anywhere has a type"),
                    SexprSlot::Group(group) => {
                        let atom = match_group_into(syntax, &mut document, group, value).map_err(mismatch)?;
                        return Ok(out_atom(syntax, &document, atom, slot, ids, None));
                    },
                    SexprSlot::Type(t) => {
                        let atom = match_type_into(syntax, &mut document, *t, value).map_err(mismatch)?;
                        return Ok(out_atom(syntax, &document, atom, slot, ids, None));
                    },
                    SexprSlot::Field(slot_field) => {
                        match back_of_field(
                            &syntax.syntax_type(slot_field.type_).back,
                            &slot_field.field,
                        ).unwrap() {
                            back @ (SpecBack::String(_) | SpecBack::Number(_) | SpecBack::Literal(_)) => {
                                let text = match value {
                                    Value::String(s) => s.clone(),
                                    other => other.to_string(),
                                };
                                return Ok(out_primitive(back, &text));
                            },
                            SpecBack::Atom(f) => {
                                return value_out(syntax, &SexprSlot::Group(f.type_.clone()), value, ids);
                            },
                            SpecBack::Array(f) | SpecBack::SubArray(f) => {
                                let Value::Array(elements) = value else {
                                    return Err(loga::err_with("The value isn't an array", ea!(value = value)));
                                };
                                let element_slot = SexprSlot::Group(f.element.clone());
                                let mut children = vec![];
                                for e in elements {
                                    let atom =
                                        match_group_into(syntax, &mut document, &f.element, e).map_err(mismatch)?;
                                    children.push(out_atom(syntax, &document, atom, &element_slot, ids, None));
                                }
                                return Ok(out_group(OutKind::Array, children));
                            },
                            SpecBack::Optional(f) => {
                                let element_slot = SexprSlot::Group(f.element.clone());
                                let mut children = vec![];
                                if let Some(e) = value.get(&f.some_key) {
                                    let atom =
                                        match_group_into(syntax, &mut document, &f.element, e).map_err(mismatch)?;
                                    children.push(out_atom(syntax, &document, atom, &element_slot, ids, None));
                                }
                                return Ok(out_group(OutKind::Array, children));
                            },
                            SpecBack::Record(f) => {
                                let Value::Object(entries) = value else {
                                    return Err(loga::err_with("The value isn't a record", ea!(value = value)));
                                };
                                let element_slot = SexprSlot::Group(f.element.clone());
                                let mut children = vec![];
                                for (k, v) in entries {
                                    let atom =
                                        match_pair_into(syntax, &mut document, &f.element, k, v).map_err(mismatch)?;
                                    children.push(out_atom(syntax, &document, atom, &element_slot, ids, None));
                                }
                                return Ok(out_group(OutKind::Array, children));
                            },
                            _ => unreachable!(),
                        }
                    },
                }
            }

            return Ok(out_text(&value_out(syntax, write_value.slot, write_value.value, ids)?));
        },
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SexprMode {
    Pattern,
    Template,
    Value,
}

pub struct SexprRead {
    pub holes: HashMap<String, SexprSlot>,
    pub slot: SexprSlot,
    pub value: Value,
}

#[derive(Clone)]
pub enum SexprSlot {
    Any,
    Field(SexprSlotField),
    Group(String),
    Type(TypeId),
}

#[derive(Clone)]
pub struct SexprSlotField {
    pub field: String,
    pub type_: TypeId,
}

pub enum SexprWrite<'a> {
    Atom(AtomId),
    Field(SexprWriteField),
    Value(SexprWriteValue<'a>),
}

pub struct SexprWriteField {
    pub atom: AtomId,
    pub field: String,
    pub range: Option<(usize, usize)>,
}

pub struct SexprWriteValue<'a> {
    pub slot: &'a SexprSlot,
    pub value: &'a Value,
}
