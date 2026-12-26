use {
    crate::presentation::{
        Icon,
        PresentationToolbar,
        ToolbarButton,
        presentation_toolbar,
    },
    rooting::El,
    wasm_bindgen::JsCast,
    web_sys::{
        MouseEvent,
        Node,
    },
};

pub struct Toolbar<T> {
    buttons: Vec<(El, T)>,
    pub root: El,
}

impl<T: Clone> Toolbar<T> {
    pub fn toolbar_action(&self, e: &MouseEvent) -> Option<T> {
        if e.button() != 0 {
            return None;
        }
        let target = e.target().and_then(|t| t.dyn_into::<Node>().ok())?;
        let (_, action) = self.buttons.iter().find(|(button, _)| button.raw().contains(Some(&target)))?;
        return Some(action.clone());
    }

    pub fn toolbar_new(buttons: Vec<(T, Icon, &str)>) -> Toolbar<T> {
        let ret =
            presentation_toolbar(
                PresentationToolbar { buttons: buttons.iter().map(|(_, icon, title)| ToolbarButton {
                    icon: *icon,
                    title: title.to_string(),
                }).collect() },
            );
        return Toolbar {
            buttons: ret.buttons.into_iter().zip(buttons.into_iter().map(|(action, _, _)| action)).collect(),
            root: ret.root,
        };
    }
}
