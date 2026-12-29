use {
    crate::{
        panels::{
            Panel,
            PanelChange,
            PanelReference,
            PanelResult,
            list::{
                List,
                ListRow,
            },
            toolbar::Toolbar,
        },
        presentation::Icon,
    },
    merman_core::keys::{
        Action,
        Keymap,
    },
    rooting::El,
    std::{
        cell::RefCell,
        rc::{
            Rc,
            Weak,
        },
    },
    web_sys::{
        KeyboardEvent,
        MouseEvent,
    },
};

pub type MenuAct = Rc<dyn Fn(Rc<dyn Panel>, Action, Option<usize>) -> PanelResult>;

pub struct MenuPanel {
    state: RefCell<State>,
    this: Weak<MenuPanel>,
}

impl MenuPanel {
    fn menu_act(&self, action: Action) -> PanelResult {
        let (act, selected) = {
            let s = self.state.borrow();
            (s.act.clone(), s.list.selected)
        };
        let this: Rc<dyn Panel> = self.this.upgrade().unwrap();
        return act(this, action, selected);
    }

    pub fn menu_new(keys: Keymap, spec: MenuSpec) -> Rc<MenuPanel> {
        let targets = spec.rows.iter().map(|r| r.target.clone()).collect::<Vec<_>>();
        let selected =
            spec
                .select
                .and_then(
                    |select| targets.iter().position(|t| t.as_ref().is_some_and(|(_, path)| *path == select)),
                );
        let rows = spec.rows.into_iter().map(|row| ListRow {
            children: vec![],
            error: false,
            faded: row.faded,
            marks: vec![],
            icon: Some(row.icon.unwrap_or(Icon::Blank)),
            spans: vec![],
            text: row.text,
        }).collect();
        return Rc::new_cyclic(|this| MenuPanel {
            state: RefCell::new(State {
                act: spec.act,
                detail: spec.detail,
                list: List::list_new(keys, rows, selected),
                path: spec.path,
                question: spec.question,
                targets: targets,
                toolbar: spec.toolbar,
                toolbar_el: None,
                watch: spec.watch,
            }),
            this: this.clone(),
        });
    }

    pub fn menu_rows_set(&self, rows: Vec<MenuRow>) {
        let mut s = self.state.borrow_mut();
        s.targets = rows.iter().map(|r| r.target.clone()).collect();
        s.list.rows = rows.into_iter().map(|row| ListRow {
            children: vec![],
            error: false,
            faded: row.faded,
            marks: vec![],
            icon: Some(row.icon.unwrap_or(Icon::Blank)),
            spans: vec![],
            text: row.text,
        }).collect();
        s.list.list_draw();
        return;
    }
}

impl Panel for MenuPanel {
    fn panel_attach(&self) -> El {
        let mut s = self.state.borrow_mut();
        let toolbar =
            (!s
                .toolbar
                .is_empty()).then(
                || Toolbar::toolbar_new(
                    s.toolbar.iter().map(|(action, icon, title)| (*action, *icon, *title)).collect(),
                ),
            );
        let toolbar_root = toolbar.as_ref().map(|t| t.root.clone());
        s.toolbar_el = toolbar;
        let question = s.question.clone();
        let details = s.detail.clone();
        return s.list.list_attach(toolbar_root, question, details);
    }

    fn panel_changed(&self, path: &str) -> Option<PanelChange> {
        if self.state.borrow().watch.iter().any(|w| w == path) {
            return Some(PanelChange::Reload(true));
        }
        return None;
    }

    fn panel_cursor_reference(&self) -> Option<String> {
        return None;
    }

    fn panel_detach(&self) {
        let mut s = self.state.borrow_mut();
        s.list.list_detach();
        s.toolbar_el = None;
        return;
    }

    fn panel_editable(&self, _editable: bool) { }

    fn panel_focusable(&self) -> bool {
        return true;
    }

    fn panel_focused(&self, focused: bool) {
        self.state.borrow_mut().list.list_focused(focused);
        return;
    }

    fn panel_key(&self, e: &KeyboardEvent) -> PanelResult {
        let result = self.state.borrow_mut().list.list_key(e);
        match result {
            PanelResult::Unused(action) => return self.menu_act(action),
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
        let clicked = self.state.borrow().toolbar_el.as_ref().and_then(|t| t.toolbar_action(e));
        if let Some(action) = clicked {
            return self.menu_act(action);
        }
        let before = self.state.borrow().list.selected;
        let result = self.state.borrow_mut().list.list_mouse(e);
        if let PanelResult::Used = result {
            if before.is_some() && before == self.state.borrow().list.selected {
                return self.menu_act(Action::Enter);
            }
        }
        return result;
    }

    fn panel_parent(&self) -> Option<String> {
        return None;
    }

    fn panel_path(&self) -> String {
        return self.state.borrow().path.clone();
    }

    fn panel_reference(&self) -> Option<PanelReference> {
        return None;
    }

    fn panel_select(&self, location: &str) {
        let mut s = self.state.borrow_mut();
        let Some(index) =
            s.targets.iter().position(|t| t.as_ref().is_some_and(|(_, path)| path == location)) else {
                return;
            };
        s.list.list_select(index);
        return;
    }

    fn panel_selection(&self) -> Option<(bool, String)> {
        let s = self.state.borrow();
        return s.list.selected.and_then(|i| s.targets[i].clone());
    }

    fn panel_size(&self) -> f64 {
        return 10.;
    }
}

pub struct MenuRow {
    pub faded: bool,
    pub icon: Option<Icon>,
    pub target: Option<(bool, String)>,
    pub text: String,
}

pub struct MenuSpec {
    pub act: MenuAct,
    pub detail: Vec<String>,
    pub path: String,
    pub question: Option<String>,
    pub rows: Vec<MenuRow>,
    pub select: Option<String>,
    pub toolbar: Vec<(Action, Icon, &'static str)>,
    pub watch: Vec<String>,
}

struct State {
    act: MenuAct,
    detail: Vec<String>,
    list: List,
    path: String,
    question: Option<String>,
    targets: Vec<Option<(bool, String)>>,
    toolbar: Vec<(Action, Icon, &'static str)>,
    toolbar_el: Option<Toolbar<Action>>,
    watch: Vec<String>,
}
