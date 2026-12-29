use {
    crate::panels::{
        Panel,
        PanelChange,
        PanelReference,
        PanelResult,
        list::{
            List,
            ListRow,
        },
    },
    merman_core::keys::{
        Action,
        Keymap,
    },
    rooting::El,
    std::cell::RefCell,
    web_sys::{
        KeyboardEvent,
        MouseEvent,
    },
};

pub struct PickPanel {
    choose: Box<dyn Fn(usize)>,
    list: RefCell<List>,
    question: String,
}

impl PickPanel {
    fn pick_choose(&self) -> PanelResult {
        let Some(selected) = self.list.borrow().selected else {
            return PanelResult::Unused(Action::Enter);
        };
        (self.choose)(selected);
        return PanelResult::Unused(Action::Exit);
    }

    pub fn pick_new(
        keys: Keymap,
        question: String,
        names: Vec<String>,
        selected: Option<usize>,
        choose: Box<dyn Fn(usize)>,
    ) -> PickPanel {
        let rows = names.into_iter().map(|name| ListRow {
            children: vec![],
            error: false,
            faded: false,
            marks: vec![],
            icon: None,
            spans: vec![],
            text: name,
        }).collect();
        return PickPanel {
            choose: choose,
            list: RefCell::new(List::list_new(keys, rows, selected)),
            question: question,
        };
    }
}

impl Panel for PickPanel {
    fn panel_attach(&self) -> El {
        return self.list.borrow_mut().list_attach(None, Some(self.question.clone()), vec![]);
    }

    fn panel_changed(&self, _path: &str) -> Option<PanelChange> {
        return None;
    }

    fn panel_cursor_reference(&self) -> Option<String> {
        return None;
    }

    fn panel_detach(&self) {
        self.list.borrow_mut().list_detach();
        return;
    }

    fn panel_editable(&self, _editable: bool) { }

    fn panel_focusable(&self) -> bool {
        return true;
    }

    fn panel_focused(&self, focused: bool) {
        self.list.borrow_mut().list_focused(focused);
        return;
    }

    fn panel_key(&self, e: &KeyboardEvent) -> PanelResult {
        let result = self.list.borrow_mut().list_key(e);
        match result {
            PanelResult::Unused(Action::Enter) => return self.pick_choose(),
            result => return result,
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
        let result = self.list.borrow_mut().list_mouse(e);
        match result {
            PanelResult::Selected | PanelResult::Used => return self.pick_choose(),
            result => return result,
        }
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
        return 8.;
    }
}
