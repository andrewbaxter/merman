use {
    crate::{
        lang::Lang,
        panels::{
            Panel,
            PanelChange,
            PanelReference,
            PanelResult,
            list::{
                List,
                ListRow,
            },
            panel_path_parent,
            toolbar::Toolbar,
        },
        presentation::{
            Icon,
            ListMark,
        },
    },
    gloo_utils::window,
    merman_api::{
        ListEntry,
        RespList,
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
    wasm_bindgen::JsCast,
    web_sys::{
        HtmlElement,
        KeyboardEvent,
        MouseEvent,
    },
};

fn filesystem_rows(entries: &[ListEntry], lang: Option<&Lang>) -> Vec<ListRow> {
    return entries.iter().map(|entry| {
        let mut marks = vec![];
        let mut faded = false;
        if let Some(lang) = lang {
            if lang.lang_is_root(&entry.path) {
                marks.push(ListMark {
                    icon: Icon::Star,
                    title: "A root: the language server builds this file".to_string(),
                });
            }
            faded = !entry.dir && !lang.lang_reachable(&entry.path);
        }
        return ListRow {
            children: vec![],
            error: false,
            faded: faded,
            spans: vec![],
            icon: Some(if entry.dir {
                Icon::Folder
            } else {
                Icon::Blank
            }),
            marks: marks,
            text: entry.name.clone(),
        };
    }).collect();
}

pub type FilesystemAct = Rc<dyn Fn(Rc<dyn Panel>, Action, Option<(bool, String)>) -> PanelResult>;

pub struct FilesystemPanel {
    state: RefCell<State>,
    this: Weak<FilesystemPanel>,
}

impl FilesystemPanel {
    fn filesystem_act(&self, action: Action) -> PanelResult {
        let (act, selection) = {
            let s = self.state.borrow();
            let Some(act) = s.act.clone().filter(|_| s.editable) else {
                return PanelResult::Unused(action);
            };
            (act, s.list.selected.map(|i| (s.entries[i].dir, s.entries[i].path.clone())))
        };
        let this: Rc<dyn Panel> = self.this.upgrade().unwrap();
        return act(this, action, selection);
    }

    pub fn filesystem_new(
        keys: Keymap,
        listing: RespList,
        select: Option<String>,
        lang: Option<Rc<Lang>>,
        act: Option<FilesystemAct>,
    ) -> Rc<FilesystemPanel> {
        let selected = select.and_then(|path| listing.entries.iter().position(|e| e.path == path));
        let rows = filesystem_rows(&listing.entries, lang.as_deref());
        let state = State {
            act: act,
            dir: listing.dir,
            editable: false,
            entries: listing.entries,
            lang: lang,
            list: List::list_new(keys, rows, selected),
            parent: listing.parent,
            toolbar: None,
        };
        return Rc::new_cyclic(|this| FilesystemPanel {
            state: RefCell::new(state),
            this: this.clone(),
        });
    }
}

impl Panel for FilesystemPanel {
    fn panel_attach(&self) -> El {
        let mut s = self.state.borrow_mut();
        let toolbar =
            s
                .act
                .is_some()
                .then(
                    || Toolbar::toolbar_new(
                        vec![
                            (Action::FileNew, Icon::NoteAdd, "New file"),
                            (Action::FolderNew, Icon::CreateNewFolder, "New folder"),
                            (Action::FileRename, Icon::DriveFileRenameOutline, "Rename the selected file or folder"),
                            (Action::Delete, Icon::Delete, "Delete the selected file or folder"),
                        ],
                    ),
                );
        let toolbar_root = toolbar.as_ref().map(|t| t.root.clone());
        if let Some(root) = &toolbar_root {
            root.raw().dyn_into::<HtmlElement>().unwrap().set_hidden(!s.editable);
        }
        s.toolbar = toolbar;
        return s.list.list_attach(toolbar_root, None, vec![]);
    }

    fn panel_changed(&self, path: &str) -> Option<PanelChange> {
        let s = self.state.borrow();
        if path == s.dir || panel_path_parent(path) == Some(s.dir.as_str()) {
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
        s.toolbar = None;
        return;
    }

    fn panel_editable(&self, editable: bool) {
        let mut s = self.state.borrow_mut();
        s.editable = editable;
        if let Some(toolbar) = &s.toolbar {
            toolbar.root.raw().dyn_into::<HtmlElement>().unwrap().set_hidden(!editable);
        }
        return;
    }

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
            PanelResult::Unused(Action::Copy) => {
                let s = self.state.borrow();
                let Some(selected) = s.list.selected else {
                    return PanelResult::Unused(Action::Copy);
                };
                let _ = window().navigator().clipboard().write_text(&s.entries[selected].path);
                return PanelResult::Used;
            },
            PanelResult::Unused(
                action @ (Action::FileNew | Action::FolderNew | Action::FileRename | Action::Delete),
            ) => return self.filesystem_act(
                action,
            ),
            result => return result,
        }
    }

    fn panel_lang_errors(&self, path: &str, _errors: &[merman_langserver::CompileError]) {
        let mut s = self.state.borrow_mut();
        if s.lang.is_none() || panel_path_parent(path) != Some(s.dir.as_str()) {
            return;
        }
        s.list.rows = filesystem_rows(&s.entries, s.lang.as_deref());
        s.list.list_draw();
        return;
    }

    fn panel_lang_nodes(
        &self,
        _path: &str,
        _nodes: &[crate::lang::LangNode],
        _lang: &std::rc::Rc<crate::lang::Lang>,
    ) {
    }

    fn panel_mouse(&self, e: &MouseEvent) -> PanelResult {
        let clicked = self.state.borrow().toolbar.as_ref().and_then(|t| t.toolbar_action(e));
        if let Some(action) = clicked {
            return self.filesystem_act(action);
        }
        return self.state.borrow_mut().list.list_mouse(e);
    }

    fn panel_parent(&self) -> Option<String> {
        return self.state.borrow().parent.clone();
    }

    fn panel_path(&self) -> String {
        return self.state.borrow().dir.clone();
    }

    fn panel_reference(&self) -> Option<PanelReference> {
        return self.panel_selection().map(|(_, path)| PanelReference {
            location: Some(path),
            quote: None,
        });
    }

    fn panel_select(&self, location: &str) {
        let mut s = self.state.borrow_mut();
        let Some(index) = s.entries.iter().position(|e| e.path == location) else {
            return;
        };
        s.list.list_select(index);
        return;
    }

    fn panel_selection(&self) -> Option<(bool, String)> {
        let s = self.state.borrow();
        return s.list.selected.map(|i| (s.entries[i].dir, s.entries[i].path.clone()));
    }

    fn panel_size(&self) -> f64 {
        return 8.;
    }
}

struct State {
    act: Option<FilesystemAct>,
    dir: String,
    editable: bool,
    entries: Vec<ListEntry>,
    lang: Option<Rc<Lang>>,
    list: List,
    parent: Option<String>,
    toolbar: Option<Toolbar<Action>>,
}
