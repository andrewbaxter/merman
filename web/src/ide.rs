use {
    crate::{
        client::Client,
        host::{
            HostOpen,
            host_list,
            host_new,
            host_open,
            host_start,
            host_workspace,
            host_workspace_new,
            host_workspace_set,
        },
        panels::panel_theme_apply,
    },
    merman_api::ReqStart,
    merman_core::{
        keys::{
            Keymap,
            SpecKeys,
        },
        spec::SpecTheme,
    },
    rooting::{
        el,
        set_root,
        set_root_non_dom,
    },
    std::{
        path::Path,
        rc::Rc,
    },
    wasm_bindgen::prelude::*,
};

#[wasm_bindgen]
pub fn start_ide() {
    console_error_panic_hook::set_once();
    wasm_bindgen_futures::spawn_local(async {
        let client = Client::client_new("");
        let start = match client.client_send(ReqStart {}).await {
            Ok(start) => start,
            Err(e) => {
                set_root(vec![el("pre").classes(&["merman_error"]).text(&e)]);
                return;
            },
        };
        let resolved = (|| -> Result<(Keymap, SpecTheme), String> {
            let spec =
                serde_json::from_str::<SpecKeys>(
                    &start.keys,
                ).map_err(|e| format!("Error parsing keys JSON: {}", e))?;
            let keys = Keymap::keymap_resolve(&spec).map_err(|e| format!("Errors in key bindings:\n{}", e))?;
            let theme =
                serde_json::from_str::<SpecTheme>(
                    &start.theme,
                ).map_err(|e| format!("Error parsing theme JSON: {}", e))?;
            return Ok((keys, theme));
        })();
        let (keys, theme) = match resolved {
            Ok(resolved) => resolved,
            Err(e) => {
                set_root(vec![el("pre").classes(&["merman_error"]).text(&e)]);
                return;
            },
        };
        panel_theme_apply(&theme);
        let open: HostOpen = Rc::new(|host, dir, path, select| {
            let host = host.clone();
            return Box::pin(async move {
                let workspace = host_workspace(&host).unwrap();
                if dir {
                    return host_list(&host, &workspace, path, select).await;
                }
                return host_open(&host, &workspace, path, select).await;
            });
        });
        let host = host_new(keys.clone(), theme, open);
        host_workspace_set(
            &host,
            Some(
                host_workspace_new(
                    keys,
                    client,
                    start.dir.clone(),
                    start.locks,
                    start.lang_projects,
                    start.plugins,
                    start.editor_defaults,
                    start.single_session,
                ),
            ),
        );
        *host.start_focus.borrow_mut() = start.file.clone();
        if let Some(file) = &start.file {
            let mut selections = host.selections.borrow_mut();
            let mut child = Path::new(file);
            while let Some(parent) = child.parent().filter(|p| p.starts_with(&start.dir)) {
                selections.insert(parent.to_string_lossy().into_owned(), child.to_string_lossy().into_owned());
                child = parent;
            }
        }
        let root = host_list(&host, &host_workspace(&host).unwrap(), start.dir, None).await;
        set_root(vec![host.root.clone()]);
        host_start(&host, root);
        set_root_non_dom(host);
    });
}
