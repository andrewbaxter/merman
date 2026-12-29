use {
    crate::{
        client::Client,
        panels::{
            Panel,
            PanelChange,
            PanelReference,
            PanelResult,
            panel_key_stroke,
            pick::PickPanel,
            toolbar::Toolbar,
        },
        presentation::{
            AiMessageKind,
            AiSegment,
            Icon,
            MarkdownMark,
            PresentationAiMessage,
            PresentationAiOlder,
            PresentationAiTool,
            PresentationPanelAi,
            presentation_ai_message,
            presentation_ai_older,
            presentation_ai_tool,
            presentation_panel_ai,
        },
    },
    gloo_render::{
        AnimationFrame,
        request_animation_frame,
    },
    gloo_utils::window,
    merman_api::{
        AiMessage,
        AiRole,
        AiStatus,
        ReqAiContextLimit,
        ReqAiHistory,
        ReqAiSend,
    },
    merman_core::{
        cursor::CursorKind,
        direction::DirectionConvert,
        keys::{
            Action,
            KeyResolve,
            Keymap,
        },
        spec::SpecDirection,
    },
    pulldown_cmark::{
        Event as MdEvent,
        Options,
        Parser,
        Tag,
    },
    rooting::El,
    std::{
        cell::{
            Cell,
            RefCell,
        },
        collections::HashSet,
        rc::{
            Rc,
            Weak,
        },
    },
    wasm_bindgen::{
        JsCast,
        JsValue,
    },
    web_sys::{
        HtmlElement,
        KeyboardEvent,
        MouseEvent,
        Node,
    },
};

pub struct Ai {
    attach_frame: RefCell<Option<AnimationFrame>>,
    pub changed: RefCell<Option<Rc<dyn Fn(AiStatus)>>>,
    pub client: Client,
    context_limit: Cell<Option<u64>>,
    element: El,
    focused: Cell<bool>,
    history: Cell<bool>,
    input: El,
    keys: Keymap,
    log: El,
    message_toolbars: RefCell<Vec<(Toolbar<Action>, El, String)>>,
    messages: RefCell<Vec<AiMessage>>,
    messages_el: El,
    older: El,
    open: RefCell<HashSet<usize>>,
    reference: RefCell<Option<String>>,
    selection: RefCell<Option<(Node, Node, String)>>,
    start: Cell<usize>,
    pub status: Cell<AiStatus>,
    stick: Cell<bool>,
    this: Weak<Ai>,
    toolbar: Toolbar<AiToolbarAction>,
}

impl Ai {
    pub fn ai_append(&self, text: &str) {
        let input = html(&self.input);
        input.set_inner_text(&format!("{}{}", input.inner_text(), text));
        self.ai_focus();
        return;
    }

    fn ai_focus(&self) {
        let input = html(&self.input);
        _ = input.focus();
        if let Ok(Some(selection)) = window().get_selection() {
            _ = selection.select_all_children(&input);
            _ = selection.collapse_to_end();
        }
        return;
    }

    pub fn ai_load(self: &Rc<Self>) {
        wasm_bindgen_futures::spawn_local({
            let ai = self.clone();
            async move {
                match ai.client.client_send(ReqAiHistory {}).await {
                    Ok(history) => {
                        ai.context_limit.set(history.context_limit);
                        *ai.messages.borrow_mut() = history.messages;
                        ai.open.borrow_mut().clear();
                        ai.ai_status(history.status);
                        ai.ai_render(false);
                    },
                    Err(e) => ai.ai_message(AiMessage {
                        role: AiRole::System,
                        text: e,
                        time: js_sys::Date::now() as u64,
                    }),
                }
            }
        });
        return;
    }

    pub fn ai_message(&self, message: AiMessage) {
        self.messages.borrow_mut().push(message);
        self.ai_render(true);
        return;
    }

    pub fn ai_new(keys: Keymap, client: Client) -> Rc<Ai> {
        let toolbar =
            Toolbar::toolbar_new(
                vec![
                    (
                        AiToolbarAction::Compact,
                        Icon::Compress,
                        "Compact: summarize the session so far to free up context",
                    ),
                    (AiToolbarAction::Model, Icon::Psychology, "Model: choose the model"),
                    (
                        AiToolbarAction::ContextLimit,
                        Icon::DataUsage,
                        "Context limit: compact the session when its context reaches this size",
                    ),
                ],
            );
        let ret = presentation_panel_ai(PresentationPanelAi { toolbar: toolbar.root.clone() });
        let older = ret.older;
        let log = ret.log;
        let ai = Rc::new_cyclic(|this| Ai {
            attach_frame: RefCell::new(None),
            changed: RefCell::new(None),
            client: client,
            context_limit: Cell::new(None),
            element: ret.root,
            focused: Cell::new(false),
            start: Cell::new(0),
            status: Cell::new(AiStatus::Off),
            stick: Cell::new(true),
            log: log.clone(),
            older: older.clone(),
            open: RefCell::new(HashSet::new()),
            message_toolbars: RefCell::new(vec![]),
            messages_el: ret.messages.clone(),
            input: ret.input,
            keys: keys,
            messages: RefCell::new(vec![]),
            reference: RefCell::new(None),
            selection: RefCell::new(None),
            history: Cell::new(false),
            this: this.clone(),
            toolbar: toolbar,
        });
        older.ref_on("click", {
            let ai: Weak<Ai> = Rc::downgrade(&ai);
            move |_| {
                let Some(ai) = ai.upgrade() else {
                    return;
                };
                ai.history.set(!ai.history.get());
                ai.ai_render(false);
            }
        });
        ret.messages.ref_on("mousedown", {
            let ai: Weak<Ai> = Rc::downgrade(&ai);
            move |_| {
                let Some(ai) = ai.upgrade() else {
                    return;
                };
                *ai.selection.borrow_mut() =
                    window().get_selection().ok().flatten().filter(|s| !s.is_collapsed()).and_then(|s| {
                        return Some((s.anchor_node()?, s.focus_node()?, String::from(s.to_string())));
                    });
            }
        });
        log.ref_on("scroll", {
            let ai: Weak<Ai> = Rc::downgrade(&ai);
            move |_| {
                let Some(ai) = ai.upgrade() else {
                    return;
                };
                let log = ai.log.raw();
                ai.stick.set(log.scroll_top() + log.client_height() >= log.scroll_height() - 1);
            }
        });
        log.ref_on_resize({
            let ai: Weak<Ai> = Rc::downgrade(&ai);
            move |_, _, block_size| {
                let Some(ai) = ai.upgrade() else {
                    return;
                };
                if block_size == 0. {
                    return;
                }
                ai.ai_scroll();
            }
        });
        ai.ai_load();
        return ai;
    }

    fn ai_render(&self, keep: bool) {
        let messages = self.messages.borrow();
        let mut start = 0;
        if !self.history.get() {
            let mut turns = 0;
            for (i, m) in messages.iter().enumerate().rev() {
                if m.role == AiRole::User {
                    turns += 1;
                    if turns == 5 {
                        start = i;
                        break;
                    }
                }
            }
            if keep && !self.stick.get() {
                start = start.min(self.start.get());
            }
        }
        self.start.set(start);
        self.older.ref_clear();
        if self.history.get() {
            self
                .older
                .ref_push(
                    presentation_ai_older(PresentationAiOlder { text: "Show recent messages only".to_string() }).root,
                );
        } else if start > 0 {
            self
                .older
                .ref_push(
                    presentation_ai_older(PresentationAiOlder { text: "View older messages".to_string() }).root,
                );
        }
        let mut toolbars = vec![];
        let rows = messages[start..].iter().enumerate().map(|(i, m)| {
            let time =
                js_sys::Date::new(&JsValue::from_f64(m.time as f64))
                    .to_locale_time_string("default")
                    .as_string()
                    .unwrap_or_default();
            let kind = match m.role {
                AiRole::User => AiMessageKind::User,
                AiRole::Assistant => AiMessageKind::Assistant,
                AiRole::Tool => AiMessageKind::Tool,
                AiRole::System => AiMessageKind::System,
            };
            if m.role == AiRole::Tool {
                let (name, input) = m.text.split_once(' ').unwrap_or((&m.text, ""));
                let input_json = serde_json::from_str::<serde_json::Value>(input).unwrap_or_default();
                let gist =
                    input_json
                        .get("description")
                        .and_then(|d| d.as_str())
                        .or_else(|| input_json.as_object().and_then(|o| o.values().find_map(|v| v.as_str())))
                        .unwrap_or_default()
                        .lines()
                        .next()
                        .unwrap_or_default();
                let index = start + i;
                let details = presentation_ai_tool(PresentationAiTool {
                    time: time,
                    name: name.to_string(),
                    gist: gist.to_string(),
                    body: input.to_string(),
                    open: self.open.borrow().contains(&index),
                }).root;
                details.ref_on("toggle", {
                    let ai = self.this.clone();
                    let details = details.weak();
                    move |_| {
                        let (Some(ai), Some(details)) = (ai.upgrade(), details.upgrade()) else {
                            return;
                        };
                        if details.raw().has_attribute("open") {
                            ai.open.borrow_mut().insert(index);
                        } else {
                            ai.open.borrow_mut().remove(&index);
                        }
                    }
                });
                return details;
            }
            if m.role == AiRole::System {
                return presentation_ai_message(PresentationAiMessage {
                    kind: kind,
                    time: time,
                    toolbar: None,
                    segments: vec![AiSegment {
                        text: m.text.clone(),
                        marks: vec![],
                    }],
                }).root;
            }
            let mut marks = vec![];
            for (event, range) in Parser::new_ext(&m.text, Options::ENABLE_STRIKETHROUGH).into_offset_iter() {
                let mark = match event {
                    MdEvent::Start(Tag::Heading { .. }) => MarkdownMark::Heading,
                    MdEvent::Start(Tag::CodeBlock(_)) | MdEvent::Code(_) => MarkdownMark::Code,
                    MdEvent::Start(Tag::Link { .. }) => MarkdownMark::Link,
                    MdEvent::Start(Tag::Emphasis) => MarkdownMark::Emphasis,
                    MdEvent::Start(Tag::Strong) => MarkdownMark::Strong,
                    _ => continue,
                };
                marks.push((range, mark));
            }
            let mut cuts = vec![0, m.text.len()];
            for (range, _) in &marks {
                cuts.push(range.start);
                cuts.push(range.end);
            }
            cuts.sort();
            cuts.dedup();
            let toolbar =
                Toolbar::toolbar_new(
                    vec![
                        (
                            Action::AiOpenReference,
                            Icon::CallSplit,
                            "New thread about this message, or the selected part of it",
                        ),
                        (
                            Action::AiReferenceAppend,
                            Icon::ChatBubble,
                            "Quote this message, or the selected part of it, in the prompt",
                        ),
                    ],
                );
            let root = presentation_ai_message(PresentationAiMessage {
                kind: kind,
                time: time,
                toolbar: Some(toolbar.root.clone()),
                segments: cuts.windows(2).map(|cut| AiSegment {
                    text: m.text[cut[0] .. cut[1]].to_string(),
                    marks: marks
                        .iter()
                        .filter(|(range, _)| range.start <= cut[0] && cut[1] <= range.end)
                        .map(|(_, mark)| *mark)
                        .collect(),
                }).collect(),
            }).root;
            toolbars.push((toolbar, root.clone(), m.text.clone()));
            return root;
        }).collect::<Vec<_>>();
        *self.message_toolbars.borrow_mut() = toolbars;
        self.messages_el.ref_clear();
        self.messages_el.ref_extend(rows);
        self.ai_scroll();
        return;
    }

    fn ai_scroll(&self) {
        if self.stick.get() {
            let log = self.log.raw();
            log.set_scroll_top(log.scroll_height());
        }
        return;
    }

    pub fn ai_send(self: &Rc<Self>, text: String) {
        wasm_bindgen_futures::spawn_local({
            let ai = self.clone();
            async move {
                if let Err(e) = ai.client.client_send(ReqAiSend { text: text }).await {
                    ai.ai_message(AiMessage {
                        role: AiRole::System,
                        text: e,
                        time: js_sys::Date::now() as u64,
                    });
                }
            }
        });
        return;
    }

    pub fn ai_status(&self, status: AiStatus) {
        if self.status.replace(status) == status {
            return;
        }
        let changed = self.changed.borrow().clone();
        if let Some(changed) = changed {
            changed(status);
        }
        return;
    }
}

impl Panel for Ai {
    fn panel_attach(&self) -> El {
        *self.attach_frame.borrow_mut() = Some(request_animation_frame({
            let ai = self.this.clone();
            move |_| {
                let Some(ai) = ai.upgrade() else {
                    return;
                };
                ai.ai_scroll();
                if ai.focused.get() {
                    ai.ai_focus();
                }
            }
        }));
        return self.element.clone();
    }

    fn panel_changed(&self, _path: &str) -> Option<PanelChange> {
        return None;
    }

    fn panel_cursor_reference(&self) -> Option<String> {
        return None;
    }

    fn panel_detach(&self) { }

    fn panel_editable(&self, _editable: bool) { }

    fn panel_focusable(&self) -> bool {
        return true;
    }

    fn panel_focused(&self, focused: bool) {
        self.focused.set(focused);
        if focused {
            self.ai_focus();
        } else {
            _ = html(&self.input).blur();
        }
        return;
    }

    fn panel_key(&self, e: &KeyboardEvent) -> PanelResult {
        if e.key() == "Enter" && !e.shift_key() {
            let input = html(&self.input);
            let text = input.inner_text().trim().to_string();
            if text.is_empty() {
                return PanelResult::Used;
            }
            input.set_inner_text("");
            let Some(ai) = self.this.upgrade() else {
                return PanelResult::Used;
            };
            ai.ai_send(text);
            return PanelResult::Used;
        }
        let Some(stroke) =
            panel_key_stroke(e, DirectionConvert::new(SpecDirection::Right, SpecDirection::Down)) else {
                return PanelResult::Ignored;
            };
        let KeyResolve::Action(action @ (Action::Exit | Action::HistoryBack | Action::HistoryForward)) =
            self.keys.keymap_read(&mut vec![], stroke, Some(CursorKind::Primitive), false) else {
                return PanelResult::Ignored;
            };
        return PanelResult::Unused(action);
    }

    fn panel_lang_errors(&self, _path: &str, _errors: &[merman_langserver::CompileError]) { }

    fn panel_lang_nodes(
        &self,
        _path: &str,
        _nodes: &[crate::lang::LangNode],
        _lang: &std::rc::Rc<crate::lang::Lang>,
    ) {
    }

    fn panel_mouse(&self, e: &MouseEvent) -> PanelResult {
        const CONTEXT_LIMITS: [(Option<u64>, &str); 3] =
            [(None, "Model max"), (Some(300000), "300k"), (Some(500000), "500k")];
        const MODELS: [(&str, &str); 4] =
            [("", "Default"), ("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku")];
        let Some(ai) = self.this.upgrade() else {
            return PanelResult::Ignored;
        };
        let chosen =
            self
                .message_toolbars
                .borrow()
                .iter()
                .find_map(
                    |(toolbar, root, text)| Some((toolbar.toolbar_action(e)?, root.clone(), text.clone())),
                );
        if let Some((action, root, text)) = chosen {
            let selected =
                self
                    .selection
                    .borrow()
                    .as_ref()
                    .filter(
                        |(anchor, focus, _)| root.raw().contains(Some(anchor)) &&
                            root.raw().contains(Some(focus)),
                    )
                    .map(|(_, _, selected)| selected.clone());
            *self.reference.borrow_mut() = Some(selected.unwrap_or(text));
            return PanelResult::Unused(action);
        }
        match self.toolbar.toolbar_action(e) {
            Some(AiToolbarAction::Compact) => ai.ai_send("/compact".to_string()),
            Some(AiToolbarAction::Model) => return PanelResult::Open(
                Rc::new(
                    PickPanel::pick_new(
                        self.keys.clone(),
                        "Which model should Claude use?".to_string(),
                        MODELS.iter().map(|(_, name)| name.to_string()).collect(),
                        Some(0),
                        Box::new({
                            let ai = self.this.clone();
                            move |index| {
                                if let Some(ai) = ai.upgrade() {
                                    ai.ai_send(format!("/model {}", MODELS[index].0).trim_end().to_string());
                                }
                            }
                        }),
                    ),
                ),
            ),
            Some(AiToolbarAction::ContextLimit) => return PanelResult::Open(
                Rc::new(
                    PickPanel::pick_new(
                        self.keys.clone(),
                        "Compact the session when its context reaches what size?".to_string(),
                        CONTEXT_LIMITS.iter().map(|(_, name)| name.to_string()).collect(),
                        CONTEXT_LIMITS.iter().position(|(limit, _)| *limit == self.context_limit.get()),
                        Box::new({
                            let ai = self.this.clone();
                            move |index| {
                                let Some(ai) = ai.upgrade() else {
                                    return;
                                };
                                let limit = CONTEXT_LIMITS[index].0;
                                wasm_bindgen_futures::spawn_local(async move {
                                    match ai.client.client_send(ReqAiContextLimit { limit: limit }).await {
                                        Ok(_) => ai.context_limit.set(limit),
                                        Err(e) => ai.ai_message(AiMessage {
                                            role: AiRole::System,
                                            text: e,
                                            time: js_sys::Date::now() as u64,
                                        }),
                                    }
                                });
                            }
                        }),
                    ),
                ),
            ),
            None => return PanelResult::Ignored,
        }
        return PanelResult::Used;
    }

    fn panel_parent(&self) -> Option<String> {
        return None;
    }

    fn panel_path(&self) -> String {
        return String::new();
    }

    fn panel_reference(&self) -> Option<PanelReference> {
        return Some(PanelReference {
            location: None,
            quote: Some(self.reference.borrow().clone()?),
        });
    }

    fn panel_select(&self, _location: &str) { }

    fn panel_selection(&self) -> Option<(bool, String)> {
        return None;
    }

    fn panel_size(&self) -> f64 {
        return 30.;
    }
}

#[derive(Clone, Copy)]
enum AiToolbarAction {
    Compact,
    ContextLimit,
    Model,
}

fn html(e: &El) -> HtmlElement {
    return e.raw().dyn_into().unwrap();
}
