use {
    crate::{
        panels::{
            PanelResult,
            panel_key_stroke,
        },
        presentation::{
            Icon,
            ListMark,
            ListSpan,
            PresentationListRow,
            PresentationPanelList,
            presentation_list_row,
            presentation_panel_list,
        },
    },
    merman_core::{
        cursor::CursorKind,
        direction::DirectionConvert,
        keys::{
            Action,
            KeyResolve,
            KeyStroke,
            Keymap,
        },
        spec::SpecDirection,
    },
    rooting::El,
    wasm_bindgen::JsCast,
    web_sys::{
        HtmlElement,
        KeyboardEvent,
        MouseEvent,
        Node,
    },
};

struct Attached {
    panel: El,
    row_els: Vec<El>,
    rows: El,
}

pub struct List {
    attached: Option<Attached>,
    keys: Keymap,
    pending: Vec<KeyStroke>,
    remembered: Option<usize>,
    pub rows: Vec<ListRow>,
    pub selected: Option<usize>,
}

impl List {
    pub fn list_attach(&mut self, toolbar: Option<El>, question: Option<String>, details: Vec<String>) -> El {
        let ret = presentation_panel_list(PresentationPanelList {
            toolbar: toolbar,
            question: question,
            details: details,
        });
        self.attached = Some(Attached {
            panel: ret.root.clone(),
            row_els: vec![],
            rows: ret.rows,
        });
        self.list_draw();
        return ret.root;
    }

    pub fn list_detach(&mut self) {
        self.attached = None;
        return;
    }

    pub fn list_draw(&mut self) {
        let Some(attached) = self.attached.as_mut() else {
            return;
        };

        fn list_row_draw(row: &ListRow, selected: Option<usize>, next: &mut usize, lines: &mut Vec<El>) -> El {
            let index = *next;
            *next += 1;
            let mut child_lines = vec![];
            let children =
                row
                    .children
                    .iter()
                    .map(|child| return list_row_draw(child, selected, next, &mut child_lines))
                    .collect();
            let ret = presentation_list_row(PresentationListRow {
                icon: row.icon,
                spans: row.spans.clone(),
                text: row.text.clone(),
                marks: row.marks.clone(),
                faded: row.faded,
                error: row.error,
                selected: selected == Some(index),
                children: children,
            });
            lines.push(ret.line);
            lines.extend(child_lines);
            return ret.root;
        }

        attached.rows.ref_clear();
        attached.row_els = vec![];
        let mut next = 0;
        let roots =
            self
                .rows
                .iter()
                .map(|row| return list_row_draw(row, self.selected, &mut next, &mut attached.row_els))
                .collect::<Vec<_>>();
        attached.rows.ref_extend(roots);
        let Some(row) = self.selected.and_then(|i| attached.row_els.get(i)) else {
            return;
        };
        let panel = attached.panel.raw();
        let row: HtmlElement = row.raw().dyn_into().unwrap();
        let top = row.offset_top() as f64;
        let bottom = top + row.offset_height() as f64;
        let view_top = panel.scroll_top() as f64;
        let view_height = panel.client_height() as f64;
        if top < view_top {
            panel.scroll_to_with_x_and_y(0., top);
        } else if bottom > view_top + view_height {
            panel.scroll_to_with_x_and_y(0., bottom - view_height);
        }
        return;
    }

    pub fn list_focused(&mut self, focused: bool) {
        if focused {
            if self.selected.is_some() || self.rows.is_empty() {
                return;
            }
            self.selected = Some(self.remembered.unwrap_or(0));
        } else {
            if self.selected.is_none() {
                return;
            }
            self.selected = None;
        }
        self.list_draw();
        return;
    }

    pub fn list_key(&mut self, e: &KeyboardEvent) -> PanelResult {
        let Some(stroke) =
            panel_key_stroke(e, DirectionConvert::new(SpecDirection::Right, SpecDirection::Down)) else {
                return PanelResult::Ignored;
            };
        let action = match self.keys.keymap_read(&mut self.pending, stroke, Some(CursorKind::Array), false) {
            KeyResolve::Unbound | KeyResolve::Type => return PanelResult::Ignored,
            KeyResolve::Pending => return PanelResult::Used,
            KeyResolve::Action(a) => a,
        };

        fn list_rows_count(rows: &[ListRow]) -> usize {
            return rows.iter().map(|row| return 1 + list_rows_count(&row.children)).sum();
        }

        let count = list_rows_count(&self.rows);
        if count == 0 {
            return PanelResult::Unused(action);
        }
        let Some(selected) = self.selected else {
            match action {
                Action::NextElement |
                Action::SelectNext |
                Action::PreviousElement |
                Action::SelectPrevious |
                Action::FirstElement => return self.list_select(
                    0,
                ),
                Action::LastElement => return self.list_select(count - 1),
                _ => return PanelResult::Unused(action),
            }
        };
        match action {
            Action::NextElement | Action::SelectNext => return self.list_select((selected + 1) % count),
            Action::PreviousElement | Action::SelectPrevious => return self.list_select(
                (selected + count - 1) % count,
            ),
            Action::FirstElement => return self.list_select(0),
            Action::LastElement => return self.list_select(count - 1),
            _ => return PanelResult::Unused(action),
        }
    }

    pub fn list_mouse(&mut self, e: &MouseEvent) -> PanelResult {
        if e.button() != 0 {
            return PanelResult::Ignored;
        }
        let Some(target) = e.target().and_then(|t| t.dyn_into::<Node>().ok()) else {
            return PanelResult::Ignored;
        };
        let Some(attached) = self.attached.as_ref() else {
            return PanelResult::Ignored;
        };
        let Some(index) = attached.row_els.iter().position(|row| row.raw().contains(Some(&target))) else {
            return PanelResult::Ignored;
        };
        return self.list_select(index);
    }

    pub fn list_new(keys: Keymap, rows: Vec<ListRow>, selected: Option<usize>) -> List {
        return List {
            attached: None,
            keys: keys,
            pending: vec![],
            remembered: selected,
            rows: rows,
            selected: selected,
        };
    }

    pub fn list_select(&mut self, index: usize) -> PanelResult {
        if self.selected == Some(index) {
            return PanelResult::Used;
        }
        self.selected = Some(index);
        self.remembered = Some(index);
        self.list_draw();
        return PanelResult::Selected;
    }
}

pub struct ListRow {
    pub children: Vec<ListRow>,
    pub error: bool,
    pub faded: bool,
    pub icon: Option<Icon>,
    pub marks: Vec<ListMark>,
    pub spans: Vec<ListSpan>,
    pub text: String,
}
