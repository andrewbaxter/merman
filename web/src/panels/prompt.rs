use {
    crate::{
        panels::{
            Panel,
            PanelChange,
            PanelReference,
            PanelResult,
        },
        presentation::{
            PresentationListRow,
            PresentationPanelPrompt,
            presentation_list_row,
            presentation_panel_prompt,
        },
    },
    gloo_events::EventListener,
    merman_core::keys::Action,
    rooting::El,
    std::{
        cell::RefCell,
        rc::{
            Rc,
            Weak,
        },
    },
    wasm_bindgen::JsCast,
    web_sys::{
        HtmlInputElement,
        KeyboardEvent,
        MouseEvent,
        Node,
    },
};

pub type PromptAct = Rc<dyn Fn(Rc<dyn Panel>, String) -> PanelResult>;

pub struct PromptPanel {
    act: PromptAct,
    input: El,
    listener: RefCell<Option<EventListener>>,
    root: El,
    suggestion_els: RefCell<Vec<El>>,
    suggestions: Vec<String>,
    suggestions_el: El,
    suggestions_state: RefCell<(Vec<String>, Option<usize>)>,
    this: Weak<PromptPanel>,
}

impl PromptPanel {
    fn prompt_draw(&self) {
        let state = self.suggestions_state.borrow();
        let rows = state.0.iter().enumerate().map(|(i, suggestion)| {
            return presentation_list_row(PresentationListRow {
                icon: None,
                spans: vec![],
                text: suggestion.clone(),
                marks: vec![],
                faded: false,
                error: false,
                selected: state.1 == Some(i),
                children: vec![],
            }).root;
        }).collect::<Vec<_>>();
        self.suggestions_el.ref_clear();
        self.suggestions_el.ref_extend(rows.clone());
        *self.suggestion_els.borrow_mut() = rows;
        return;
    }

    fn prompt_filter(&self) {
        let typed = self.prompt_value().to_lowercase();
        let matches =
            self.suggestions.iter().filter(|s| s.to_lowercase().contains(&typed)).cloned().collect::<Vec<_>>();
        *self.suggestions_state.borrow_mut() = (matches, None);
        self.prompt_draw();
        return;
    }

    pub fn prompt_new(
        title: &str,
        initial: &str,
        secret: bool,
        suggestions: Vec<String>,
        act: PromptAct,
    ) -> Rc<PromptPanel> {
        let ret = presentation_panel_prompt(PresentationPanelPrompt {
            title: title.to_string(),
            initial: initial.to_string(),
            secret: secret,
        });
        let panel = Rc::new_cyclic(|this| PromptPanel {
            act: act,
            input: ret.input,
            listener: RefCell::new(None),
            root: ret.root,
            suggestion_els: RefCell::new(vec![]),
            suggestions: suggestions,
            suggestions_el: ret.suggestions,
            suggestions_state: RefCell::new((vec![], None)),
            this: this.clone(),
        });
        *panel.listener.borrow_mut() = Some(EventListener::new(&panel.input.raw(), "input", {
            let this = panel.this.clone();
            move |_| {
                if let Some(this) = this.upgrade() {
                    this.prompt_filter();
                }
            }
        }));
        panel.prompt_filter();
        return panel;
    }

    fn prompt_submit(&self, text: String) -> PanelResult {
        let this: Rc<dyn Panel> = self.this.upgrade().unwrap();
        return (self.act)(this, text);
    }

    fn prompt_value(&self) -> String {
        return self.input.raw().dyn_into::<HtmlInputElement>().unwrap().value();
    }
}

impl Panel for PromptPanel {
    fn panel_attach(&self) -> El {
        return self.root.clone();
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
        let input = self.input.raw().dyn_into::<HtmlInputElement>().unwrap();
        if focused {
            _ = input.focus();
        } else {
            _ = input.blur();
        }
        return;
    }

    fn panel_key(&self, e: &KeyboardEvent) -> PanelResult {
        match e.key().as_str() {
            "Enter" => {
                let highlighted = {
                    let state = self.suggestions_state.borrow();
                    state.1.map(|i| state.0[i].clone())
                };
                let text = highlighted.unwrap_or_else(|| self.prompt_value());
                return self.prompt_submit(text);
            },
            "Escape" => return PanelResult::Unused(Action::PanelExit),
            key @ ("ArrowDown" | "ArrowUp") => {
                {
                    let mut state = self.suggestions_state.borrow_mut();
                    let count = state.0.len();
                    if count == 0 {
                        return PanelResult::Ignored;
                    }
                    state.1 = Some(match (key, state.1) {
                        ("ArrowDown", None) => 0,
                        ("ArrowDown", Some(i)) => (i + 1) % count,
                        (_, None) => count - 1,
                        (_, Some(i)) => (i + count - 1) % count,
                    });
                }
                self.prompt_draw();
                return PanelResult::Used;
            },
            "Tab" => {
                let completion = {
                    let state = self.suggestions_state.borrow();
                    state.0.get(state.1.unwrap_or(0)).cloned()
                };
                let Some(completion) = completion else {
                    return PanelResult::Ignored;
                };
                self.input.raw().dyn_into::<HtmlInputElement>().unwrap().set_value(&completion);
                self.prompt_filter();
                return PanelResult::Used;
            },
            _ => return PanelResult::Ignored,
        }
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
        if e.button() != 0 {
            return PanelResult::Ignored;
        }
        let Some(target) = e.target().and_then(|t| t.dyn_into::<Node>().ok()) else {
            return PanelResult::Ignored;
        };
        let Some(index) =
            self.suggestion_els.borrow().iter().position(|row| row.raw().contains(Some(&target))) else {
                return PanelResult::Ignored;
            };
        let suggestion = self.suggestions_state.borrow().0[index].clone();
        return self.prompt_submit(suggestion);
    }

    fn panel_parent(&self) -> Option<String> {
        return None;
    }

    fn panel_path(&self) -> String {
        return String::new();
    }

    fn panel_reference(&self) -> Option<PanelReference> {
        return None;
    }

    fn panel_select(&self, _location: &str) { }

    fn panel_selection(&self) -> Option<(bool, String)> {
        return None;
    }

    fn panel_size(&self) -> f64 {
        return 12.;
    }
}
