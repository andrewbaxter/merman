use {
    crate::{
        ai::Ai,
        client::Client,
        lang::{
            Lang,
            LangOutput,
            lang_plugin_row,
            lang_source_key,
        },
        panels::{
            Panel,
            PanelChange,
            PanelHost,
            PanelReference,
            PanelResult,
            code::{
                CodeEdit,
                CodePanel,
            },
            editor::{
                EditorPanel,
                EditorProgram,
                EditorTarget,
            },
            error::ErrorPanel,
            filesystem::{
                FilesystemAct,
                FilesystemPanel,
            },
            lang::LangPanel,
            menu::{
                MenuPanel,
                MenuRow,
                MenuSpec,
            },
            prompt::PromptPanel,
            webpage::WebpagePanel,
        },
        presentation::{
            Icon,
            PresentationApp,
            PresentationPanelFocusSet,
            PresentationStatusButton,
            presentation_app,
            presentation_panel_focus_set,
            presentation_panels,
            presentation_status,
            presentation_status_button,
        },
    },
    futures::{
        channel::oneshot::Receiver,
        future::LocalBoxFuture,
    },
    gloo_events::{
        EventListener,
        EventListenerOptions,
    },
    gloo_render::{
        AnimationFrame,
        request_animation_frame,
    },
    gloo_timers::callback::{
        Interval,
        Timeout,
    },
    gloo_utils::{
        document,
        window,
    },
    merman_api::{
        AiStatus,
        Event,
        LangServerProject,
        Lock,
        Plugin,
        PluginDefaults,
        ReqFileCreate,
        ReqFileDelete,
        ReqFileRename,
        ReqLangSourceRead,
        ReqLangTool,
        ReqLangTools,
        ReqList,
        ReqLocationSet,
        ReqLockAcquire,
        ReqLockRelease,
        ReqOpen,
        ReqPluginSet,
        WS_PATH,
        WsClient,
        WsServer,
    },
    merman_core::{
        keys::{
            Action,
            Keymap,
        },
        matcher::{
            match_document,
            source_parse,
        },
        reference::Reference,
        spec::{
            SpecSyntax,
            SpecTheme,
        },
        syntax::Syntax,
    },
    rooting::{
        El,
        spawn_rooted,
    },
    std::{
        cell::{
            Cell,
            RefCell,
        },
        collections::{
            HashMap,
            HashSet,
        },
        path::Path,
        rc::{
            Rc,
            Weak,
        },
    },
    wasm_bindgen::{
        JsCast,
        JsValue,
    },
    web_sys::{
        HtmlElement,
        KeyboardEvent,
        MessageEvent,
        MouseEvent,
        PopStateEvent,
        WebSocket,
    },
};

enum EditorChoice {
    Input(Plugin),
    Output(LangOutput),
}

pub struct Host {
    animation: RefCell<Option<AnimationFrame>>,
    animation_start: Cell<f64>,
    changed: RefCell<Vec<String>>,
    changed_timer: RefCell<Option<Timeout>>,
    child_request: RefCell<Option<Receiver<()>>>,
    editor_panels: RefCell<Vec<(String, EditorProgram, Rc<EditorPanel>)>>,
    element: El,
    focus: Cell<usize>,
    focus_next: Cell<bool>,
    history_navigating: Cell<bool>,
    history_select: RefCell<Option<(String, String)>>,
    pub keys: Keymap,
    lang_panel: RefCell<Option<(String, Rc<dyn Panel>)>>,
    location_timer: RefCell<Option<Timeout>>,
    lockable: RefCell<Vec<Weak<dyn Panel>>>,
    open: HostOpen,
    panels: RefCell<Vec<Rc<dyn Panel>>>,
    parent_request: RefCell<Option<Receiver<()>>>,
    reference: HostReference,
    reloads: RefCell<HashMap<String, Receiver<()>>>,
    pub root: El,
    pub selections: RefCell<HashMap<String, String>>,
    shown: RefCell<Vec<Shown>>,
    pub start_focus: RefCell<Option<String>>,
    status: El,
    status_ai: El,
    status_from: Cell<f64>,
    status_panel: El,
    status_to: Cell<f64>,
    pub theme: Rc<SpecTheme>,
    webpage_panels: RefCell<Vec<(String, Rc<WebpagePanel>)>>,
    workspace: RefCell<Option<Rc<HostWorkspace>>>,
}

fn host_ai_open(host: &Rc<Host>, index: usize) {
    let Some(workspace) = host_workspace(host) else {
        return;
    };
    let ai: Rc<dyn Panel> = workspace.ai.clone();
    if let Some(existing) = host_index(host, &ai) {
        host_focus(host, existing);
        return;
    }
    host_open_child(host, index, ai);
    return;
}

pub fn host_ai_reference(host: &Rc<Host>, index: usize, text: &str) {
    let Some(workspace) = host_workspace(host) else {
        return;
    };
    host_ai_open(host, index);
    workspace.ai.ai_append(text);
    return;
}

pub fn host_changed(host: &Rc<Host>, path: String) {
    host.changed.borrow_mut().push(path);
    host_schedule_reload(host);
    return;
}

pub fn host_code(
    host: &Host,
    path: String,
    syntax: &str,
    source: &str,
    select: Option<String>,
    edit: Option<CodeEdit>,
) -> Rc<dyn Panel> {
    let built = (|| -> Result<_, String> {
        let spec: SpecSyntax =
            serde_json::from_str(syntax).map_err(|e| format!("Error parsing syntax JSON: {}", e))?;
        let syntax =
            Rc::new(Syntax::syntax_resolve(spec, &host.theme).map_err(|e| format!("Syntax errors:\n{}", e))?);
        let value: serde_json::Value =
            source_parse(source).map_err(|e| format!("Error parsing source JSON: {}", e))?;
        let document =
            match_document(
                &syntax,
                &value,
            ).map_err(|e| format!("Source doesn't match syntax:\n{}", e.mismatch_format()))?;
        return Ok((syntax, document));
    })();
    match built {
        Ok((syntax, document)) => {
            return CodePanel::code_new(host.keys.clone(), path, syntax, document, select, edit, true);
        },
        Err(e) => return Rc::new(ErrorPanel::error_new(path, false, &e)),
    }
}

fn host_editable(host: &Host, path: &str) -> bool {
    return host
        .workspace
        .borrow()
        .as_ref()
        .is_some_and(|w| w.ai.status.get() == AiStatus::Off && !w.locks.borrow().contains_key(path));
}

fn host_editable_refresh(host: &Rc<Host>) {
    let panels = host.panels.borrow().clone();
    for panel in panels {
        panel.panel_editable(host_editable(host, &panel.panel_path()));
    }
    return;
}

fn host_editor_choices(lang: &Lang, path: &str) -> Vec<EditorChoice> {
    let mut out = vec![];
    for editor in lang.lang_plugins_input(path) {
        out.push(EditorChoice::Input(editor));
    }
    if let Some(export) = lang.lang_export(path) {
        for editor in lang.lang_outputs(&export) {
            out.push(EditorChoice::Output(editor));
        }
    }
    return out;
}

fn host_editors_open(host: &Rc<Host>, index: usize) {
    let Some(workspace) = host_workspace(host) else {
        return;
    };
    let path = host.panels.borrow()[index].panel_path();
    let choices = host_editor_choices(&workspace.lang, &path);
    let mut rows = vec![MenuRow {
        faded: false,
        icon: None,
        target: None,
        text: "Code".to_string(),
    }];
    for choice in &choices {
        rows.push(match choice {
            EditorChoice::Input(editor) => MenuRow {
                faded: false,
                icon: None,
                target: None,
                text: editor.name.clone(),
            },
            EditorChoice::Output(LangOutput::Editor) => MenuRow {
                faded: false,
                icon: None,
                target: None,
                text: "Its own editor".to_string(),
            },
            EditorChoice::Output(LangOutput::Plugin(editor)) => MenuRow {
                faded: false,
                icon: None,
                target: None,
                text: editor.name.clone(),
            },
            EditorChoice::Output(LangOutput::Webpage) => MenuRow {
                faded: false,
                icon: None,
                target: None,
                text: "Webpage".to_string(),
            },
        });
    }
    let menu: Rc<dyn Panel> = MenuPanel::menu_new(host.keys.clone(), MenuSpec {
        act: Rc::new({
            let host: Weak<Host> = Rc::downgrade(host);
            let path = path.clone();
            move |_, action, selected| {
                fn host_replace(host: &Rc<Host>, index: usize, panel: Rc<dyn Panel>) {
                    let count = host.panels.borrow().len();
                    host_splice(host, index, count - index, vec![panel]);
                    host_focus(host, index);
                    return;
                }

                fn host_editor_show(
                    host: &Rc<Host>,
                    index: usize,
                    path: String,
                    program: EditorProgram,
                    target: EditorTarget,
                    child: bool,
                ) {
                    let Some(workspace) = host_workspace(host) else {
                        return;
                    };
                    host
                        .editor_panels
                        .borrow_mut()
                        .retain(|(_, _, panel)| host_index(host, &(panel.clone() as Rc<dyn Panel>)).is_some());
                    let existing =
                        host
                            .editor_panels
                            .borrow()
                            .iter()
                            .find(|(p, g, _)| *p == path && *g == program)
                            .and_then(|(_, _, panel)| host_index(host, &(panel.clone() as Rc<dyn Panel>)));
                    if let Some(existing) = existing {
                        host_focus(host, existing);
                        return;
                    }
                    let editor =
                        Rc::new(
                            EditorPanel::editor_new(
                                host.keys.clone(),
                                workspace.lang.clone(),
                                path.clone(),
                                program.clone(),
                                target,
                            ),
                        );
                    host.editor_panels.borrow_mut().push((path, program, editor.clone()));
                    let panel: Rc<dyn Panel> = editor;
                    if child {
                        host_open_child(host, index, panel);
                    } else {
                        host_replace(host, index, panel);
                    }
                    return;
                }

                if action != Action::Enter {
                    return PanelResult::Unused(action);
                }
                let (Some(host), Some(selected)) = (host.upgrade(), selected) else {
                    return PanelResult::Used;
                };
                let Some(workspace) = host_workspace(&host) else {
                    return PanelResult::Used;
                };
                if index >= host.panels.borrow().len() {
                    return PanelResult::Used;
                }
                let Some(choice) = selected.checked_sub(1) else {
                    let request = spawn_rooted({
                        let host: Weak<Host> = Rc::downgrade(&host);
                        let path = path.clone();
                        async move {
                            let Some(host_strong) = host.upgrade() else {
                                return;
                            };
                            let panel = host_open_code(&host_strong, &workspace, path, None).await;
                            drop(host_strong);
                            let Some(host) = host.upgrade() else {
                                return;
                            };
                            if index >= host.panels.borrow().len() {
                                return;
                            }
                            host_replace(&host, index, panel);
                        }
                    });
                    *host.child_request.borrow_mut() = Some(request);
                    return PanelResult::Used;
                };
                match &choices[choice] {
                    EditorChoice::Input(editor) => {
                        host_editor_show(
                            &host,
                            index,
                            path.clone(),
                            EditorProgram::Plugin(editor.id.clone()),
                            EditorTarget::File,
                            false,
                        );
                    },
                    EditorChoice::Output(LangOutput::Editor) => {
                        host_editor_show(
                            &host,
                            index,
                            path.clone(),
                            EditorProgram::Module(path.clone()),
                            EditorTarget::Module,
                            true,
                        );
                    },
                    EditorChoice::Output(LangOutput::Plugin(editor)) => {
                        host_editor_show(
                            &host,
                            index,
                            path.clone(),
                            EditorProgram::Plugin(editor.id.clone()),
                            EditorTarget::Export,
                            true,
                        );
                    },
                    EditorChoice::Output(LangOutput::Webpage) => {
                        host
                            .webpage_panels
                            .borrow_mut()
                            .retain(|(_, panel)| host_index(&host, &(panel.clone() as Rc<dyn Panel>)).is_some());
                        let existing =
                            host
                                .webpage_panels
                                .borrow()
                                .iter()
                                .find(|(p, _)| *p == path)
                                .and_then(|(_, panel)| host_index(&host, &(panel.clone() as Rc<dyn Panel>)));
                        if let Some(existing) = existing {
                            host_focus(&host, existing);
                            return PanelResult::Used;
                        }
                        let webpage =
                            Rc::new(
                                WebpagePanel::webpage_new(host.keys.clone(), workspace.lang.clone(), path.clone()),
                            );
                        host.webpage_panels.borrow_mut().push((path.clone(), webpage.clone()));
                        host_open_child(&host, index, webpage);
                    },
                }
                return PanelResult::Used;
            }
        }),
        detail: vec!["Open as".to_string()],
        path: path.clone(),
        question: None,
        rows: rows,
        select: None,
        toolbar: vec![],
        watch: vec![],
    });
    host_open_child(host, index, menu);
    return;
}

pub fn host_focus(host: &Rc<Host>, index: usize) {
    if let Some(active) = document().active_element() {
        _ = active.dyn_into::<HtmlElement>().map(|active| active.blur());
    }
    host.focus.set(index);
    host.focus_next.set(false);
    let (panel, child) = {
        let panels = host.panels.borrow();
        (panels[index].clone(), panels.get(index + 1).cloned())
    };
    if let Some(child) = child {
        child.panel_focused(false);
    }
    panel.panel_focused(true);
    host_show(host);
    host_sync(host, index);
    host_history_record(host);
    host_status_refresh(host);
    return;
}

pub fn host_focus_path(host: &Rc<Host>, path: &str) {
    let index = host.panels.borrow().iter().position(|p| p.panel_path() == path);
    if let Some(index) = index {
        host_focus(host, index);
    }
    return;
}

fn host_history_record(host: &Host) {
    if host.history_navigating.get() || host.start_focus.borrow().is_some() {
        return;
    }
    let Some(panel) = host.panels.borrow().get(host.focus.get()).cloned() else {
        return;
    };
    let path = panel.panel_path();
    if path.is_empty() {
        return;
    }
    let location = panel.panel_cursor_reference().or_else(|| panel.panel_selection().map(|(_, p)| p));
    let state = serde_json::to_string(&(path, location)).unwrap();
    let history = window().history().unwrap();
    let current = history.state().ok().and_then(|s| s.as_string());
    if current.as_deref() == Some(state.as_str()) {
        return;
    }
    if current.is_none() {
        _ = history.replace_state(&JsValue::from_str(&state), "");
    } else {
        _ = history.push_state(&JsValue::from_str(&state), "");
    }
    return;
}

pub fn host_index(host: &Host, panel: &Rc<dyn Panel>) -> Option<usize> {
    return host.panels.borrow().iter().position(|p| panel_same(p, panel));
}

fn host_jump(host: &Rc<Host>, path: String, location: Option<String>) {
    *host.location_timer.borrow_mut() = None;
    let panels = host.panels.borrow().clone();
    let Some(index) = panels.iter().rposition(|p| {
        let panel_path = p.panel_path();
        return !panel_path.is_empty() && Path::new(&path).starts_with(&panel_path);
    }) else {
        return;
    };
    let panel = &panels[index];
    if panel.panel_path() == path {
        if let Some(location) = &location {
            panel.panel_select(location);
        }
    } else {
        let mut child = Path::new(&path);
        {
            let mut selections = host.selections.borrow_mut();
            while let Some(parent) = child.parent().filter(|p| *p != Path::new(&panel.panel_path())) {
                selections.insert(parent.to_string_lossy().into_owned(), child.to_string_lossy().into_owned());
                child = parent;
            }
            if let Some(location) = &location {
                selections.insert(path.clone(), location.clone());
                *host.history_select.borrow_mut() = Some((path.clone(), location.clone()));
            }
        }
        *host.start_focus.borrow_mut() = Some(path.clone());
        panel.panel_select(&child.to_string_lossy());
    }
    host_focus(host, index);
    return;
}

pub async fn host_list(
    host: &Rc<Host>,
    workspace: &Rc<HostWorkspace>,
    dir: String,
    select: Option<String>,
) -> Rc<dyn Panel> {
    let keys = host.keys.clone();
    let select = select.or_else(|| host.selections.borrow().get(&dir).cloned());
    let listing = match workspace.client.client_send(ReqList { dir: dir.clone() }).await {
        Ok(listing) => listing,
        Err(e) => return Rc::new(ErrorPanel::error_new(dir, true, &e)),
    };
    let select = select.or_else(|| listing.location.clone());
    let act: FilesystemAct = Rc::new({
        let host: Weak<Host> = Rc::downgrade(host);
        let keys = keys.clone();
        let workspace = workspace.clone();
        let dir = listing.dir.clone();
        move |filesystem, action, selection| {
            async fn host_list_done(
                host: Weak<Host>,
                filesystem: Rc<dyn Panel>,
                origin: Rc<dyn Panel>,
                dir: String,
                done: Result<Option<String>, String>,
            ) {
                let Some(host) = host.upgrade() else {
                    return;
                };
                let panel_host = host_panel_host(&host);
                let select = match done {
                    Ok(select) => select,
                    Err(e) => {
                        (panel_host.0)(
                            origin,
                            PanelResult::Replace(Rc::new(ErrorPanel::error_new(String::new(), false, &e))),
                        );
                        return;
                    },
                };
                (panel_host.0)(origin, PanelResult::Unused(Action::PanelExit));
                let listing = (host.open)(&host, true, dir, select).await;
                (panel_host.0)(filesystem, PanelResult::Replace(listing));
                return;
            }

            match action {
                Action::FileNew | Action::FolderNew => {
                    let folder = action == Action::FolderNew;
                    let title = if folder {
                        "New folder name"
                    } else {
                        "New file name"
                    };
                    return PanelResult::Open(PromptPanel::prompt_new(title, "", false, vec![], Rc::new({
                        let host = host.clone();
                        let workspace = workspace.clone();
                        let dir = dir.clone();
                        move |prompt, name| {
                            let host = host.clone();
                            let workspace = workspace.clone();
                            let dir = dir.clone();
                            let filesystem = filesystem.clone();
                            wasm_bindgen_futures::spawn_local(async move {
                                let done = workspace.client.client_send(ReqFileCreate {
                                    dir: dir.clone(),
                                    folder: folder,
                                    name: name,
                                }).await.map(|created| Some(created.path));
                                host_list_done(host, filesystem, prompt, dir, done).await;
                            });
                            return PanelResult::Used;
                        }
                    })));
                },
                Action::FileRename => {
                    let Some((_, path)) = selection else {
                        return PanelResult::Unused(action);
                    };
                    let name = path.rsplit('/').next().unwrap_or_default().to_string();
                    return PanelResult::Open(PromptPanel::prompt_new("Rename", &name, false, vec![], Rc::new({
                        let host = host.clone();
                        let workspace = workspace.clone();
                        let dir = dir.clone();
                        move |prompt, name| {
                            let host = host.clone();
                            let workspace = workspace.clone();
                            let dir = dir.clone();
                            let filesystem = filesystem.clone();
                            let path = path.clone();
                            wasm_bindgen_futures::spawn_local(async move {
                                let done = workspace.client.client_send(ReqFileRename {
                                    client: workspace.client.id.to_string(),
                                    name: name,
                                    path: path,
                                }).await.map(|renamed| Some(renamed.path));
                                host_list_done(host, filesystem, prompt, dir, done).await;
                            });
                            return PanelResult::Used;
                        }
                    })));
                },
                Action::Delete => {
                    let Some((folder, path)) = selection else {
                        return PanelResult::Unused(action);
                    };
                    let name = path.rsplit('/').next().unwrap_or_default().to_string();
                    return PanelResult::Open(MenuPanel::menu_new(keys.clone(), MenuSpec {
                        act: Rc::new({
                            let host = host.clone();
                            let workspace = workspace.clone();
                            let dir = dir.clone();
                            move |menu, action, selected| {
                                if action != Action::Enter && action != Action::Choose {
                                    return PanelResult::Unused(action);
                                }
                                if selected != Some(1) {
                                    return PanelResult::Unused(Action::PanelExit);
                                }
                                let host = host.clone();
                                let workspace = workspace.clone();
                                let dir = dir.clone();
                                let filesystem = filesystem.clone();
                                let path = path.clone();
                                wasm_bindgen_futures::spawn_local(async move {
                                    let done = workspace.client.client_send(ReqFileDelete {
                                        client: workspace.client.id.to_string(),
                                        path: path,
                                    }).await.map(|_| None);
                                    host_list_done(host, filesystem, menu, dir, done).await;
                                });
                                return PanelResult::Used;
                            }
                        }),
                        detail: vec![],
                        path: String::new(),
                        question: Some(if folder {
                            format!("Delete the folder {} and everything in it?", name)
                        } else {
                            format!("Delete {}?", name)
                        }),
                        rows: vec![MenuRow {
                            faded: false,
                            icon: None,
                            target: None,
                            text: "Keep it".to_string(),
                        }, MenuRow {
                            faded: false,
                            icon: Some(Icon::Delete),
                            target: None,
                            text: "Delete it".to_string(),
                        }],
                        select: None,
                        toolbar: vec![],
                        watch: vec![],
                    }));
                },
                action => return PanelResult::Unused(action),
            }
        }
    });
    return FilesystemPanel::filesystem_new(keys, listing, select, Some(workspace.lang.clone()), Some(act));
}

fn host_location_touch(host: &Rc<Host>) {
    *host.location_timer.borrow_mut() = Some(Timeout::new(1000, {
        let host = host.clone();
        move || {
            *host.location_timer.borrow_mut() = None;
            host_history_record(&host);
            let panel = host.panels.borrow().get(host.focus.get()).cloned();
            let Some(panel) = panel else {
                return;
            };
            let Some(location) = panel.panel_cursor_reference() else {
                return;
            };
            let path = panel.panel_path();
            let Some(workspace) = host_workspace(&host).filter(|w| host_workspace_contains(w, &path)) else {
                return;
            };
            wasm_bindgen_futures::spawn_local(async move {
                _ = workspace.client.client_send(ReqLocationSet {
                    path: path,
                    location: location,
                }).await;
            });
        }
    }));
    return;
}

fn host_lock_acquire(host: &Rc<Host>, workspace: &Rc<HostWorkspace>, path: String) {
    let host: Weak<Host> = Rc::downgrade(host);
    let workspace = workspace.clone();
    wasm_bindgen_futures::spawn_local(async move {
        let response = workspace.client.client_send(ReqLockAcquire {
            client: workspace.client.id.to_string(),
            path: path.clone(),
        }).await;
        let Ok(response) = response else {
            return;
        };
        if response.granted {
            return;
        }
        workspace.held.borrow_mut().remove(&path);
        if let Some(holder) = response.holder {
            workspace.locks.borrow_mut().insert(path, holder);
        }
        let Some(host) = host.upgrade() else {
            return;
        };
        host_editable_refresh(&host);
        host_status_refresh(&host);
    });
    return;
}

fn host_locks_reconcile(host: &Rc<Host>) {
    let Some(workspace) = host_workspace(host) else {
        return;
    };
    host.lockable.borrow_mut().retain(|p| p.strong_count() > 0);
    let wanted = {
        let lockable = host.lockable.borrow();
        host
            .panels
            .borrow()
            .iter()
            .filter(|p| lockable.iter().any(|l| l.upgrade().is_some_and(|l| panel_same(&l, p))))
            .map(|p| p.panel_path())
            .filter(|p| !workspace.locks.borrow().contains_key(p))
            .collect::<HashSet<_>>()
    };
    let (acquire, release) = {
        let held = workspace.held.borrow();
        (
            wanted.difference(&held).cloned().collect::<Vec<_>>(),
            held.difference(&wanted).cloned().collect::<Vec<_>>(),
        )
    };
    for path in acquire {
        workspace.held.borrow_mut().insert(path.clone());
        host_lock_acquire(host, &workspace, path);
    }
    for path in release {
        workspace.held.borrow_mut().remove(&path);
        let workspace = workspace.clone();
        wasm_bindgen_futures::spawn_local(async move {
            _ = workspace.client.client_send(ReqLockRelease {
                client: workspace.client.id.to_string(),
                path: path,
            }).await;
        });
    }
    return;
}

pub fn host_new(keys: Keymap, theme: SpecTheme, open: HostOpen, reference: HostReference) -> Rc<Host> {
    let status = presentation_status();
    let back = status.back;
    let element = presentation_panels().root;
    let host = Rc::new(Host {
        animation: RefCell::new(None),
        animation_start: Cell::new(0.),
        changed: RefCell::new(vec![]),
        changed_timer: RefCell::new(None),
        child_request: RefCell::new(None),
        editor_panels: RefCell::new(vec![]),
        element: element.clone(),
        focus: Cell::new(0),
        focus_next: Cell::new(false),
        history_navigating: Cell::new(false),
        history_select: RefCell::new(None),
        keys: keys,
        lang_panel: RefCell::new(None),
        lockable: RefCell::new(vec![]),
        location_timer: RefCell::new(None),
        open: open,
        panels: RefCell::new(vec![]),
        reference: reference,
        parent_request: RefCell::new(None),
        reloads: RefCell::new(HashMap::new()),
        root: presentation_app(PresentationApp {
            status: status.root.clone(),
            panels: element.clone(),
        }).root,
        selections: RefCell::new(HashMap::new()),
        shown: RefCell::new(vec![]),
        start_focus: RefCell::new(None),
        status: status.root,
        status_ai: status.ai,
        status_from: Cell::new(0.),
        status_panel: status.panel,
        status_to: Cell::new(0.),
        theme: Rc::new(theme),
        webpage_panels: RefCell::new(vec![]),
        workspace: RefCell::new(None),
    });
    host
        .element
        .ref_own(
            |_| EventListener::new_with_options(
                &document(),
                "keydown",
                EventListenerOptions::enable_prevent_default(),
                {
                    let host: Weak<Host> = Rc::downgrade(&host);
                    move |e| {
                        let Some(host) = host.upgrade() else {
                            return;
                        };
                        let e: &KeyboardEvent = e.dyn_ref().unwrap();
                        let index = host.focus.get();
                        let panel = host.panels.borrow().get(index).cloned();
                        let Some(panel) = panel else {
                            return;
                        };
                        if host_result(&host, index, panel.panel_key(e)) {
                            e.prevent_default();
                            host_location_touch(&host);
                        }
                    }
                },
            ),
        );
    back.ref_on("click", {
        let host: Weak<Host> = Rc::downgrade(&host);
        move |_| {
            let Some(host) = host.upgrade() else {
                return;
            };
            host_result(&host, host.focus.get(), PanelResult::Unused(Action::PanelExit));
        }
    });
    host.element.ref_own(|_| EventListener::new(&window(), "popstate", {
        let host: Weak<Host> = Rc::downgrade(&host);
        move |e| {
            let Some(host) = host.upgrade() else {
                return;
            };
            let e: &PopStateEvent = e.dyn_ref().unwrap();
            let Some(state) = e.state().as_string() else {
                return;
            };
            let Ok((path, location)) = serde_json::from_str::<(String, Option<String>)>(&state) else {
                return;
            };
            host.history_navigating.set(true);
            host_jump(&host, path, location);
            host.history_navigating.set(false);
        }
    }));
    host.element.ref_on_resize({
        let host: Weak<Host> = Rc::downgrade(&host);
        move |_, _, _| {
            let Some(host) = host.upgrade() else {
                return;
            };
            host_show(&host);
        }
    });
    return host;
}

pub async fn host_open(
    host: &Rc<Host>,
    workspace: &HostWorkspace,
    path: String,
    select: Option<String>,
) -> Rc<dyn Panel> {
    if select.is_none() {
        if let Some(editor) = workspace.lang.lang_plugin_input_default(&path) {
            let program = EditorProgram::Plugin(editor.id);
            let panel =
                Rc::new(
                    EditorPanel::editor_new(
                        host.keys.clone(),
                        workspace.lang.clone(),
                        path.clone(),
                        program.clone(),
                        EditorTarget::File,
                    ),
                );
            host.editor_panels.borrow_mut().push((path, program, panel.clone()));
            return panel;
        }
    }
    return host_open_code(host, workspace, path, select).await;
}

pub fn host_open_child(host: &Rc<Host>, index: usize, child: Rc<dyn Panel>) {
    *host.child_request.borrow_mut() = None;
    let count = host.panels.borrow().len();
    host_splice(host, index + 1, count - index - 1, vec![child]);
    host_focus(host, index + 1);
    return;
}

async fn host_open_code(
    host: &Rc<Host>,
    workspace: &HostWorkspace,
    path: String,
    select: Option<String>,
) -> Rc<dyn Panel> {
    let opened = match workspace.client.client_send(ReqOpen { path: path.clone() }).await {
        Ok(opened) => opened,
        Err(e) => return Rc::new(ErrorPanel::error_new(path, false, &e)),
    };
    let panel = host_code(host, path, &opened.syntax, &opened.source, select.or(opened.location), Some(CodeEdit {
        client: workspace.client.clone(),
        host: host_panel_host(host),
        revision: opened.revision,
    }));
    host.lockable.borrow_mut().push(Rc::downgrade(&panel));
    return panel;
}

pub fn host_panel_host(host: &Rc<Host>) -> PanelHost {
    let host: Weak<Host> = Rc::downgrade(host);
    return PanelHost(Rc::new(move |panel, result| {
        let Some(host) = host.upgrade() else {
            return;
        };
        let Some(index) = host_index(&host, &panel) else {
            return;
        };
        host_result(&host, index, result);
    }));
}

pub fn host_result(host: &Rc<Host>, index: usize, result: PanelResult) -> bool {
    fn host_plugins_open(host: &Rc<Host>, index: usize) {
        let Some(workspace) = host_workspace(host) else {
            return;
        };
        let plugins = workspace.lang.lang_plugins();
        let rows = plugins.iter().map(lang_plugin_row).collect();
        let menu = MenuPanel::menu_new(host.keys.clone(), MenuSpec {
            act: Rc::new({
                let host: Weak<Host> = Rc::downgrade(host);
                let plugins: Vec<Plugin> = plugins;
                move |panel, action, selected| {
                    let Some(plugin) = selected.and_then(|i| plugins.get(i).cloned()) else {
                        return PanelResult::Unused(action);
                    };
                    match action {
                        Action::Enter | Action::Choose | Action::PluginToggle => {
                            let Some(workspace) = host.upgrade().and_then(|host| host_workspace(&host)) else {
                                return PanelResult::Used;
                            };
                            wasm_bindgen_futures::spawn_local({
                                let host = host.clone();
                                async move {
                                    let result = workspace.client.client_send(ReqPluginSet {
                                        enabled: !plugin.enabled.base,
                                        id: plugin.id.clone(),
                                    }).await;
                                    let Some(host) = host.upgrade() else {
                                        return;
                                    };
                                    let Some(index) = host_index(&host, &panel) else {
                                        return;
                                    };
                                    match result {
                                        Ok(_) => {
                                            host_splice(&host, index, 1, vec![]);
                                            host_plugins_open(&host, index - 1);
                                        },
                                        Err(e) => host_open_child(
                                            &host,
                                            index,
                                            Rc::new(ErrorPanel::error_new(plugin.id, false, &e)),
                                        ),
                                    }
                                }
                            });
                            return PanelResult::Used;
                        },
                        action => return PanelResult::Unused(action),
                    }
                }
            }),
            detail: vec![],
            path: host.panels.borrow()[index].panel_path(),
            question: None,
            rows: rows,
            select: None,
            toolbar: vec![
                (
                    Action::PluginToggle,
                    Icon::VisibilityOff,
                    "Enable or disable the selected plugin for projects that don't set it themselves",
                ),
            ],
            watch: vec![],
        });
        host_open_child(host, index, menu);
        return;
    }

    let action = match result {
        PanelResult::Ignored => return false,
        PanelResult::Used => return true,
        PanelResult::Detail(child) => {
            *host.child_request.borrow_mut() = None;
            let count = host.panels.borrow().len();
            host_splice(host, index + 1, count - index - 1, vec![child]);
            return true;
        },
        PanelResult::Replace(replacement) => {
            let focused = host.focus.get() == index;
            host_splice(host, index, 1, vec![replacement.clone()]);
            if focused {
                if replacement.panel_focusable() || index == 0 {
                    host_focus(host, index);
                } else {
                    host_focus(host, index - 1);
                }
            }
            return true;
        },
        PanelResult::Selected => {
            host_sync(host, index);
            return true;
        },
        PanelResult::Open(child) => {
            host_open_child(host, index, child);
            return true;
        },
        PanelResult::Jump(jump) => {
            host_jump(host, jump.path, jump.location);
            return true;
        },
        PanelResult::JumpRemote(jump) => {
            let Some(workspace) = host_workspace(host) else {
                return true;
            };
            let request = spawn_rooted({
                let host: Weak<Host> = Rc::downgrade(host);
                let name = lang_source_key(&jump.source).to_string();
                async move {
                    let response = workspace.client.client_send(ReqLangSourceRead {
                        server: jump.server,
                        source: jump.source,
                    }).await;
                    let Some(host) = host.upgrade() else {
                        return;
                    };
                    let panel: Rc<dyn Panel> = match response {
                        Ok(response) => match response.text {
                            Some(text) => host_code(&host, name, &response.syntax, &text, jump.location, None),
                            None => Rc::new(
                                ErrorPanel::error_new(name, false, "The language server has no text for this source"),
                            ),
                        },
                        Err(e) => Rc::new(ErrorPanel::error_new(name, false, &e)),
                    };
                    if index >= host.panels.borrow().len() {
                        return;
                    }
                    host_open_child(&host, index, panel);
                }
            });
            *host.child_request.borrow_mut() = Some(request);
            return true;
        },
        PanelResult::Unused(action) => action,
    };
    match action {
        Action::Enter => {
            let child = host.panels.borrow().get(index + 1).cloned();
            match child {
                Some(child) => {
                    if child.panel_focusable() {
                        host_focus(host, index + 1);
                    }
                },
                None => host.focus_next.set(true),
            }
        },
        Action::AiOpen => host_ai_open(host, index),
        Action::ToolsOpen => {
            let Some(workspace) = host_workspace(host) else {
                return true;
            };
            let panel = host.panels.borrow()[index].clone();
            let path = panel.panel_path();
            let expr =
                panel
                    .panel_cursor_reference()
                    .and_then(|r| Reference::reference_parse(&r).ok())
                    .and_then(|r| r.id);
            let request = spawn_rooted({
                let host: Weak<Host> = Rc::downgrade(host);
                async move {
                    let response = workspace.client.client_send(ReqLangTools { path: path.clone() }).await;
                    let Some(host) = host.upgrade() else {
                        return;
                    };
                    let panel: Rc<dyn Panel> = match response {
                        Err(e) => Rc::new(ErrorPanel::error_new(path, false, &e)),
                        Ok(response) => {
                            let mut rows = vec![];
                            let mut tools = vec![];
                            for server in response.servers {
                                for tool in server.tools {
                                    rows.push(MenuRow {
                                        faded: false,
                                        icon: Some(Icon::Build),
                                        target: None,
                                        text: tool.name.clone(),
                                    });
                                    tools.push((server.server.clone(), tool));
                                }
                            }
                            MenuPanel::menu_new(host.keys.clone(), MenuSpec {
                                act: Rc::new({
                                    let host: Weak<Host> = Rc::downgrade(&host);
                                    let path = path.clone();
                                    move |menu, action, selected| {
                                        fn host_tool_run(
                                            host: &Rc<Host>,
                                            origin: Rc<dyn Panel>,
                                            path: String,
                                            server: String,
                                            name: String,
                                            expr: Option<i64>,
                                            mut args: serde_json::Map<String, serde_json::Value>,
                                        ) {
                                            let Some(workspace) = host_workspace(host) else {
                                                return;
                                            };
                                            let panel_host = host_panel_host(host);
                                            let import_state =
                                                workspace
                                                    .lang
                                                    .lang_file(&path)
                                                    .and_then(
                                                        |file| file
                                                            .compiles
                                                            .iter()
                                                            .filter(|((s, _), _)| *s == server)
                                                            .map(|((_, import_state), _)| *import_state)
                                                            .next(),
                                                    );
                                            let Some(import_state) = import_state else {
                                                (panel_host.0)(
                                                    origin,
                                                    PanelResult::Replace(
                                                        Rc::new(
                                                            ErrorPanel::error_new(
                                                                path,
                                                                false,
                                                                &format!("{} has not compiled this file", server),
                                                            ),
                                                        ),
                                                    ),
                                                );
                                                return;
                                            };
                                            let Some(expr) = expr else {
                                                (panel_host.0)(
                                                    origin,
                                                    PanelResult::Replace(
                                                        Rc::new(
                                                            ErrorPanel::error_new(
                                                                path,
                                                                false,
                                                                "The cursor is not on an element",
                                                            ),
                                                        ),
                                                    ),
                                                );
                                                return;
                                            };
                                            args.insert("source".to_string(), serde_json::json!({
                                                "local": {
                                                    "path": path
                                                }
                                            }));
                                            args.insert(
                                                "import_state".to_string(),
                                                serde_json::Value::from(import_state),
                                            );
                                            args.insert("expr".to_string(), serde_json::Value::from(expr));
                                            let keys = host.keys.clone();
                                            wasm_bindgen_futures::spawn_local(async move {
                                                let response = workspace.client.client_send(ReqLangTool {
                                                    apply: true,
                                                    args_json: serde_json::Value::Object(args).to_string(),
                                                    client: workspace.client.id.to_string(),
                                                    name: name,
                                                    server: server,
                                                }).await;
                                                let panel: Rc<dyn Panel> = match response {
                                                    Err(e) => Rc::new(
                                                        ErrorPanel::error_new(path.clone(), false, &e),
                                                    ),
                                                    Ok(response) => {
                                                        let mut rows = vec![];
                                                        for file in &response.applied {
                                                            rows.push(MenuRow {
                                                                faded: false,
                                                                icon: Some(Icon::Edit),
                                                                target: None,
                                                                text: file.clone(),
                                                            });
                                                        }
                                                        let report =
                                                            serde_json::from_str::<serde_json::Value>(
                                                                &response.report_json,
                                                            )
                                                                .ok()
                                                                .and_then(|v| serde_json::to_string_pretty(&v).ok())
                                                                .unwrap_or(response.report_json.clone());
                                                        for line in report.lines() {
                                                            rows.push(MenuRow {
                                                                faded: false,
                                                                icon: None,
                                                                target: None,
                                                                text: line.to_string(),
                                                            });
                                                        }
                                                        MenuPanel::menu_new(keys, MenuSpec {
                                                            act: Rc::new(|_, action, _| PanelResult::Unused(action)),
                                                            detail: vec![],
                                                            path: path.clone(),
                                                            question: None,
                                                            rows: rows,
                                                            select: None,
                                                            toolbar: vec![],
                                                            watch: vec![],
                                                        })
                                                    },
                                                };
                                                (panel_host.0)(origin, PanelResult::Replace(panel));
                                            });
                                            return;
                                        }

                                        fn host_tool_prompt(
                                            host: &Rc<Host>,
                                            path: String,
                                            server: String,
                                            name: String,
                                            expr: Option<i64>,
                                            mut pending: Vec<(String, String)>,
                                            collected: serde_json::Map<String, serde_json::Value>,
                                        ) -> Rc<dyn Panel> {
                                            let (key, type_) = pending.remove(0);
                                            return PromptPanel::prompt_new(&key.clone(), "", false, vec![], Rc::new({
                                                let host: Weak<Host> = Rc::downgrade(host);
                                                move |prompt, text| {
                                                    let Some(host) = host.upgrade() else {
                                                        return PanelResult::Used;
                                                    };
                                                    let value = match type_.as_str() {
                                                        "string" => serde_json::Value::String(text),
                                                        "integer" => match text.trim().parse::<i64>() {
                                                            Ok(n) => serde_json::Value::from(n),
                                                            Err(_) => return PanelResult::Replace(
                                                                Rc::new(
                                                                    ErrorPanel::error_new(
                                                                        path.clone(),
                                                                        false,
                                                                        &format!("{} must be an integer", key),
                                                                    ),
                                                                ),
                                                            ),
                                                        },
                                                        _ => match serde_json::from_str::<serde_json::Value>(&text) {
                                                            Ok(v) => v,
                                                            Err(e) => return PanelResult::Replace(
                                                                Rc::new(
                                                                    ErrorPanel::error_new(
                                                                        path.clone(),
                                                                        false,
                                                                        &format!("{} must be JSON: {}", key, e),
                                                                    ),
                                                                ),
                                                            ),
                                                        },
                                                    };
                                                    let mut collected = collected.clone();
                                                    collected.insert(key.clone(), value);
                                                    if pending.is_empty() {
                                                        host_tool_run(
                                                            &host,
                                                            prompt,
                                                            path.clone(),
                                                            server.clone(),
                                                            name.clone(),
                                                            expr,
                                                            collected,
                                                        );
                                                        return PanelResult::Used;
                                                    }
                                                    return PanelResult::Replace(
                                                        host_tool_prompt(
                                                            &host,
                                                            path.clone(),
                                                            server.clone(),
                                                            name.clone(),
                                                            expr,
                                                            pending.clone(),
                                                            collected,
                                                        ),
                                                    );
                                                }
                                            }));
                                        }

                                        if action != Action::Enter {
                                            return PanelResult::Unused(action);
                                        }
                                        let (Some(host), Some(selected)) = (host.upgrade(), selected) else {
                                            return PanelResult::Used;
                                        };
                                        let (server, tool) = tools[selected].clone();
                                        let mut pending = vec![];
                                        if let Some(properties) =
                                            serde_json::from_str::<serde_json::Value>(&tool.args_schema_json)
                                                .ok()
                                                .and_then(|schema| schema.get("properties").cloned())
                                                .and_then(|properties| properties.as_object().cloned()) {
                                            for (key, property) in properties {
                                                if key == "source" || key == "import_state" || key == "expr" {
                                                    continue;
                                                }
                                                pending.push(
                                                    (
                                                        key,
                                                        property
                                                            .get("type")
                                                            .and_then(|t| t.as_str())
                                                            .unwrap_or("json")
                                                            .to_string(),
                                                    ),
                                                );
                                            }
                                        }
                                        if pending.is_empty() {
                                            host_tool_run(
                                                &host,
                                                menu,
                                                path.clone(),
                                                server,
                                                tool.name,
                                                expr,
                                                serde_json::Map::new(),
                                            );
                                            return PanelResult::Used;
                                        }
                                        return PanelResult::Open(
                                            host_tool_prompt(
                                                &host,
                                                path.clone(),
                                                server,
                                                tool.name,
                                                expr,
                                                pending,
                                                serde_json::Map::new(),
                                            ),
                                        );
                                    }
                                }),
                                detail: vec![],
                                path: path.clone(),
                                question: None,
                                rows: rows,
                                select: None,
                                toolbar: vec![],
                                watch: vec![],
                            })
                        },
                    };
                    if index >= host.panels.borrow().len() {
                        return;
                    }
                    host_open_child(&host, index, panel);
                }
            });
            *host.child_request.borrow_mut() = Some(request);
        },
        Action::EditorOpen => host_editors_open(host, index),
        Action::PluginsOpen => host_plugins_open(host, index),
        Action::AiOpenReference | Action::AiReferenceAppend => {
            let panel = host.panels.borrow()[index].clone();
            let Some(reference) = panel.panel_reference() else {
                return true;
            };
            (host.reference)(host, panel, match action {
                Action::AiOpenReference => HostReferenceTarget::ThreadNew,
                _ => HostReferenceTarget::Thread,
            }, reference);
        },
        Action::HistoryBack => _ = window().history().unwrap().back(),
        Action::HistoryForward => _ = window().history().unwrap().forward(),
        Action::Exit | Action::PanelExit => {
            if index > 0 {
                host_focus(host, index - 1);
                return true;
            }
            let panel = host.panels.borrow()[0].clone();
            let Some(parent) = panel.panel_parent() else {
                return true;
            };
            let request = spawn_rooted({
                let host: Weak<Host> = Rc::downgrade(host);
                async move {
                    let Some(host) = host.upgrade() else {
                        return;
                    };
                    let parent = (host.open)(&host, true, parent, Some(panel.panel_path())).await;
                    if host_index(&host, &panel) != Some(0) {
                        return;
                    }
                    host_splice(&host, 0, 0, vec![parent]);
                    host_focus(&host, 0);
                }
            });
            *host.parent_request.borrow_mut() = Some(request);
        },
        _ => { },
    }
    return true;
}

fn host_schedule_reload(host: &Rc<Host>) {
    let timer = Timeout::new(100, {
        let host = host.clone();
        move || {
            *host.changed_timer.borrow_mut() = None;
            let paths = std::mem::take(&mut *host.changed.borrow_mut());
            let panels = host.panels.borrow().clone();
            for panel in panels {
                let Some(dir) = paths.iter().find_map(|p| match panel.panel_changed(p) {
                    Some(PanelChange::Reload(dir)) => Some(dir),
                    Some(PanelChange::Handled) | None => None,
                }) else {
                    continue;
                };
                let path = panel.panel_path();
                let request = spawn_rooted({
                    let host: Weak<Host> = Rc::downgrade(&host);
                    let path = path.clone();
                    async move {
                        let Some(host) = host.upgrade() else {
                            return;
                        };
                        let select = if dir {
                            panel.panel_selection().map(|(_, p)| p)
                        } else {
                            panel.panel_cursor_reference()
                        };
                        let replacement = (host.open)(&host, dir, path, select).await;
                        let Some(index) = host_index(&host, &panel) else {
                            return;
                        };
                        let focused = host.focus.get() == index;
                        host_splice(&host, index, 1, vec![replacement.clone()]);
                        if !focused {
                            return;
                        }
                        if replacement.panel_focusable() || index == 0 {
                            host_focus(&host, index);
                        } else {
                            host_focus(&host, index - 1);
                        }
                    }
                });
                host.reloads.borrow_mut().insert(path, request);
            }
        }
    });
    *host.changed_timer.borrow_mut() = Some(timer);
    return;
}

fn host_show(host: &Rc<Host>) {
    fn host_progress(host: &Host, now: f64) -> f64 {
        return ezing::quad_inout(((now - host.animation_start.get()) / 200.).clamp(0., 1.));
    }

    fn host_animate(host: &Rc<Host>, now: f64) {
        let progress = host_progress(host, now);
        _ =
            host
                .status
                .raw()
                .dyn_into::<HtmlElement>()
                .unwrap()
                .style()
                .set_property(
                    "left",
                    &format!(
                        "{}px",
                        (host.status_from.get() + (host.status_to.get() - host.status_from.get()) * progress).round()
                    ),
                );
        let mut shown = host.shown.borrow_mut();
        for entry in shown.iter() {
            _ =
                entry
                    .element
                    .raw()
                    .dyn_into::<HtmlElement>()
                    .unwrap()
                    .style()
                    .set_property(
                        "left",
                        &format!("{}px", (entry.from + (entry.to - entry.from) * progress).round()),
                    );
        }
        if progress < 1. {
            *host.animation.borrow_mut() = Some(request_animation_frame({
                let host: Weak<Host> = Rc::downgrade(host);
                move |_| {
                    let Some(host) = host.upgrade() else {
                        return;
                    };
                    host_animate(&host, js_sys::Date::now());
                }
            }));
            return;
        }
        host.status_from.set(host.status_to.get());
        let mut i = 0;
        while i < shown.len() {
            if !shown[i].leaving {
                shown[i].from = shown[i].to;
                i += 1;
                continue;
            }
            host.element.ref_splice(i, 1, vec![]);
            shown.remove(i).panel.panel_detach();
        }
        return;
    }

    let panels = host.panels.borrow();
    let focus = host.focus.get();
    let width = host.element.raw().client_width() as f64;
    let status_width = host.status.raw().dyn_into::<HtmlElement>().unwrap().offset_width() as f64;
    let available = width - status_width;
    let mut status_left = 0.;
    let mut wanted = vec![];
    if focus < panels.len() {
        let min_width = |i: usize| panels[i].panel_size() * 96. / 2.54;
        let mut start = focus;
        let mut end = focus + 1;
        let mut used = min_width(focus);
        while end < panels.len() && used + min_width(end) <= available {
            used += min_width(end);
            end += 1;
        }
        while start > 0 && used + min_width(start - 1) <= available {
            start -= 1;
            used += min_width(start);
        }
        let mut edge: f64 = 0.;
        for i in start .. end {
            if i == focus {
                status_left = edge.round();
                edge += status_width;
            }
            let left = edge;
            edge += min_width(i) * available / used;
            wanted.push((i, left.round(), edge.round() - left.round()));
        }
    }
    let progress = host_progress(host, js_sys::Date::now());
    host.status_from.set(host.status_from.get() + (host.status_to.get() - host.status_from.get()) * progress);
    host.status_to.set(status_left);
    let mut shown = host.shown.borrow_mut();
    for entry in shown.iter_mut() {
        entry.from = entry.from + (entry.to - entry.from) * progress;
        if wanted.iter().any(|(i, _, _)| panel_same(&panels[*i], &entry.panel)) {
            continue;
        }
        entry.leaving = true;
        let off_left = wanted.first().is_some_and(|(start, _, _)| {
            return panels[..*start].iter().any(|p| panel_same(p, &entry.panel));
        });
        entry.to = if off_left {
            -(entry.element.raw().client_width() as f64)
        } else {
            width
        };
    }
    for (i, left, panel_width) in wanted {
        let panel = &panels[i];
        let entry = match shown.iter_mut().position(|e| panel_same(&e.panel, panel)) {
            Some(existing) => &mut shown[existing],
            None => {
                let element = panel.panel_attach();
                element.ref_own(
                    |e| EventListener::new_with_options(
                        &e.raw(),
                        "mousedown",
                        EventListenerOptions::enable_prevent_default(),
                        {
                            let host: Weak<Host> = Rc::downgrade(host);
                            let panel = panel.clone();
                            move |e| {
                                let e: &MouseEvent = e.dyn_ref().unwrap();
                                let Some(host) = host.upgrade() else {
                                    return;
                                };
                                let Some(index) = host_index(&host, &panel) else {
                                    return;
                                };
                                if e.button() == 0 && panel.panel_focusable() {
                                    host_focus(&host, index);
                                }
                                if host_result(&host, index, panel.panel_mouse(e)) {
                                    e.prevent_default();
                                }
                                host_location_touch(&host);
                            }
                        },
                    ),
                );
                host.element.ref_push(element.clone());
                shown.push(Shown {
                    element: element,
                    from: if i < focus {
                        -panel_width
                    } else {
                        width
                    },
                    leaving: false,
                    panel: panel.clone(),
                    to: 0.,
                });
                shown.last_mut().unwrap()
            },
        };
        entry.leaving = false;
        entry.to = left;
        let style = entry.element.raw().dyn_into::<HtmlElement>().unwrap().style();
        _ = style.set_property("width", &format!("{}px", panel_width));
        _ = style.set_property("left", &format!("{}px", entry.from.round()));
        presentation_panel_focus_set(PresentationPanelFocusSet {
            root: entry.element.clone(),
            focused: i == focus,
        });
    }
    drop(shown);
    drop(panels);
    host.animation_start.set(js_sys::Date::now());
    host_animate(host, js_sys::Date::now());
    return;
}

pub fn host_splice(host: &Rc<Host>, offset: usize, remove: usize, add: Vec<Rc<dyn Panel>>) {
    let focus = host.focus.get();
    if focus >= offset + remove {
        host.focus.set(focus - remove + add.len());
    }
    let workspace = host_workspace(host);
    for panel in &add {
        panel.panel_editable(host_editable(host, &panel.panel_path()));
        let Some(workspace) = &workspace else {
            continue;
        };
        let path = panel.panel_path();
        if !host_workspace_contains(workspace, &path) || !Lang::lang_path_relevant(&path) {
            continue;
        }
        panel.panel_lang_errors(&path, &workspace.lang.lang_errors(&path));
        panel.panel_lang_nodes(&path, &workspace.lang.lang_nodes(&path), &workspace.lang);
        workspace.lang.lang_load(path);
    }
    host.panels.borrow_mut().splice(offset .. offset + remove, add);
    host_show(host);
    host_locks_reconcile(host);
    return;
}

pub fn host_start(host: &Rc<Host>, root: Rc<dyn Panel>) {
    host_splice(host, 0, 0, vec![root]);
    host_focus(host, 0);
    return;
}

fn host_status_refresh(host: &Rc<Host>) {
    fn host_status_button(icon: Icon, title: &str) -> El {
        return presentation_status_button(PresentationStatusButton {
            icon: icon,
            title: title.to_string(),
            spin: false,
            off: false,
            badge: None,
        }).root;
    }

    host.status_panel.ref_clear();
    let panel = host.panels.borrow().get(host.focus.get()).cloned();
    let Some(panel) = panel else {
        return;
    };
    let Some(workspace) = host_workspace(host) else {
        return;
    };
    let path = panel.panel_path();
    if let Some(holder) = workspace.locks.borrow().get(&path) {
        host
            .status_panel
            .ref_push(
                host_status_button(Icon::Lock, &format!("Read only: another page ({}) is editing this file", holder)),
            );
    }
    if host_workspace_contains(&workspace, &path) && Lang::lang_path_relevant(&path) {
        if workspace.lang.lang_is_root(&path) {
            host
                .status_panel
                .ref_push(host_status_button(Icon::Star, "A root: the language server builds this file"));
        } else if !workspace.lang.lang_reachable(&path) {
            host
                .status_panel
                .ref_push(host_status_button(Icon::StarBorder, "Not built: no root imports this file"));
        }
    }
    let Some(file) = workspace.lang.lang_file(&path) else {
        return;
    };
    if !file.dirty.is_empty() {
        host.status_panel.ref_push(presentation_status_button(PresentationStatusButton {
            icon: Icon::Autorenew,
            title: "Compiling".to_string(),
            spin: true,
            off: false,
            badge: None,
        }).root);
    }
    let errors = workspace.lang.lang_errors(&path).len();
    let logs = presentation_status_button(PresentationStatusButton {
        icon: Icon::ListAlt,
        title: "Compile logs and errors".to_string(),
        spin: false,
        off: !workspace.lang.lang_running(),
        badge: (errors > 0).then(|| errors.to_string()),
    }).root;
    logs.ref_on("click", {
        let host: Weak<Host> = Rc::downgrade(host);
        let path = path.clone();
        move |_| {
            let Some(host) = host.upgrade() else {
                return;
            };
            let Some(workspace) = host_workspace(&host) else {
                return;
            };
            if let Some((shown, panel)) = host.lang_panel.borrow().as_ref() {
                if *shown == path {
                    if let Some(existing) = host_index(&host, panel) {
                        host_focus(&host, existing);
                        return;
                    }
                }
            }
            let panel: Rc<dyn Panel> =
                Rc::new(LangPanel::lang_new(host.keys.clone(), workspace.lang.clone(), path.clone()));
            *host.lang_panel.borrow_mut() = Some((path.clone(), panel.clone()));
            host_open_child(&host, host.focus.get(), panel);
        }
    });
    host.status_panel.ref_push(logs);
    if !host_editor_choices(&workspace.lang, &path).is_empty() {
        let button = host_status_button(Icon::Extension, "Open the file as");
        button.ref_on("click", {
            let host: Weak<Host> = Rc::downgrade(host);
            move |_| {
                let Some(host) = host.upgrade() else {
                    return;
                };
                host_editors_open(&host, host.focus.get());
            }
        });
        host.status_panel.ref_push(button);
    }
    return;
}

fn host_sync(host: &Rc<Host>, index: usize) {
    let panel = host.panels.borrow()[index].clone();
    let count = host.panels.borrow().len();
    let Some((dir, path)) = panel.panel_selection() else {
        return;
    };
    *host.child_request.borrow_mut() = None;
    let current = host.panels.borrow().get(index + 1).map(|p| p.panel_path());
    if current.as_deref() == Some(path.as_str()) {
        return;
    }
    host_splice(host, index + 1, count - index - 1, vec![]);
    host.selections.borrow_mut().insert(panel.panel_path(), path.clone());
    if let Some(workspace) = host_workspace(host).filter(|w| host_workspace_contains(w, &panel.panel_path())) {
        wasm_bindgen_futures::spawn_local({
            let request = ReqLocationSet {
                path: panel.panel_path(),
                location: path.clone(),
            };
            async move {
                _ = workspace.client.client_send(request).await;
            }
        });
    }
    let select =
        host.history_select.borrow_mut().take_if(|(file, _)| *file == path).map(|(_, location)| location);
    let request = spawn_rooted({
        let host: Weak<Host> = Rc::downgrade(host);
        async move {
            let Some(host_strong) = host.upgrade() else {
                return;
            };
            let child = (host_strong.open)(&host_strong, dir, path, select).await;
            drop(host_strong);
            let Some(host) = host.upgrade() else {
                return;
            };
            let Some(index) = host_index(&host, &panel) else {
                return;
            };
            let child_path = child.panel_path();
            let start =
                host.start_focus.borrow().as_ref().is_some_and(|file| Path::new(file).starts_with(&child_path));
            if host.start_focus.borrow().as_deref() == Some(child_path.as_str()) {
                *host.start_focus.borrow_mut() = None;
            }
            let jump = start || (host.focus.get() == index && host.focus_next.get() && child.panel_focusable());
            let count = host.panels.borrow().len();
            host_splice(&host, index + 1, count - index - 1, vec![child]);
            if jump {
                host_focus(&host, index + 1);
            }
        }
    });
    *host.child_request.borrow_mut() = Some(request);
    return;
}

pub fn host_workspace(host: &Host) -> Option<Rc<HostWorkspace>> {
    return host.workspace.borrow().clone();
}

fn host_workspace_contains(workspace: &HostWorkspace, path: &str) -> bool {
    return Path::new(path).starts_with(&workspace.dir);
}

pub fn host_workspace_new(
    keys: Keymap,
    client: Client,
    dir: String,
    locks: Vec<Lock>,
    lang_projects: Vec<LangServerProject>,
    plugins: Vec<Plugin>,
    plugin_defaults: PluginDefaults,
) -> Rc<HostWorkspace> {
    return Rc::new(HostWorkspace {
        ai: Ai::ai_new(keys, client.clone()),
        lang: Lang::lang_new(client.clone(), lang_projects, plugins, plugin_defaults, dir.clone()),
        held: RefCell::new(HashSet::new()),
        locks: RefCell::new(
            locks.into_iter().filter(|l| *l.holder != *client.id).map(|l| (l.path, l.holder)).collect(),
        ),
        ping: RefCell::new(None),
        client: client,
        dir: dir,
        last_seq: Cell::new(None),
        reconnect: RefCell::new(None),
        socket: RefCell::new(None),
    });
}

pub fn host_workspace_set(host: &Rc<Host>, workspace: Option<Rc<HostWorkspace>>) {
    fn host_status_ai_refresh(host: &Rc<Host>) {
        host.status_ai.ref_clear();
        let Some(workspace) = host_workspace(host) else {
            return;
        };
        let status = workspace.ai.status.get();
        let (icon, title) = match status {
            AiStatus::Off => (Icon::ChatBubble, "No Claude session"),
            AiStatus::Thinking => (
                Icon::HourglassEmpty,
                "Claude is thinking; editing is paused until the session is cleared",
            ),
            AiStatus::Waiting => (
                Icon::Chat,
                "Claude is waiting for you; editing is paused until the session is cleared",
            ),
        };
        let button = presentation_status_button(PresentationStatusButton {
            icon: icon,
            title: title.to_string(),
            spin: false,
            off: status == AiStatus::Off,
            badge: None,
        }).root;
        button.ref_on("click", {
            let host: Weak<Host> = Rc::downgrade(host);
            move |_| {
                let Some(host) = host.upgrade() else {
                    return;
                };
                host_ai_open(&host, host.focus.get());
            }
        });
        host.status_ai.ref_push(button);
        return;
    }

    fn host_connect(host: &Rc<Host>, workspace: &Rc<HostWorkspace>) {
        let location = window().location();
        let scheme = if location.protocol().unwrap() == "https:" {
            "wss"
        } else {
            "ws"
        };
        let socket =
            WebSocket::new(
                &format!("{}://{}{}", scheme, location.host().unwrap(), workspace.client.client_url(WS_PATH)),
            ).unwrap();
        let open = EventListener::new(&socket, "open", {
            let host: Weak<Host> = Rc::downgrade(host);
            let workspace: Weak<HostWorkspace> = Rc::downgrade(workspace);
            let socket = socket.clone();
            move |_| {
                let (Some(host), Some(workspace)) = (host.upgrade(), workspace.upgrade()) else {
                    return;
                };
                socket.send_with_str(&serde_json::to_string(&WsClient {
                    client: workspace.client.id.to_string(),
                    since: workspace.last_seq.get(),
                }).unwrap()).unwrap();
                let held = workspace.held.borrow().iter().cloned().collect::<Vec<_>>();
                for path in held {
                    host_lock_acquire(&host, &workspace, path);
                }
            }
        });
        *workspace.ping.borrow_mut() = Some(Interval::new(15000, {
            let socket = socket.clone();
            move || {
                if socket.ready_state() == WebSocket::OPEN {
                    _ = socket.send_with_str("ping");
                }
            }
        }));
        let message = EventListener::new(&socket, "message", {
            let host: Weak<Host> = Rc::downgrade(host);
            let workspace: Weak<HostWorkspace> = Rc::downgrade(workspace);
            move |e| {
                let (Some(host), Some(workspace)) = (host.upgrade(), workspace.upgrade()) else {
                    return;
                };
                let e: &MessageEvent = e.dyn_ref().unwrap();
                let data = e.data().as_string().unwrap();
                let event = match serde_json::from_str::<WsServer>(&data).unwrap() {
                    WsServer::Gap => {
                        workspace.ai.ai_load();
                        let paths =
                            host
                                .panels
                                .borrow()
                                .iter()
                                .map(|p| p.panel_path())
                                .filter(|p| host_workspace_contains(&workspace, p))
                                .collect::<Vec<_>>();
                        for path in &paths {
                            if Lang::lang_path_relevant(path) {
                                workspace.lang.lang_load(path.clone());
                            }
                        }
                        host.changed.borrow_mut().extend(paths);
                        host_schedule_reload(&host);
                        return;
                    },
                    WsServer::Event(event) => {
                        if workspace.last_seq.get().is_some_and(|last| event.seq <= last) {
                            return;
                        }
                        workspace.last_seq.set(Some(event.seq));
                        event.event
                    },
                };
                match event {
                    Event::FileChanged(changed) => host_changed(&host, changed.path),
                    Event::Ai(ai) => workspace.ai.ai_message(ai.message),
                    Event::AiStatus(status) => workspace.ai.ai_status(status.status),
                    Event::LangServer(lang) => workspace.lang.lang_announce(&lang.server, lang.announce),
                    Event::LangServerStatus(status) => {
                        workspace.lang.lang_status(&status.server, status.running);
                        host_status_refresh(&host);
                    },
                    Event::Plugins(plugins) => workspace.lang.lang_plugins_set(plugins.plugins),
                    Event::Lock(lock) => {
                        if *lock.holder == *workspace.client.id {
                            return;
                        }
                        {
                            let mut locks = workspace.locks.borrow_mut();
                            if lock.held {
                                locks.insert(lock.path, lock.holder);
                            } else if locks.get(&lock.path) == Some(&lock.holder) {
                                locks.remove(&lock.path);
                            }
                        }
                        host_editable_refresh(&host);
                        host_locks_reconcile(&host);
                        host_status_refresh(&host);
                    },
                }
            }
        });
        let close = EventListener::new(&socket, "close", {
            let host: Weak<Host> = Rc::downgrade(host);
            let workspace: Weak<HostWorkspace> = Rc::downgrade(workspace);
            move |_| {
                let Some(workspace_strong) = workspace.upgrade() else {
                    return;
                };
                *workspace_strong.reconnect.borrow_mut() = Some(Timeout::new(1000, {
                    let host = host.clone();
                    let workspace = workspace.clone();
                    move || {
                        let (Some(host), Some(workspace)) = (host.upgrade(), workspace.upgrade()) else {
                            return;
                        };
                        if !host.workspace.borrow().as_ref().is_some_and(|w| Rc::ptr_eq(w, &workspace)) {
                            return;
                        }
                        host_connect(&host, &workspace);
                    }
                }));
            }
        });
        *workspace.socket.borrow_mut() = Some((socket, vec![open, message, close]));
        return;
    }

    let same = match (&*host.workspace.borrow(), &workspace) {
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    };
    if same {
        return;
    }
    if let Some(old) = host.workspace.borrow_mut().take() {
        *old.socket.borrow_mut() = None;
        *old.ping.borrow_mut() = None;
        *old.reconnect.borrow_mut() = None;
        *old.ai.changed.borrow_mut() = None;
        *old.lang.changed.borrow_mut() = None;
        *old.lang.plugins_changed.borrow_mut() = None;
    }
    host.status_ai.ref_clear();
    let Some(workspace) = workspace else {
        return;
    };
    *workspace.ai.changed.borrow_mut() = Some(Rc::new({
        let host: Weak<Host> = Rc::downgrade(host);
        move |_: AiStatus| {
            let Some(host) = host.upgrade() else {
                return;
            };
            host_editable_refresh(&host);
            host_status_ai_refresh(&host);
        }
    }));
    *workspace.lang.changed.borrow_mut() = Some(Rc::new({
        let host: Weak<Host> = Rc::downgrade(host);
        move |path: &str| {
            let Some(host) = host.upgrade() else {
                return;
            };
            let Some(workspace) = host_workspace(&host) else {
                return;
            };
            let errors = workspace.lang.lang_errors(path);
            let nodes = workspace.lang.lang_nodes(path);
            let panels = host.panels.borrow().clone();
            for panel in panels {
                panel.panel_lang_errors(path, &errors);
                panel.panel_lang_nodes(path, &nodes, &workspace.lang);
            }
            host_status_refresh(&host);
        }
    }));
    *workspace.lang.plugins_changed.borrow_mut() = Some(Rc::new({
        let host: Weak<Host> = Rc::downgrade(host);
        move || {
            let Some(host) = host.upgrade() else {
                return;
            };
            let editors =
                host.editor_panels.borrow().iter().map(|(_, _, panel)| panel.clone()).collect::<Vec<_>>();
            for editor in editors {
                editor.editor_plugins_changed();
            }
        }
    }));
    workspace.ai.ai_load();
    *host.workspace.borrow_mut() = Some(workspace.clone());
    host_status_ai_refresh(host);
    host_connect(host, &workspace);
    return;
}

pub type HostOpen =
    Rc<dyn Fn(&Rc<Host>, bool, String, Option<String>) -> LocalBoxFuture<'static, Rc<dyn Panel>>>;
pub type HostReference = Rc<dyn Fn(&Rc<Host>, Rc<dyn Panel>, HostReferenceTarget, PanelReference)>;

pub enum HostReferenceTarget {
    Thread,
    ThreadNew,
}

pub struct HostWorkspace {
    pub ai: Rc<Ai>,
    pub client: Client,
    pub dir: String,
    held: RefCell<HashSet<String>>,
    pub lang: Rc<Lang>,
    last_seq: Cell<Option<u64>>,
    locks: RefCell<HashMap<String, String>>,
    ping: RefCell<Option<Interval>>,
    reconnect: RefCell<Option<Timeout>>,
    socket: RefCell<Option<(WebSocket, Vec<EventListener>)>>,
}

fn panel_same(a: &Rc<dyn Panel>, b: &Rc<dyn Panel>) -> bool {
    return std::ptr::addr_eq(Rc::as_ptr(a), Rc::as_ptr(b));
}

struct Shown {
    element: El,
    from: f64,
    leaving: bool,
    panel: Rc<dyn Panel>,
    to: f64,
}
