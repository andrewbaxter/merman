use {
    crate::{
        panels::{
            Panel,
            PanelResult,
            code::CodePanel,
            panel_theme_apply,
        },
        presentation::{
            PresentationPanelFocusSet,
            presentation_panel_focus_set,
        },
    },
    gloo_events::{
        EventListener,
        EventListenerOptions,
    },
    merman_core::{
        keys::{
            Keymap,
            SpecKeys,
        },
        matcher::{
            match_document,
            source_parse,
        },
        spec::{
            SpecSyntax,
            SpecTheme,
        },
        syntax::Syntax,
    },
    rooting::El,
    std::rc::Rc,
    wasm_bindgen::{
        JsCast,
        prelude::*,
    },
    web_sys::{
        HtmlElement,
        KeyboardEvent,
    },
};

#[wasm_bindgen]
pub struct Embed {
    _panel: Rc<CodePanel>,
    root: El,
}

#[wasm_bindgen]
impl Embed {
    pub fn embed_remove(&self) {
        self.root.raw().remove();
        return;
    }
}

#[wasm_bindgen]
pub fn embed_code(
    target: HtmlElement,
    syntax: &str,
    theme: &str,
    keys: Option<String>,
    source: &str,
) -> Result<Embed, String> {
    console_error_panic_hook::set_once();
    let spec: SpecSyntax = serde_json::from_str(syntax).map_err(|e| format!("Error parsing syntax JSON: {}", e))?;
    let theme: SpecTheme = serde_json::from_str(theme).map_err(|e| format!("Error parsing theme JSON: {}", e))?;
    let keys = match keys {
        Some(keys) => serde_json::from_str::<SpecKeys>(
            &keys,
        ).map_err(|e| format!("Error parsing keys JSON: {}", e))?,
        None => SpecKeys::default(),
    };
    let keys = Keymap::keymap_resolve(&keys).map_err(|e| format!("Errors in key bindings:\n{}", e))?;
    let syntax = Rc::new(Syntax::syntax_resolve(spec, &theme).map_err(|e| format!("Syntax errors:\n{}", e))?);
    let value = source_parse(source).map_err(|e| format!("Error parsing source JSON: {}", e))?;
    let document =
        match_document(
            &syntax,
            &value,
        ).map_err(|e| format!("Source doesn't match syntax:\n{}", e.mismatch_format()))?;
    panel_theme_apply(&target, &theme, true);
    target.set_tab_index(0);
    let panel = CodePanel::code_new(keys, String::new(), syntax, document, None, None, false);
    let root = panel.panel_attach();
    for (event, focused) in [("focusin", true), ("focusout", false)] {
        root.ref_own(|root| EventListener::new(&target, event, {
            let panel = panel.clone();
            let root = root.weak();
            move |_| {
                let Some(root) = root.upgrade() else {
                    return;
                };
                presentation_panel_focus_set(PresentationPanelFocusSet {
                    root: root,
                    focused: focused,
                });
                panel.panel_focused(focused);
            }
        }));
    }
    root.ref_own(
        |_| EventListener::new_with_options(&target, "keydown", EventListenerOptions::enable_prevent_default(), {
            let panel = panel.clone();
            move |e| {
                let e: &KeyboardEvent = e.dyn_ref().unwrap();
                if let PanelResult::Ignored = panel.panel_key(e) {
                    return;
                }
                e.prevent_default();
            }
        }),
    );
    target.append_child(&root.raw()).unwrap();
    return Ok(Embed {
        _panel: panel,
        root: root,
    });
}
