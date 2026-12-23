use {
    crate::panels::{
        Panel,
        PanelChange,
        PanelResult,
    },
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
    this: Weak<PromptPanel>,
    title: String,
}

impl PromptPanel {
    pub fn prompt_new(title: &str, initial: &str, secret: bool, act: PromptAct) -> Rc<PromptPanel> {
        let input = el("input").attr("type", if secret {
            "password"
        } else {
            "text"
        }).classes(&["merman_prompt_input"]);
        input.raw().dyn_into::<HtmlInputElement>().unwrap().set_value(initial);
        return Rc::new_cyclic(|this| PromptPanel {
            act: act,
            input: input,
            title: title.to_string(),
            element: RefCell::new(None),
            this: this.clone(),
        });
    }
}

impl Panel for PromptPanel {
    fn panel_attach(&self) -> El {
        let element =
            el("div")
                .classes(&["merman_panel", "merman_panel_prompt"])
                .push(el("div").classes(&["merman_prompt_title"]).text(&self.title))
                .push(self.input.clone());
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
                let text = self.input.raw().dyn_into::<HtmlInputElement>().unwrap().value();
                let this: Rc<dyn Panel> = self.this.upgrade().unwrap();
                return (self.act)(this, text);
            },
            "Escape" => return PanelResult::Unused(Action::PanelExit),
            _ => return PanelResult::Ignored,
        }
    }

    fn panel_lang_errors(&self, _path: &str, _errors: &[merman_langserver::CompileError]) { }

    fn panel_mouse(&self, _e: &MouseEvent) -> PanelResult {
        return PanelResult::Ignored;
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
