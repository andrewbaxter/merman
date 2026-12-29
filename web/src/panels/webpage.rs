use {
    crate::{
        lang::{
            EXPORTER_DIR_HTML,
            Lang,
        },
        panels::{
            Panel,
            PanelChange,
            PanelReference,
            PanelResult,
            panel_key_stroke,
        },
        presentation::presentation_panel_webpage,
    },
    gloo_events::{
        EventListener,
        EventListenerOptions,
    },
    merman_api::{
        EXPORT_PATH,
        ExportOpen,
        ExportOpenLocal,
        ReqLangExportOpen,
    },
    merman_core::{
        direction::DirectionConvert,
        keys::{
            Action,
            KeyResolve,
            KeyStroke,
            Keymap,
        },
        spec::SpecDirection,
    },
    merman_langserver::CompileError,
    rooting::El,
    std::{
        cell::{
            Cell,
            RefCell,
        },
        rc::{
            Rc,
            Weak,
        },
    },
    wasm_bindgen::JsCast,
    web_sys::{
        HtmlIFrameElement,
        KeyboardEvent,
        KeyboardEventInit,
        MouseEvent,
        MouseEventInit,
    },
};

struct State {
    element: El,
    frame: HtmlIFrameElement,
    keys: Keymap,
    lang: Rc<Lang>,
    loaded: Cell<Option<i64>>,
    page_listeners: RefCell<Vec<EventListener>>,
    path: String,
    pending: RefCell<Vec<KeyStroke>>,
    status: El,
}

fn webpage_refresh(state: &Rc<State>) {
    let Some(export) = state.lang.lang_export(&state.path) else {
        if state.loaded.get().is_none() {
            state.status.ref_text("Waiting for the page's build");
        }
        return;
    };
    if state.loaded.get() == Some(export.ended_ms) {
        return;
    }
    state.loaded.set(Some(export.ended_ms));
    if export.exporter != EXPORTER_DIR_HTML {
        state.status.ref_text(&format!("The module exports {}, not a webpage", export.exporter));
        return;
    }
    state.status.ref_text("Loading");
    let open = ReqLangExportOpen { export: ExportOpen::Local(ExportOpenLocal {
        import_state: export.import_state,
        server: export.server,
        source: export.source,
    }) };
    wasm_bindgen_futures::spawn_local({
        let client = state.lang.client.clone();
        let state: Weak<State> = Rc::downgrade(state);
        let loaded = export.ended_ms;
        async move {
            let opened = client.client_send(open).await;
            let Some(state) = state.upgrade() else {
                return;
            };
            if state.loaded.get() != Some(loaded) {
                return;
            }
            match opened {
                Ok(opened) => {
                    state.frame.set_src(&format!("{}{}/index.html", client.client_url(EXPORT_PATH), opened.id));
                },
                Err(e) => {
                    state.status.ref_text(&e);
                },
            }
        }
    });
    return;
}

pub struct WebpagePanel(Rc<State>);

impl WebpagePanel {
    pub fn webpage_new(keys: Keymap, lang: Rc<Lang>, path: String) -> WebpagePanel {
        let ret = presentation_panel_webpage();
        ret.status.ref_text("Loading");
        let state = Rc::new(State {
            element: ret.root,
            frame: ret.frame.raw().dyn_into::<HtmlIFrameElement>().unwrap(),
            keys: keys,
            lang: lang,
            loaded: Cell::new(None),
            page_listeners: RefCell::new(vec![]),
            path: path,
            pending: RefCell::new(vec![]),
            status: ret.status,
        });
        state.element.ref_own(|_| EventListener::new(&state.frame, "load", {
            let state: Weak<State> = Rc::downgrade(&state);
            move |_| {
                let Some(state) = state.upgrade() else {
                    return;
                };
                if state.frame.src().is_empty() {
                    return;
                }
                let Some(page) = state.frame.content_document() else {
                    state.status.ref_text("The page's document isn't readable");
                    return;
                };
                state.status.ref_text("");
                let mut listeners = vec![];
                listeners.push(
                    EventListener::new_with_options(&page, "keydown", EventListenerOptions::enable_prevent_default(), {
                        let state: Weak<State> = Rc::downgrade(&state);
                        move |e| {
                            let Some(state) = state.upgrade() else {
                                return;
                            };
                            let e: &KeyboardEvent = e.unchecked_ref();
                            let init = KeyboardEventInit::new();
                            init.set_bubbles(true);
                            init.set_cancelable(true);
                            init.set_key(&e.key());
                            init.set_code(&e.code());
                            init.set_repeat(e.repeat());
                            init.set_ctrl_key(e.ctrl_key());
                            init.set_alt_key(e.alt_key());
                            init.set_shift_key(e.shift_key());
                            init.set_meta_key(e.meta_key());
                            let copy = KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init).unwrap();
                            if !state.frame.dispatch_event(&copy).unwrap() {
                                e.prevent_default();
                            }
                        }
                    }),
                );
                listeners.push(EventListener::new(&page, "mousedown", {
                    let state: Weak<State> = Rc::downgrade(&state);
                    move |e| {
                        let Some(state) = state.upgrade() else {
                            return;
                        };
                        let e: &MouseEvent = e.unchecked_ref();
                        let init = MouseEventInit::new();
                        init.set_bubbles(true);
                        init.set_button(e.button());
                        let copy = MouseEvent::new_with_mouse_event_init_dict("mousedown", &init).unwrap();
                        state.frame.dispatch_event(&copy).unwrap();
                    }
                }));
                *state.page_listeners.borrow_mut() = listeners;
            }
        }));
        webpage_refresh(&state);
        return WebpagePanel(state);
    }
}

impl Panel for WebpagePanel {
    fn panel_attach(&self) -> El {
        return self.0.element.clone();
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

    fn panel_focused(&self, _focused: bool) { }

    fn panel_key(&self, e: &KeyboardEvent) -> PanelResult {
        let state = &self.0;
        let Some(stroke) =
            panel_key_stroke(e, DirectionConvert::new(SpecDirection::Right, SpecDirection::Down)) else {
                return PanelResult::Ignored;
            };
        match state.keys.keymap_read(&mut state.pending.borrow_mut(), stroke, None, false) {
            KeyResolve::Action(Action::PanelExit) => return PanelResult::Unused(Action::PanelExit),
            KeyResolve::Pending => return PanelResult::Used,
            KeyResolve::Action(_) | KeyResolve::Unbound | KeyResolve::Type => return PanelResult::Ignored,
        }
    }

    fn panel_lang_errors(&self, path: &str, _errors: &[CompileError]) {
        if path == self.0.path {
            webpage_refresh(&self.0);
        }
        return;
    }

    fn panel_lang_nodes(
        &self,
        _path: &str,
        _nodes: &[crate::lang::LangNode],
        _lang: &std::rc::Rc<crate::lang::Lang>,
    ) {
    }

    fn panel_mouse(&self, _e: &MouseEvent) -> PanelResult {
        return PanelResult::Ignored;
    }

    fn panel_parent(&self) -> Option<String> {
        return None;
    }

    fn panel_path(&self) -> String {
        return self.0.path.clone();
    }

    fn panel_reference(&self) -> Option<PanelReference> {
        return None;
    }

    fn panel_select(&self, _location: &str) { }

    fn panel_selection(&self) -> Option<(bool, String)> {
        return None;
    }

    fn panel_size(&self) -> f64 {
        return 30.;
    }
}
