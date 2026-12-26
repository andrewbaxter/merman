use {
    crate::panels::{
        Panel,
        PanelChange,
        PanelResult,
    },
    gloo_events::EventListener,
    merman_core::keys::Action,
    rooting::{
        El,
        el,
    },
    std::{
        cell::RefCell,
        rc::{
            Rc,
            Weak,
        },
    },
    wasm_bindgen::JsCast,
    web_sys::{
        Element,
        HtmlInputElement,
        KeyboardEvent,
        MouseEvent,
    },
};

pub type PromptAct = Rc<dyn Fn(Rc<dyn Panel>, String) -> PanelResult>;

pub struct PromptPanel {
    act: PromptAct,
    element: RefCell<Option<El>>,
    input: El,
    listener: RefCell<Option<EventListener>>,
    suggestions: Vec<String>,
    suggestions_el: El,
    suggestions_state: RefCell<(Vec<String>, Option<usize>)>,
    this: Weak<PromptPanel>,
    title: String,
}

impl PromptPanel {
    fn prompt_draw(&self) {
        let state = self.suggestions_state.borrow();
        self.suggestions_el.ref_clear();
        self.suggestions_el.ref_extend(state.0.iter().enumerate().map(|(i, suggestion)| {
            let row = el("div").classes(&["merman_row"]).attr("data-suggestion", &i.to_string());
            if state.1 == Some(i) {
                row.ref_classes(&["merman_row_select"]);
            }
            return row.push(el("span").classes(&["merman_name"]).text(suggestion));
        }).collect());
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
        let input = el("input").attr("type", if secret {
            "password"
        } else {
            "text"
        }).classes(&["merman_prompt_input"]);
        input.raw().dyn_into::<HtmlInputElement>().unwrap().set_value(initial);
        let panel = Rc::new_cyclic(|this| PromptPanel {
            act: act,
            element: RefCell::new(None),
            input: input,
            listener: RefCell::new(None),
            suggestions: suggestions,
            suggestions_el: el("div").classes(&["merman_prompt_suggestions"]),
            suggestions_state: RefCell::new((vec![], None)),
            this: this.clone(),
            title: title.to_string(),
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
        let element =
            el("div")
                .classes(&["merman_panel", "merman_panel_prompt"])
                .push(el("div").classes(&["merman_prompt_title"]).text(&self.title))
                .push(self.input.clone())
                .push(self.suggestions_el.clone());
        *self.element.borrow_mut() = Some(element.clone());
        return element;
    }

    fn panel_changed(&self, _path: &str) -> Option<PanelChange> {
        return None;
    }

    fn panel_cursor_reference(&self) -> Option<String> {
        return None;
    }

    fn panel_detach(&self) {
        *self.element.borrow_mut() = None;
        return;
    }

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

    fn panel_mouse(&self, e: &MouseEvent) -> PanelResult {
        if e.button() != 0 {
            return PanelResult::Ignored;
        }
        let Some(row) =
            e
                .target()
                .and_then(|t| t.dyn_into::<Element>().ok())
                .and_then(|t| t.closest("[data-suggestion]").ok().flatten()) else {
                return PanelResult::Ignored;
            };
        let index = row.get_attribute("data-suggestion").unwrap().parse::<usize>().unwrap();
        let suggestion = self.suggestions_state.borrow().0[index].clone();
        return self.prompt_submit(suggestion);
    }

    fn panel_parent(&self) -> Option<String> {
        return None;
    }

    fn panel_path(&self) -> String {
        return String::new();
    }

    fn panel_reference(&self) -> Option<String> {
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
