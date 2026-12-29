use {
    crate::{
        client::{
            Client,
            client_post,
        },
        host::{
            Host,
            HostOpen,
            HostReference,
            HostReferenceTarget,
            HostWorkspace,
            host_ai_reference,
            host_changed,
            host_code,
            host_focus_path,
            host_index,
            host_list,
            host_new,
            host_open,
            host_open_child,
            host_panel_host,
            host_start,
            host_workspace,
            host_workspace_new,
            host_workspace_set,
        },
        lang::lang_plugin_row,
        panels::{
            Panel,
            PanelReference,
            PanelResult,
            PanelResultJump,
            error::ErrorPanel,
            filesystem::FilesystemPanel,
            menu::{
                MenuPanel,
                MenuRow,
                MenuSpec,
            },
            panel_theme_apply,
            prompt::PromptPanel,
        },
        presentation::{
            Icon,
            PresentationPageError,
            presentation_page_error,
        },
    },
    gloo_events::EventListener,
    gloo_timers::callback::Timeout,
    gloo_utils::window,
    merman_api::{
        FORGE_API_PATH,
        FORGE_WS_PATH,
        ForgeEvent,
        ListEntry,
        ReqBlobRead,
        ReqForgeStart,
        ReqGithubImport,
        ReqGithubInfo,
        ReqGithubTokenSet,
        ReqPluginList,
        ReqPluginSet,
        ReqProjectAll,
        ReqProjectCreate,
        ReqProjectDetail,
        ReqProjectHidden,
        ReqProjectList,
        ReqProjectPluginList,
        ReqProjectPluginSet,
        ReqProjectPush,
        ReqProjectTagAdd,
        ReqProjectTagRemove,
        ReqProjectVisibility,
        ReqStart,
        ReqTagList,
        ReqThreadAddProject,
        ReqThreadCheckpoint,
        ReqThreadCreate,
        ReqThreadDiff,
        ReqThreadHalt,
        ReqThreadInfo,
        ReqThreadList,
        ReqThreadMerge,
        ReqThreadRename,
        ReqThreadUnhalt,
        ReqTreeList,
        RespList,
        RespThreadMerge,
        THREAD_PATH,
        ThreadBase,
        ThreadBaseLive,
        ThreadBaseMain,
        ThreadBaseTurn,
        ThreadInfo,
        ThreadState,
        TurnKind,
        forge::ReqTrait,
        forge_rev_decode,
        forge_rev_encode,
    },
    merman_core::{
        keys::{
            Action,
            Keymap,
            SpecKeys,
        },
        spec::SpecTheme,
    },
    rooting::{
        set_root,
        set_root_non_dom,
    },
    serde::{
        Deserialize,
        Serialize,
    },
    std::{
        cell::RefCell,
        collections::{
            BTreeSet,
            HashMap,
        },
        rc::{
            Rc,
            Weak,
        },
    },
    wasm_bindgen::{
        JsCast,
        prelude::*,
    },
    web_sys::{
        MessageEvent,
        RequestInit,
        WebSocket,
    },
};

#[wasm_bindgen]
pub fn start_forge() {
    console_error_panic_hook::set_once();
    wasm_bindgen_futures::spawn_local(async {
        struct Forge {
            host: RefCell<Weak<Host>>,
            keys: Keymap,
            logged_in: bool,
            reconnect: RefCell<Option<Timeout>>,
            socket: RefCell<Option<(WebSocket, Vec<EventListener>)>>,
            threads: RefCell<HashMap<String, Rc<HostWorkspace>>>,
        }

        async fn forge_send<I: ReqTrait>(req: I) -> Result<I::Resp, String> {
            return client_post(FORGE_API_PATH, &req.to_enum()).await;
        }

        fn forge_connect(forge: &Rc<Forge>) {
            let location = window().location();
            let scheme = if location.protocol().unwrap() == "https:" {
                "wss"
            } else {
                "ws"
            };
            let socket =
                WebSocket::new(&format!("{}://{}{}", scheme, location.host().unwrap(), FORGE_WS_PATH)).unwrap();
            let open = EventListener::new(&socket, "open", {
                let forge: Weak<Forge> = Rc::downgrade(forge);
                move |_| {
                    let Some(forge) = forge.upgrade() else {
                        return;
                    };
                    let host = forge.host.borrow().upgrade();
                    if let Some(host) = host {
                        host_changed(&host, "forge:".to_string());
                    }
                }
            });
            let message = EventListener::new(&socket, "message", {
                let forge: Weak<Forge> = Rc::downgrade(forge);
                move |e| {
                    let Some(forge) = forge.upgrade() else {
                        return;
                    };
                    let e: &MessageEvent = e.dyn_ref().unwrap();
                    let Ok(ForgeEvent::Changed(changed)) =
                        serde_json::from_str::<ForgeEvent>(&e.data().as_string().unwrap()) else {
                            return;
                        };
                    let host = forge.host.borrow().upgrade();
                    if let Some(host) = host {
                        host_changed(&host, changed.path);
                    }
                }
            });
            let close = EventListener::new(&socket, "close", {
                let forge: Weak<Forge> = Rc::downgrade(forge);
                move |_| {
                    let Some(forge_strong) = forge.upgrade() else {
                        return;
                    };
                    *forge_strong.reconnect.borrow_mut() = Some(Timeout::new(1000, {
                        let forge = forge.clone();
                        move || {
                            if let Some(forge) = forge.upgrade() {
                                forge_connect(&forge);
                            }
                        }
                    }));
                }
            });
            *forge.socket.borrow_mut() = Some((socket, vec![open, message, close]));
            return;
        }

        fn forge_reference(
            forge: &Rc<Forge>,
            host: &Rc<Host>,
            panel: Rc<dyn Panel>,
            target: HostReferenceTarget,
            reference: PanelReference,
        ) {
            let workspace = host_workspace(host);
            let mut text = String::new();
            if let Some(location) = &reference.location {
                let relative =
                    workspace
                        .as_ref()
                        .and_then(|w| location.strip_prefix(&format!("{}/", w.dir)).map(str::to_string))
                        .or_else(|| {
                            let (project, rest) = location.strip_prefix("forge:/project/")?.split_once('/')?;
                            let (_, file) = rest.strip_prefix("code/")?.split_once('/')?;
                            return Some(format!("{}/{}", project, file));
                        })
                        .unwrap_or_else(|| location.clone());
                text.push_str(&relative);
            }
            match &reference.quote {
                Some(quote) => {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    for line in quote.lines() {
                        text.push_str("> ");
                        text.push_str(line);
                        text.push('\n');
                    }
                },
                None => text.push(' '),
            }
            match target {
                HostReferenceTarget::Thread => {
                    let Some(index) = host_index(host, &panel) else {
                        return;
                    };
                    if workspace.is_none() {
                        host_open_child(
                            host,
                            index,
                            Rc::new(ErrorPanel::error_new(String::new(), false, "Open a thread first")),
                        );
                        return;
                    }
                    host_ai_reference(host, index, &text);
                },
                HostReferenceTarget::ThreadNew => {
                    let forge = forge.clone();
                    let host: Weak<Host> = Rc::downgrade(host);
                    let path = panel.panel_path();
                    wasm_bindgen_futures::spawn_local(async move {
                        let created: Result<String, String> = async {
                            let base = if path.is_empty() || path.starts_with('/') {
                                let current = workspace.ok_or_else(|| "Open a thread first".to_string())?;
                                let thread =
                                    forge
                                        .threads
                                        .borrow()
                                        .iter()
                                        .find(|(_, w)| Rc::ptr_eq(w, &current))
                                        .map(|(id, _)| id.clone())
                                        .ok_or_else(|| "Open a thread first".to_string())?;
                                ThreadBase::Live(ThreadBaseLive { thread: thread })
                            } else {
                                let parts =
                                    path.strip_prefix("forge:/").unwrap_or(&path).split('/').collect::<Vec<_>>();
                                match parts.as_slice() {
                                    ["project", project, "code", rev, ..] => {
                                        let rev = forge_rev_decode(rev);
                                        match rev.strip_prefix("thread:") {
                                            Some(turn) => {
                                                let (thread, turn) =
                                                    turn
                                                        .split_once(':')
                                                        .ok_or_else(|| "Not a thread turn".to_string())?;
                                                ThreadBase::Turn(ThreadBaseTurn {
                                                    thread: thread.to_string(),
                                                    turn: turn.parse::<u64>().map_err(|e| e.to_string())?,
                                                })
                                            },
                                            None => {
                                                let detail =
                                                    forge_send(
                                                        ReqProjectDetail { project: project.to_string() },
                                                    ).await?;
                                                if detail.branch != rev {
                                                    return Err(
                                                        format!(
                                                            "A new thread starts from {}'s default branch, {}, not {}",
                                                            project,
                                                            detail.branch,
                                                            rev
                                                        ),
                                                    );
                                                }
                                                ThreadBase::Main(ThreadBaseMain { project: project.to_string() })
                                            },
                                        }
                                    },
                                    ["thread", thread, "turns", turn] => ThreadBase::Turn(ThreadBaseTurn {
                                        thread: thread.to_string(),
                                        turn: turn.parse::<u64>().map_err(|e| e.to_string())?,
                                    }),
                                    _ => return Err("There's no code here to start a thread from".to_string()),
                                }
                            };
                            return Ok(forge_send(ReqThreadCreate { base: base }).await?.id);
                        }.await;
                        let Some(host) = host.upgrade() else {
                            return;
                        };
                        let id = match created {
                            Ok(id) => id,
                            Err(e) => {
                                if let Some(index) = host_index(&host, &panel) {
                                    host_open_child(
                                        &host,
                                        index,
                                        Rc::new(ErrorPanel::error_new(String::new(), false, &e)),
                                    );
                                }
                                return;
                            },
                        };
                        let thread =
                            forge_open(
                                forge.clone(),
                                host.clone(),
                                true,
                                format!("forge:/thread/{}", id),
                                None,
                            ).await;
                        let Some(index) = host_index(&host, &panel) else {
                            return;
                        };
                        host_open_child(&host, index, thread.clone());
                        let opened = forge.threads.borrow().get(&id).cloned();
                        if opened.is_some_and(
                            |w| host_workspace(&host).is_some_and(|current| Rc::ptr_eq(&current, &w)),
                        ) {
                            if let Some(index) = host_index(&host, &thread) {
                                host_ai_reference(&host, index, &text);
                            }
                        }
                    });
                },
            }
            return;
        }

        async fn forge_open(
            forge: Rc<Forge>,
            host: Rc<Host>,
            dir: bool,
            path: String,
            select: Option<String>,
        ) -> Rc<dyn Panel> {
            #[derive(Serialize, Deserialize, Default)]
            #[serde(deny_unknown_fields)]
            struct ForgeTagsOff {
                tags: BTreeSet<String>,
                untagged: bool,
            }

            const FORGE_TAGS_OFF_KEY: &str = "merman_forge_tags_off";

            fn forge_tags_off() -> ForgeTagsOff {
                let Some(stored) =
                    window().local_storage().unwrap().unwrap().get_item(FORGE_TAGS_OFF_KEY).unwrap() else {
                        return ForgeTagsOff::default();
                    };
                return serde_json::from_str(&stored).unwrap();
            }

            fn forge_error(path: String, e: &str) -> Rc<dyn Panel> {
                return Rc::new(ErrorPanel::error_new(path, true, e));
            }

            fn forge_post(host: &Weak<Host>, panel: &Rc<dyn Panel>, result: PanelResult) {
                let Some(host) = host.upgrade() else {
                    return;
                };
                (host_panel_host(&host).0)(panel.clone(), result);
                return;
            }

            async fn forge_projects(forge: &Rc<Forge>, path: String, select: Option<String>) -> Rc<dyn Panel> {
                let listing = match forge_send(ReqProjectList {}).await {
                    Ok(listing) => listing,
                    Err(e) => return forge_error(path, &e),
                };
                let pick =
                    path
                        .strip_prefix("forge:/pick/")
                        .and_then(|rest| rest.strip_suffix("/projects"))
                        .map(|thread| thread.to_string());
                let off = forge_tags_off();
                let shown = listing.projects.iter().filter(|p| match p.tags.is_empty() {
                    true => !off.untagged,
                    false => p.tags.iter().any(|t| !off.tags.contains(t)),
                }).collect::<Vec<_>>();
                let mut rows = vec![MenuRow {
                    faded: false,
                    icon: Some(Icon::Label),
                    target: Some((true, "forge:/tags".to_string())),
                    text: "Tags".to_string(),
                }];
                let projects = shown.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
                for project in &shown {
                    rows.push(MenuRow {
                        faded: false,
                        icon: match project.public {
                            true => Some(Icon::Public),
                            false => None,
                        },
                        target: match pick {
                            Some(_) => None,
                            None => Some((true, format!("forge:/project/{}", project.name))),
                        },
                        text: project.name.clone(),
                    });
                }
                if forge.logged_in && pick.is_none() {
                    rows.push(MenuRow {
                        faded: false,
                        icon: Some(Icon::Settings),
                        target: Some((true, "forge:/configuration".to_string())),
                        text: "Configuration".to_string(),
                    });
                }
                let toolbar = if !forge.logged_in {
                    vec![(Action::LogIn, Icon::Login, "Log in")]
                } else if pick.is_some() {
                    vec![]
                } else {
                    vec![(Action::ProjectNew, Icon::Add, "New project"), (Action::LogOut, Icon::Logout, "Log out")]
                };
                return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                    act: Rc::new({
                        let forge = forge.clone();
                        move |panel, action, selected| {
                            match action {
                                Action::Enter | Action::Choose if pick.is_some() => {
                                    let Some(project) =
                                        selected
                                            .and_then(|i| i.checked_sub(1))
                                            .and_then(|i| projects.get(i).cloned()) else {
                                            return PanelResult::Unused(action);
                                        };
                                    let thread = pick.clone().unwrap();
                                    let forge = forge.clone();
                                    wasm_bindgen_futures::spawn_local(async move {
                                        let host = forge.host.borrow().clone();
                                        let result = forge_send(ReqThreadAddProject {
                                            id: thread.clone(),
                                            project: project,
                                        }).await;
                                        let Some(host) = host.upgrade() else {
                                            return;
                                        };
                                        match result {
                                            Ok(_) => {
                                                forge.threads.borrow_mut().remove(&thread);
                                                host_workspace_set(&host, None);
                                                let thread_path = format!("forge:/thread/{}", thread);
                                                host_focus_path(&host, &thread_path);
                                                host_changed(&host, thread_path);
                                            },
                                            Err(e) => (host_panel_host(&host).0)(
                                                panel,
                                                PanelResult::Open(forge_error(String::new(), &e)),
                                            ),
                                        }
                                    });
                                    return PanelResult::Used;
                                },
                                Action::LogIn => {
                                    _ = window().location().set_href("/login");
                                    return PanelResult::Used;
                                },
                                Action::LogOut if forge.logged_in && pick.is_none() => {
                                    wasm_bindgen_futures::spawn_local(async {
                                        let init = RequestInit::new();
                                        init.set_method("POST");
                                        _ =
                                            wasm_bindgen_futures::JsFuture::from(
                                                window().fetch_with_str_and_init("/logout", &init),
                                            ).await;
                                        _ = window().location().reload();
                                    });
                                    return PanelResult::Used;
                                },
                                Action::ProjectNew if forge.logged_in && pick.is_none() => {
                                    return PanelResult::Open(
                                        forge_prompt(
                                            &forge,
                                            "New project name",
                                            false,
                                            vec![],
                                            "forge:/projects".to_string(),
                                            move |name| {
                                                return async move {
                                                    forge_send(ReqProjectCreate { name: name }).await?;
                                                    return Ok(());
                                                };
                                            },
                                        ),
                                    );
                                },
                                action => return PanelResult::Unused(action),
                            }
                        }
                    }),
                    detail: vec![],
                    path: path,
                    question: None,
                    rows: rows,
                    select: select,
                    toolbar: toolbar,
                    watch: vec!["forge:".to_string(), "forge:/projects".to_string()],
                });
            }

            fn forge_prompt<
                F: std::future::Future<Output = Result<(), String>> + 'static,
            >(
                forge: &Rc<Forge>,
                title: &str,
                secret: bool,
                suggestions: Vec<String>,
                changed: String,
                run: impl Fn(String) -> F + 'static,
            ) -> Rc<dyn Panel> {
                let forge = forge.clone();
                let run = Rc::new(run);
                return PromptPanel::prompt_new(title, "", secret, suggestions, Rc::new(move |panel, text| {
                    let host = forge.host.borrow().clone();
                    let run = run.clone();
                    let changed = changed.clone();
                    wasm_bindgen_futures::spawn_local(async move {
                        match run(text).await {
                            Ok(()) => {
                                forge_post(&host, &panel, PanelResult::Unused(Action::PanelExit));
                                if let Some(host) = host.upgrade() {
                                    host_changed(&host, changed);
                                }
                            },
                            Err(e) => forge_post(
                                &host,
                                &panel,
                                PanelResult::Replace(forge_error(String::new(), &e)),
                            ),
                        }
                    });
                    return PanelResult::Used;
                }));
            }

            async fn forge_workspace(forge: &Forge, id: &str) -> Result<Rc<HostWorkspace>, String> {
                if let Some(workspace) = forge.threads.borrow().get(id) {
                    return Ok(workspace.clone());
                }
                let client =
                    Client::client_new(&format!("{}{}", THREAD_PATH.trim_end_matches('/'), format!("/{}", id)));
                let start = client.client_send(ReqStart {}).await?;
                let workspace =
                    host_workspace_new(
                        forge.keys.clone(),
                        client,
                        start.dir,
                        start.locks,
                        start.lang_projects,
                        start.plugins,
                        start.plugin_defaults,
                    );
                forge.threads.borrow_mut().insert(id.to_string(), workspace.clone());
                return Ok(workspace);
            }

            async fn forge_thread(
                forge: &Rc<Forge>,
                path: String,
                id: String,
                select: Option<String>,
            ) -> Rc<dyn Panel> {
                let info = match forge_send(ReqThreadInfo { id: id.clone() }).await {
                    Ok(info) => info,
                    Err(e) => return forge_error(path, &e),
                };
                let open = info.thread.state == ThreadState::Open;
                if open {
                    match forge_workspace(forge, &id).await {
                        Ok(workspace) => {
                            if let Some(host) = forge.host.borrow().upgrade() {
                                host_workspace_set(&host, Some(workspace));
                            }
                        },
                        Err(e) => return forge_error(path, &e),
                    }
                }
                let detail = vec![info.thread.title.clone()];
                let mut rows = vec![];
                if open {
                    rows.push(MenuRow {
                        faded: false,
                        icon: Some(Icon::Chat),
                        target: Some((false, format!("{}/ai", path))),
                        text: "AI".to_string(),
                    });
                    rows.push(MenuRow {
                        faded: false,
                        icon: Some(Icon::Folder),
                        target: Some((true, info.dir.clone())),
                        text: "Code".to_string(),
                    });
                }
                rows.push(MenuRow {
                    faded: false,
                    icon: Some(Icon::Code),
                    target: Some((true, format!("{}/diff", path))),
                    text: "Diff".to_string(),
                });
                rows.push(MenuRow {
                    faded: false,
                    icon: Some(Icon::History),
                    target: Some((true, format!("{}/turns", path))),
                    text: "Turns".to_string(),
                });
                rows.push(match &info.thread.parent {
                    Some(parent) => MenuRow {
                        faded: false,
                        icon: Some(Icon::ArrowBack),
                        target: Some((true, format!("forge:/thread/{}/turns/{}", parent.thread, parent.turn))),
                        text: "Parent".to_string(),
                    },
                    None => MenuRow {
                        faded: false,
                        icon: Some(Icon::ArrowBack),
                        target: Some(
                            (
                                true,
                                format!(
                                    "forge:/project/{}",
                                    info.thread.projects.keys().next().cloned().unwrap_or_default()
                                ),
                            ),
                        ),
                        text: "Parent".to_string(),
                    },
                });
                let toolbar = match info.thread.state {
                    ThreadState::Open => vec![
                        (
                            Action::ThreadCheckpoint,
                            Icon::CheckCircle,
                            "Checkpoint: commit the changes so far as a turn",
                        ),
                        (Action::ThreadRename, Icon::Edit, "Rename the thread"),
                        (Action::ThreadAddProject, Icon::Add, "Add a project to the thread"),
                        (Action::Land, Icon::Upload, "Merge the thread into its parent thread, or into main"),
                        (
                            Action::ThreadHalt,
                            Icon::Pause,
                            "Halt: close the turn and put the thread away, keeping its branches",
                        ),
                    ],
                    ThreadState::Halted => vec![
                        (Action::ThreadRename, Icon::Edit, "Rename the thread"),
                        (Action::ThreadHalt, Icon::PlayArrow, "Unhalt: check the thread's branches out again"),
                    ],
                    ThreadState::Merged => vec![(Action::ThreadRename, Icon::Edit, "Rename the thread")],
                };
                let halted = info.thread.state == ThreadState::Halted;
                let title = info.thread.title.clone();
                return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                    act: Rc::new({
                        let forge = forge.clone();
                        let id = id.clone();
                        let path = path.clone();
                        move |panel, action, _| {
                            match action {
                                Action::ThreadCheckpoint => {
                                    let id = id.clone();
                                    return PanelResult::Open(
                                        forge_prompt(
                                            &forge,
                                            "Checkpoint: a note for the turn (optional)",
                                            false,
                                            vec![],
                                            path.clone(),
                                            move |note| {
                                                let id = id.clone();
                                                return async move {
                                                    forge_send(ReqThreadCheckpoint {
                                                        id: id,
                                                        note: note,
                                                    }).await?;
                                                    return Ok(());
                                                };
                                            },
                                        ),
                                    );
                                },
                                Action::ThreadRename => {
                                    let id = id.clone();
                                    let forge2 = forge.clone();
                                    let path = path.clone();
                                    return PanelResult::Open(
                                        PromptPanel::prompt_new(
                                            "Rename the thread",
                                            &title,
                                            false,
                                            vec![],
                                            Rc::new(move |panel, title| {
                                                let host = forge2.host.borrow().clone();
                                                let id = id.clone();
                                                let path = path.clone();
                                                wasm_bindgen_futures::spawn_local(async move {
                                                    match forge_send(ReqThreadRename {
                                                        id: id,
                                                        title: title,
                                                    }).await {
                                                        Ok(_) => {
                                                            forge_post(
                                                                &host,
                                                                &panel,
                                                                PanelResult::Unused(Action::PanelExit),
                                                            );
                                                            if let Some(host) = host.upgrade() {
                                                                host_changed(&host, path);
                                                            }
                                                        },
                                                        Err(e) => forge_post(
                                                            &host,
                                                            &panel,
                                                            PanelResult::Replace(forge_error(String::new(), &e)),
                                                        ),
                                                    }
                                                });
                                                return PanelResult::Used;
                                            }),
                                        ),
                                    );
                                },
                                Action::ThreadAddProject => {
                                    let forge = forge.clone();
                                    let id = id.clone();
                                    wasm_bindgen_futures::spawn_local(async move {
                                        let host = forge.host.borrow().clone();
                                        let pick =
                                            forge_projects(
                                                &forge,
                                                format!("forge:/pick/{}/projects", id),
                                                None,
                                            ).await;
                                        forge_post(&host, &panel, PanelResult::Open(pick));
                                    });
                                    return PanelResult::Used;
                                },
                                Action::ThreadDiff => {
                                    return PanelResult::Jump(PanelResultJump {
                                        location: None,
                                        path: format!("{}/diff", path),
                                    });
                                },
                                Action::ThreadHalt => {
                                    let id = id.clone();
                                    let forge = forge.clone();
                                    wasm_bindgen_futures::spawn_local(async move {
                                        let result = if halted {
                                            forge_send(ReqThreadUnhalt { id: id }).await.map(|_| ())
                                        } else {
                                            forge_send(ReqThreadHalt { id: id }).await.map(|_| ())
                                        };
                                        if let Err(e) = result {
                                            let host = forge.host.borrow().clone();
                                            forge_post(
                                                &host,
                                                &panel,
                                                PanelResult::Open(forge_error(String::new(), &e)),
                                            );
                                        }
                                    });
                                    return PanelResult::Used;
                                },
                                Action::Land => {
                                    let id = id.clone();
                                    let forge = forge.clone();
                                    wasm_bindgen_futures::spawn_local(async move {
                                        let host = forge.host.borrow().clone();
                                        let lines = match forge_send(ReqThreadMerge { id: id.clone() }).await {
                                            Ok(RespThreadMerge::Merged(merged)) => {
                                                let mut lines = vec![match merged.target {
                                                    Some(_) => "Merged into the parent thread.".to_string(),
                                                    None => "Merged into main.".to_string(),
                                                }];
                                                lines.extend(
                                                    merged
                                                        .merged
                                                        .iter()
                                                        .map(|m| format!("{}: {}", m.project, m.commit)),
                                                );
                                                if merged.merged.is_empty() {
                                                    lines =
                                                        vec![
                                                            "Nothing to merge: every branch is at its target.".to_string(),
                                                        ];
                                                }
                                                lines
                                            },
                                            Ok(RespThreadMerge::Busy) => vec![
                                                "Not merged: claude is working or a file is being edited, here or in the parent thread.".to_string(),
                                            ],
                                            Ok(RespThreadMerge::BuildFailed(failed)) => {
                                                let mut lines =
                                                    vec![
                                                        "Not merged: the build of the merged result failed.".to_string(),
                                                    ];
                                                lines.extend(
                                                    failed
                                                        .errors
                                                        .iter()
                                                        .map(|e| format!("{} {}: {}", e.server, e.source, e.message)),
                                                );
                                                lines
                                            },
                                            Ok(RespThreadMerge::Conflicts(conflicts)) => {
                                                let mut lines =
                                                    vec![
                                                        format!(
                                                            "Not merged: merging the target into {} conflicted. Resolve these files, then merge again:",
                                                            conflicts.project
                                                        ),
                                                    ];
                                                lines.extend(conflicts.files);
                                                lines
                                            },
                                            Ok(RespThreadMerge::Raced(raced)) => {
                                                let mut lines =
                                                    vec![
                                                        format!(
                                                            "Stopped: {}'s base branch moved while merging.",
                                                            raced.project
                                                        ),
                                                    ];
                                                lines.extend(
                                                    raced
                                                        .merged
                                                        .iter()
                                                        .map(|m| format!("Merged {}: {}", m.project, m.commit)),
                                                );
                                                lines
                                            },
                                            Err(e) => vec![e],
                                        };
                                        forge_post(
                                            &host,
                                            &panel,
                                            PanelResult::Open(MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                                                act: Rc::new(|_, action, _| PanelResult::Unused(action)),
                                                detail: lines,
                                                path: String::new(),
                                                question: None,
                                                rows: vec![],
                                                select: None,
                                                toolbar: vec![],
                                                watch: vec![],
                                            })),
                                        );
                                    });
                                    return PanelResult::Used;
                                },
                                action => return PanelResult::Unused(action),
                            }
                        }
                    }),
                    detail: detail,
                    path: path.clone(),
                    question: None,
                    rows: rows,
                    select: select,
                    toolbar: toolbar,
                    watch: vec!["forge:".to_string(), path],
                });
            }

            /// Creates a thread and opens its panel from `panel`.
            fn forge_thread_create(forge: &Rc<Forge>, panel: Rc<dyn Panel>, base: ThreadBase) -> PanelResult {
                let forge = forge.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    let host = forge.host.borrow().clone();
                    match forge_send(ReqThreadCreate { base: base }).await {
                        Ok(created) => {
                            let thread =
                                forge_thread(
                                    &forge,
                                    format!("forge:/thread/{}", created.id),
                                    created.id,
                                    None,
                                ).await;
                            forge_post(&host, &panel, PanelResult::Open(thread));
                        },
                        Err(e) => forge_post(&host, &panel, PanelResult::Open(forge_error(String::new(), &e))),
                    }
                });
                return PanelResult::Used;
            }

            async fn forge_thread_diff(
                forge: &Rc<Forge>,
                path: String,
                id: String,
                turn: Option<u64>,
            ) -> Rc<dyn Panel> {
                let diff = match forge_send(ReqThreadDiff {
                    id: id.clone(),
                    turn: turn,
                }).await {
                    Ok(diff) => diff,
                    Err(e) => return forge_error(path, &e),
                };
                let mut detail = vec![];
                for project in diff.projects {
                    if project.text.trim().is_empty() {
                        continue;
                    }
                    detail.push(format!("{}\n{}", project.project, project.text));
                }
                let watch = vec!["forge:".to_string(), format!("forge:/thread/{}", id)];
                return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                    act: Rc::new(|_, action, _| PanelResult::Unused(action)),
                    detail: detail,
                    path: path,
                    question: None,
                    rows: vec![],
                    select: None,
                    toolbar: vec![],
                    watch: watch,
                });
            }

            fn forge_thread_row(thread: &ThreadInfo) -> MenuRow {
                return MenuRow {
                    faded: thread.working.is_some() || thread.blocked,
                    icon: Some(if thread.working.is_some() {
                        Icon::Autorenew
                    } else {
                        match thread.state {
                            ThreadState::Open | ThreadState::Halted => Icon::Blank,
                            ThreadState::Merged => Icon::Done,
                        }
                    }),
                    target: Some((true, format!("forge:/thread/{}", thread.id))),
                    text: thread.title.clone(),
                };
            }

            if path.starts_with('/') {
                let Some(workspace) = host_workspace(&host) else {
                    return forge_error(path, "Open a thread first");
                };
                if dir {
                    return host_list(&host, &workspace, path, select).await;
                }
                return host_open(&host, &workspace, path, select).await;
            }
            let Some(rest) = path.strip_prefix("forge:/") else {
                return forge_error(path, "Not a forge path");
            };
            let parts = rest.split('/').collect::<Vec<_>>();
            match parts.as_slice() {
                [""] | ["projects"] => return forge_projects(&forge, "forge:/projects".to_string(), select).await,
                ["pick", thread, "projects"] => return forge_projects(
                    &forge,
                    format!("forge:/pick/{}/projects", thread),
                    select,
                ).await,
                ["configuration"] => return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                    act: Rc::new(|_, action, _| PanelResult::Unused(action)),
                    detail: vec![],
                    path: path,
                    question: None,
                    rows: vec![MenuRow {
                        faded: false,
                        icon: Some(Icon::Extension),
                        target: Some((true, "forge:/configuration/plugins".to_string())),
                        text: "Plugins".to_string(),
                    }, MenuRow {
                        faded: false,
                        icon: Some(Icon::Code),
                        target: Some((true, "forge:/configuration/github".to_string())),
                        text: "GitHub".to_string(),
                    }, MenuRow {
                        faded: false,
                        icon: Some(Icon::Visibility),
                        target: Some((true, "forge:/configuration/projects".to_string())),
                        text: "Projects".to_string(),
                    }],
                    select: select,
                    toolbar: vec![],
                    watch: vec![],
                }),
                ["configuration", "plugins"] => {
                    let listing = match forge_send(ReqPluginList {}).await {
                        Ok(listing) => listing,
                        Err(e) => return forge_error(path, &e),
                    };
                    let rows = listing.plugins.iter().map(lang_plugin_row).collect();
                    let plugins = listing.plugins;
                    return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                        act: Rc::new({
                            let forge = forge.clone();
                            move |panel, action, selected| {
                                let Some(plugin) = selected.and_then(|i| plugins.get(i).cloned()) else {
                                    return PanelResult::Unused(action);
                                };
                                let host = forge.host.borrow().clone();
                                match action {
                                    Action::Enter | Action::Choose | Action::PluginToggle => {
                                        wasm_bindgen_futures::spawn_local(async move {
                                            let result = forge_send(ReqPluginSet {
                                                enabled: !plugin.enabled.base,
                                                id: plugin.id,
                                            }).await;
                                            if let Err(e) = result {
                                                forge_post(
                                                    &host,
                                                    &panel,
                                                    PanelResult::Open(forge_error(String::new(), &e)),
                                                );
                                            }
                                        });
                                        return PanelResult::Used;
                                    },
                                    action => return PanelResult::Unused(action),
                                }
                            }
                        }),
                        detail: vec![],
                        path: path,
                        question: None,
                        rows: rows,
                        select: select,
                        toolbar: vec![
                            (
                                Action::PluginToggle,
                                Icon::VisibilityOff,
                                "Enable or disable the selected plugin for projects that don't set it themselves",
                            ),
                        ],
                        watch: vec!["forge:".to_string(), "forge:/configuration/plugins".to_string()],
                    });
                },
                ["configuration", "github"] => {
                    let info = match forge_send(ReqGithubInfo {}).await {
                        Ok(info) => info,
                        Err(e) => return forge_error(path, &e),
                    };
                    let repos = info.repos.iter().map(|r| (r.full_name.clone(), r.imported)).collect::<Vec<_>>();
                    let rows = info.repos.iter().map(|r| MenuRow {
                        faded: false,
                        icon: Some(if r.imported {
                            Icon::Done
                        } else {
                            Icon::Folder
                        }),
                        target: None,
                        text: r.full_name.clone(),
                    }).collect();
                    return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                        act: Rc::new({
                            let forge = forge.clone();
                            move |panel, action, selected| {
                                match action {
                                    Action::Enter | Action::Choose => {
                                        let Some((repo, imported)) =
                                            selected.and_then(|i| repos.get(i).cloned()) else {
                                                return PanelResult::Unused(action);
                                            };
                                        if imported {
                                            return PanelResult::Used;
                                        }
                                        let host = forge.host.borrow().clone();
                                        wasm_bindgen_futures::spawn_local(async move {
                                            if let Err(e) = forge_send(ReqGithubImport { repo: repo }).await {
                                                forge_post(
                                                    &host,
                                                    &panel,
                                                    PanelResult::Open(forge_error(String::new(), &e)),
                                                );
                                            }
                                        });
                                        return PanelResult::Used;
                                    },
                                    Action::GithubTokenSet => return PanelResult::Open(
                                        forge_prompt(
                                            &forge,
                                            "GitHub token",
                                            true,
                                            vec![],
                                            "forge:/configuration/github".to_string(),
                                            |token| async move {
                                                forge_send(ReqGithubTokenSet { token: Some(token) }).await?;
                                                return Ok(());
                                            },
                                        ),
                                    ),
                                    Action::GithubTokenClear => {
                                        let host = forge.host.borrow().clone();
                                        wasm_bindgen_futures::spawn_local(async move {
                                            if let Err(e) = forge_send(ReqGithubTokenSet { token: None }).await {
                                                forge_post(
                                                    &host,
                                                    &panel,
                                                    PanelResult::Open(forge_error(String::new(), &e)),
                                                );
                                            }
                                        });
                                        return PanelResult::Used;
                                    },
                                    Action::GithubImport => return PanelResult::Open(
                                        forge_prompt(
                                            &forge,
                                            "Repository to import (owner/name)",
                                            false,
                                            vec![],
                                            "forge:/projects".to_string(),
                                            |repo| async move {
                                                forge_send(ReqGithubImport { repo: repo }).await?;
                                                return Ok(());
                                            },
                                        ),
                                    ),
                                    action => return PanelResult::Unused(action),
                                }
                            }
                        }),
                        detail: vec![],
                        path: path,
                        question: None,
                        rows: rows,
                        select: select,
                        toolbar: vec![
                            (Action::GithubTokenSet, Icon::Key, "Set the github token"),
                            (Action::GithubTokenClear, Icon::Delete, "Clear the github token"),
                            (Action::GithubImport, Icon::CloudDownload, "Import a repository by name"),
                        ],
                        watch: vec!["forge:".to_string(), "forge:/configuration/github".to_string()],
                    });
                },
                ["configuration", "projects"] => {
                    let listing = match forge_send(ReqProjectAll {}).await {
                        Ok(listing) => listing,
                        Err(e) => return forge_error(path, &e),
                    };
                    let projects =
                        listing.projects.iter().map(|p| (p.name.clone(), p.hidden)).collect::<Vec<_>>();
                    let rows = listing.projects.iter().map(|p| {
                        return MenuRow {
                            faded: false,
                            icon: Some(if p.hidden {
                                Icon::VisibilityOff
                            } else {
                                Icon::Visibility
                            }),
                            target: None,
                            text: p.name.clone(),
                        };
                    }).collect();
                    return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                        act: Rc::new({
                            let forge = forge.clone();
                            move |panel, action, selected| {
                                match action {
                                    Action::Enter | Action::Choose | Action::ProjectHiddenToggle => {
                                        let Some((name, hidden)) =
                                            selected.and_then(|i| projects.get(i).cloned()) else {
                                                return PanelResult::Unused(action);
                                            };
                                        let host = forge.host.borrow().clone();
                                        wasm_bindgen_futures::spawn_local(async move {
                                            let result = forge_send(ReqProjectHidden {
                                                hidden: !hidden,
                                                name: name,
                                            }).await;
                                            if let Err(e) = result {
                                                forge_post(
                                                    &host,
                                                    &panel,
                                                    PanelResult::Open(forge_error(String::new(), &e)),
                                                );
                                            }
                                        });
                                        return PanelResult::Used;
                                    },
                                    action => return PanelResult::Unused(action),
                                }
                            }
                        }),
                        detail: vec![],
                        path: path,
                        question: None,
                        rows: rows,
                        select: select,
                        toolbar: vec![
                            (Action::ProjectHiddenToggle, Icon::VisibilityOff, "Hide or show the selected project"),
                        ],
                        watch: vec!["forge:".to_string(), "forge:/configuration/projects".to_string()],
                    });
                },
                ["tags"] => {
                    let listing = match forge_send(ReqTagList {}).await {
                        Ok(listing) => listing,
                        Err(e) => return forge_error(path, &e),
                    };

                    fn forge_tags_rows(tags: &[String], off: &ForgeTagsOff) -> Vec<MenuRow> {
                        fn forge_tags_check(on: bool) -> Option<Icon> {
                            return Some(if on {
                                Icon::CheckBox
                            } else {
                                Icon::CheckBoxOutlineBlank
                            });
                        }

                        let mut rows = vec![MenuRow {
                            faded: false,
                            icon: Some(Icon::DoneAll),
                            target: None,
                            text: "All on".to_string(),
                        }, MenuRow {
                            faded: false,
                            icon: Some(Icon::RemoveDone),
                            target: None,
                            text: "All off".to_string(),
                        }, MenuRow {
                            faded: false,
                            icon: forge_tags_check(!off.untagged),
                            target: None,
                            text: "Untagged".to_string(),
                        }];
                        rows.extend(tags.iter().map(|tag| MenuRow {
                            faded: false,
                            icon: forge_tags_check(!off.tags.contains(tag)),
                            target: None,
                            text: tag.clone(),
                        }));
                        return rows;
                    }

                    let tags = listing.tags;
                    let rows = forge_tags_rows(&tags, &forge_tags_off());
                    let menu_slot = Rc::new(RefCell::new(Weak::<MenuPanel>::new()));
                    let menu = MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                        act: Rc::new({
                            let forge = forge.clone();
                            let menu_slot = menu_slot.clone();
                            move |_, action, selected| {
                                if action != Action::Enter && action != Action::Choose {
                                    return PanelResult::Unused(action);
                                }
                                let Some(index) = selected else {
                                    return PanelResult::Unused(action);
                                };
                                let mut off = forge_tags_off();
                                match index {
                                    0 => off = ForgeTagsOff::default(),
                                    1 => off = ForgeTagsOff {
                                        tags: tags.iter().cloned().collect(),
                                        untagged: true,
                                    },
                                    2 => off.untagged = !off.untagged,
                                    index => {
                                        let tag = &tags[index - 3];
                                        if !off.tags.remove(tag) {
                                            off.tags.insert(tag.clone());
                                        }
                                    },
                                }
                                window()
                                    .local_storage()
                                    .unwrap()
                                    .unwrap()
                                    .set_item(FORGE_TAGS_OFF_KEY, &serde_json::to_string(&off).unwrap())
                                    .unwrap();
                                menu_slot.borrow().upgrade().unwrap().menu_rows_set(forge_tags_rows(&tags, &off));
                                let host = forge.host.borrow().upgrade();
                                if let Some(host) = host {
                                    host_changed(&host, "forge:/projects".to_string());
                                }
                                return PanelResult::Used;
                            }
                        }),
                        detail: vec![],
                        path: path,
                        question: None,
                        rows: rows,
                        select: select,
                        toolbar: vec![],
                        watch: vec!["forge:".to_string(), "forge:/tags".to_string()],
                    });
                    *menu_slot.borrow_mut() = Rc::downgrade(&menu);
                    return menu;
                },
                ["project", project, "settings", "tags"] => {
                    let project = project.to_string();
                    let listing = match forge_send(ReqProjectDetail { project: project.clone() }).await {
                        Ok(listing) => listing,
                        Err(e) => return forge_error(path, &e),
                    };
                    let tags = listing.tags;
                    let suggestions = if forge.logged_in {
                        match forge_send(ReqTagList {}).await {
                            Ok(all) => all.tags.into_iter().filter(|t| !tags.contains(t)).collect::<Vec<_>>(),
                            Err(e) => return forge_error(path, &e),
                        }
                    } else {
                        vec![]
                    };
                    let rows = tags.iter().map(|tag| MenuRow {
                        faded: false,
                        icon: Some(Icon::Label),
                        target: None,
                        text: tag.clone(),
                    }).collect();
                    let toolbar = if forge.logged_in {
                        vec![
                            (Action::ProjectTagAdd, Icon::NewLabel, "Add a tag to the project"),
                            (Action::ProjectTagRemove, Icon::Delete, "Remove the selected tag from the project"),
                        ]
                    } else {
                        vec![]
                    };
                    let changed = path.clone();
                    return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                        act: Rc::new({
                            let forge = forge.clone();
                            let changed = changed.clone();
                            move |panel, action, selected| {
                                match action {
                                    Action::ProjectTagAdd if forge.logged_in => {
                                        let project = project.clone();
                                        return PanelResult::Open(
                                            forge_prompt(
                                                &forge,
                                                "Tag to add",
                                                false,
                                                suggestions.clone(),
                                                changed.clone(),
                                                move |tag| {
                                                    let project = project.clone();
                                                    return async move {
                                                        forge_send(ReqProjectTagAdd {
                                                            project: project,
                                                            tag: tag.trim().to_string(),
                                                        }).await?;
                                                        return Ok(());
                                                    };
                                                },
                                            ),
                                        );
                                    },
                                    Action::ProjectTagRemove if forge.logged_in => {
                                        let Some(tag) = selected.and_then(|i| tags.get(i)).cloned() else {
                                            return PanelResult::Open(
                                                forge_error(String::new(), "Select a tag to remove"),
                                            );
                                        };
                                        let host = forge.host.borrow().clone();
                                        let project = project.clone();
                                        wasm_bindgen_futures::spawn_local(async move {
                                            let result = forge_send(ReqProjectTagRemove {
                                                project: project,
                                                tag: tag,
                                            }).await;
                                            if let Err(e) = result {
                                                forge_post(
                                                    &host,
                                                    &panel,
                                                    PanelResult::Open(forge_error(String::new(), &e)),
                                                );
                                            }
                                        });
                                        return PanelResult::Used;
                                    },
                                    action => return PanelResult::Unused(action),
                                }
                            }
                        }),
                        detail: vec![],
                        path: path,
                        question: None,
                        rows: rows,
                        select: select,
                        toolbar: toolbar,
                        watch: vec!["forge:".to_string(), changed],
                    });
                },
                ["project", project] => return {
                    let forge: &Rc<Forge> = &forge;
                    let path: String = path.clone();
                    let project: String = project.to_string();
                    let select: Option<String> = select;
                    let inlined: Rc<dyn Panel> = async {
                        let detail = match forge_send(ReqProjectDetail { project: project.clone() }).await {
                            Ok(detail) => detail,
                            Err(e) => return forge_error(path, &e),
                        };
                        let mut rows = vec![MenuRow {
                            faded: false,
                            icon: Some(Icon::Folder),
                            target: Some((true, format!("{}/code/{}", path, forge_rev_encode(&detail.branch)))),
                            text: "Code".to_string(),
                        }];
                        let watch = vec!["forge:".to_string(), "forge:/projects".to_string()];
                        if forge.logged_in {
                            rows.push(MenuRow {
                                faded: false,
                                icon: Some(Icon::Chat),
                                target: Some((true, format!("{}/threads", path))),
                                text: "Threads".to_string(),
                            });
                            rows.push(MenuRow {
                                faded: false,
                                icon: Some(Icon::History),
                                target: Some((true, format!("{}/history", path))),
                                text: "History".to_string(),
                            });
                        }
                        rows.push(MenuRow {
                            faded: false,
                            icon: Some(Icon::Settings),
                            target: Some((true, format!("{}/settings", path))),
                            text: "Settings".to_string(),
                        });
                        let remote = detail.remote;
                        let toolbar = match (&remote, forge.logged_in) {
                            (Some(_), true) => vec![
                                (Action::ProjectPush, Icon::CloudUpload, "Push the default branch to github"),
                            ],
                            _ => vec![],
                        };
                        let branch = detail.branch;
                        return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                            act: Rc::new({
                                let forge = forge.clone();
                                move |panel, action, _| {
                                    if action != Action::ProjectPush {
                                        return PanelResult::Unused(action);
                                    }
                                    let Some(remote) = remote.clone() else {
                                        return PanelResult::Unused(action);
                                    };
                                    let forge = forge.clone();
                                    let project = project.clone();
                                    let branch = branch.clone();
                                    wasm_bindgen_futures::spawn_local(async move {
                                        let host = forge.host.borrow().clone();
                                        let result = forge_send(ReqProjectPush { project: project }).await;
                                        let shown = match result {
                                            Ok(_) => MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                                                act: Rc::new(|_, action, _| PanelResult::Unused(action)),
                                                detail: vec![format!("Pushed {} to github.com/{}", branch, remote)],
                                                path: String::new(),
                                                question: None,
                                                rows: vec![],
                                                select: None,
                                                toolbar: vec![],
                                                watch: vec![],
                                            }),
                                            Err(e) => forge_error(String::new(), &e),
                                        };
                                        forge_post(&host, &panel, PanelResult::Open(shown));
                                    });
                                    return PanelResult::Used;
                                }
                            }),
                            detail: vec![],
                            path: path,
                            question: None,
                            rows: rows,
                            select: select,
                            toolbar: toolbar,
                            watch: watch,
                        });
                    }.await;
                    inlined
                },
                ["project", project, "threads"] => return {
                    let forge: &Rc<Forge> = &forge;
                    let path: String = path.clone();
                    let project: String = project.to_string();
                    let select: Option<String> = select;
                    let inlined: Rc<dyn Panel> = async {
                        let listing = match forge_send(ReqThreadList { project: project.clone() }).await {
                            Ok(listing) => listing,
                            Err(e) => return forge_error(path, &e),
                        };
                        let rows =
                            listing
                                .threads
                                .iter()
                                .filter(|t| t.state != ThreadState::Merged)
                                .map(forge_thread_row)
                                .collect();
                        let watch = vec!["forge:".to_string(), path.clone()];
                        return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                            act: Rc::new({
                                let forge = forge.clone();
                                move |panel, action, _| {
                                    if action != Action::ThreadNew {
                                        return PanelResult::Unused(action);
                                    }
                                    return forge_thread_create(
                                        &forge,
                                        panel,
                                        ThreadBase::Main(ThreadBaseMain { project: project.clone() }),
                                    );
                                }
                            }),
                            detail: vec![],
                            path: path,
                            question: None,
                            rows: rows,
                            select: select,
                            toolbar: vec![(Action::ThreadNew, Icon::Add, "New thread from the default branch")],
                            watch: watch,
                        });
                    }.await;
                    inlined
                },
                ["project", project, "history"] => return {
                    let forge: &Rc<Forge> = &forge;
                    let path: String = path.clone();
                    let project: String = project.to_string();
                    let select: Option<String> = select;
                    let inlined: Rc<dyn Panel> = async {
                        let listing = match forge_send(ReqThreadList { project: project.clone() }).await {
                            Ok(listing) => listing,
                            Err(e) => return forge_error(path, &e),
                        };
                        let rows =
                            listing
                                .threads
                                .iter()
                                .filter(|t| t.state == ThreadState::Merged)
                                .map(forge_thread_row)
                                .collect();
                        return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                            act: Rc::new(|_, action, _| PanelResult::Unused(action)),
                            detail: vec![],
                            path: path,
                            question: None,
                            rows: rows,
                            select: select,
                            toolbar: vec![],
                            watch: vec!["forge:".to_string(), format!("forge:/project/{}/threads", project)],
                        });
                    }.await;
                    inlined
                },
                ["project", project, "settings"] => {
                    let detail = match forge_send(ReqProjectDetail { project: project.to_string() }).await {
                        Ok(detail) => detail,
                        Err(e) => return forge_error(path, &e),
                    };
                    let tags = format!("{}/tags", path);
                    let plugins = format!("{}/plugins", path);
                    let name = project.to_string();
                    let public = detail.public;
                    return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                        act: Rc::new({
                            let forge = forge.clone();
                            move |panel, action, selected| {
                                let toggle = match action {
                                    Action::VisibilityToggle => true,
                                    Action::Enter | Action::Choose => selected == Some(1),
                                    _ => false,
                                };
                                if !toggle || !forge.logged_in {
                                    return PanelResult::Unused(action);
                                }
                                let name = name.clone();
                                if public {
                                    let host = forge.host.borrow().clone();
                                    wasm_bindgen_futures::spawn_local(async move {
                                        let result = forge_send(ReqProjectVisibility {
                                            name: name,
                                            public: false,
                                        }).await;
                                        if let Err(e) = result {
                                            forge_post(
                                                &host,
                                                &panel,
                                                PanelResult::Open(forge_error(String::new(), &e)),
                                            );
                                        }
                                    });
                                    return PanelResult::Used;
                                }
                                return PanelResult::Open({
                                    let forge: &Rc<Forge> = &forge;
                                    let name: String = name;
                                    (|| -> Rc<dyn Panel> {
                                        let question = format!("Make {} public?", name);
                                        return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                                            act: Rc::new({
                                                let forge = forge.clone();
                                                move |panel, action, selected| {
                                                    if action != Action::Enter && action != Action::Choose {
                                                        return PanelResult::Unused(action);
                                                    }
                                                    if selected != Some(1) {
                                                        return PanelResult::Unused(Action::PanelExit);
                                                    }
                                                    let host = forge.host.borrow().clone();
                                                    let name = name.clone();
                                                    wasm_bindgen_futures::spawn_local(async move {
                                                        match forge_send(ReqProjectVisibility {
                                                            name: name,
                                                            public: true,
                                                        }).await {
                                                            Ok(_) => forge_post(
                                                                &host,
                                                                &panel,
                                                                PanelResult::Unused(Action::PanelExit),
                                                            ),
                                                            Err(e) => forge_post(
                                                                &host,
                                                                &panel,
                                                                PanelResult::Replace(forge_error(String::new(), &e)),
                                                            ),
                                                        }
                                                    });
                                                    return PanelResult::Used;
                                                }
                                            }),
                                            detail: vec![],
                                            path: String::new(),
                                            question: Some(question),
                                            rows: vec![MenuRow {
                                                faded: false,
                                                icon: None,
                                                target: None,
                                                text: "Keep it private".to_string(),
                                            }, MenuRow {
                                                faded: false,
                                                icon: Some(Icon::Public),
                                                target: None,
                                                text: "Make it public".to_string(),
                                            }],
                                            select: None,
                                            toolbar: vec![],
                                            watch: vec![],
                                        });
                                    })()
                                });
                            }
                        }),
                        detail: vec![],
                        path: path.clone(),
                        question: None,
                        rows: vec![MenuRow {
                            faded: false,
                            icon: Some(Icon::Label),
                            target: Some((true, tags.clone())),
                            text: "Tags".to_string(),
                        }, MenuRow {
                            faded: false,
                            icon: match public {
                                true => Some(Icon::Public),
                                false => None,
                            },
                            target: None,
                            text: if public {
                                "Public".to_string()
                            } else {
                                "Private".to_string()
                            },
                        }].into_iter().chain(forge.logged_in.then(|| MenuRow {
                            faded: false,
                            icon: Some(Icon::Extension),
                            target: Some((true, plugins.clone())),
                            text: "Plugins".to_string(),
                        })).collect(),
                        select: select,
                        toolbar: if forge.logged_in {
                            vec![(Action::VisibilityToggle, Icon::Visibility, "Make the project public or private")]
                        } else {
                            vec![]
                        },
                        watch: vec!["forge:".to_string(), path, tags],
                    });
                },
                ["project", project, "settings", "plugins"] => {
                    let listing = match forge_send(ReqProjectPluginList { project: project.to_string() }).await {
                        Ok(listing) => listing,
                        Err(e) => return forge_error(path, &e),
                    };
                    let rows = listing.plugins.iter().map(|p| {
                        let state = |enabled: bool| match enabled {
                            true => "enabled",
                            false => "disabled",
                        };
                        let text = match p.project {
                            Some(enabled) => format!(
                                "{}: {} here, {} by default",
                                &p.plugin.name,
                                state(enabled),
                                state(p.plugin.enabled.base)
                            ),
                            None => format!("{}: {} by default", &p.plugin.name, state(p.plugin.enabled.base)),
                        };
                        return MenuRow {
                            faded: !p.project.unwrap_or(p.plugin.enabled.base),
                            icon: None,
                            target: None,
                            text: text,
                        };
                    }).collect();
                    let plugins = listing.plugins;
                    let name = project.to_string();
                    return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                        act: Rc::new({
                            let forge = forge.clone();
                            move |panel, action, selected| {
                                let Some(plugin) = selected.and_then(|i| plugins.get(i).cloned()) else {
                                    return PanelResult::Unused(action);
                                };
                                match action {
                                    Action::Enter | Action::Choose | Action::PluginToggle => {
                                        let host = forge.host.borrow().clone();
                                        let name = name.clone();
                                        wasm_bindgen_futures::spawn_local(async move {
                                            let result = forge_send(ReqProjectPluginSet {
                                                enabled: match plugin.project {
                                                    None => Some(true),
                                                    Some(true) => Some(false),
                                                    Some(false) => None,
                                                },
                                                id: plugin.plugin.id,
                                                project: name,
                                            }).await;
                                            if let Err(e) = result {
                                                forge_post(
                                                    &host,
                                                    &panel,
                                                    PanelResult::Open(forge_error(String::new(), &e)),
                                                );
                                            }
                                        });
                                        return PanelResult::Used;
                                    },
                                    action => return PanelResult::Unused(action),
                                }
                            }
                        }),
                        detail: vec![],
                        path: path.clone(),
                        question: None,
                        rows: rows,
                        select: select,
                        toolbar: vec![
                            (
                                Action::PluginToggle,
                                Icon::VisibilityOff,
                                "Switch the selected plugin between enabled here, disabled here and the default",
                            ),
                        ],
                        watch: vec!["forge:".to_string(), "forge:/configuration/plugins".to_string(), path],
                    });
                },
                ["project", project, "code", rev, inner @ ..] => {
                    let rev = forge_rev_decode(rev);
                    if dir {
                        return {
                            let project: String = project.to_string();
                            let rev: String = rev;
                            let path: String = path.clone();
                            let dir: String = inner.join("/");
                            let select: Option<String> = select;
                            let host: &Host = &host;
                            let inlined: Rc<dyn Panel> = async {
                                let listing = match forge_send(ReqTreeList {
                                    dir: dir,
                                    project: project,
                                    rev: rev,
                                }).await {
                                    Ok(listing) => listing,
                                    Err(e) => return forge_error(path, &e),
                                };
                                let select = select.or_else(|| host.selections.borrow().get(&path).cloned());
                                return FilesystemPanel::filesystem_new(host.keys.clone(), RespList {
                                    entries: listing.entries.into_iter().map(|e| ListEntry {
                                        path: format!("{}/{}", path, e.name),
                                        dir: e.dir,
                                        name: e.name,
                                    }).collect(),
                                    dir: path,
                                    location: None,
                                    parent: None,
                                }, select, None, None);
                            }.await;
                            inlined
                        };
                    }
                    let file = inner.join("/");
                    match forge_send(ReqBlobRead {
                        path: file,
                        project: project.to_string(),
                        rev: rev,
                    }).await {
                        Ok(blob) => {
                            let panel = host_code(&host, path.clone(), &blob.syntax, &blob.source, select, None);
                            if let Some(errors) = blob.errors {
                                panel.panel_lang_errors(&path, &errors);
                            }
                            return panel;
                        },
                        Err(e) => return Rc::new(ErrorPanel::error_new(path, false, &e)),
                    }
                },
                ["thread", id] => return forge_thread(&forge, path.clone(), id.to_string(), select).await,
                ["thread", id, "ai"] => {
                    return match forge_workspace(&forge, id).await {
                        Ok(workspace) => {
                            host_workspace_set(&host, Some(workspace.clone()));
                            workspace.ai.clone()
                        },
                        Err(e) => forge_error(path, &e),
                    };
                },
                ["thread", id, "diff"] => return forge_thread_diff(&forge, path.clone(), id.to_string(), None).await,
                ["thread", id, "turns"] => {
                    let path = path.clone();
                    let id = id.to_string();
                    let info = match forge_send(ReqThreadInfo { id: id.clone() }).await {
                        Ok(info) => info,
                        Err(e) => return forge_error(path, &e),
                    };
                    let mut rows = vec![MenuRow {
                        faded: false,
                        icon: Some(Icon::ArrowBack),
                        target: Some((true, format!("{}/0", path))),
                        text: "Start".to_string(),
                    }];
                    for turn in &info.thread.turns {
                        rows.push(MenuRow {
                            faded: false,
                            icon: Some(match turn.kind {
                                TurnKind::Ai => Icon::Chat,
                                TurnKind::Manual => Icon::Edit,
                                TurnKind::Merge => Icon::Upload,
                            }),
                            target: Some((true, format!("{}/{}", path, turn.number))),
                            text: match turn.messages.first() {
                                Some(m) => m.text.lines().next().unwrap_or_default().to_string(),
                                None => match turn.kind {
                                    TurnKind::Ai => "AI".to_string(),
                                    TurnKind::Manual => "Manual".to_string(),
                                    TurnKind::Merge => "Merge".to_string(),
                                },
                            },
                        });
                    }
                    let select =
                        select.or_else(|| info.thread.turns.last().map(|t| format!("{}/{}", path, t.number)));
                    let watch = vec!["forge:".to_string(), format!("forge:/thread/{}", id)];
                    return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                        act: Rc::new({
                            let forge = forge.clone();
                            move |panel, action, selected| {
                                if action != Action::ThreadNew {
                                    return PanelResult::Unused(action);
                                }
                                let Some(turn) = selected else {
                                    return PanelResult::Open(
                                        forge_error(String::new(), "Select a turn to start the thread from"),
                                    );
                                };
                                return forge_thread_create(&forge, panel, ThreadBase::Turn(ThreadBaseTurn {
                                    thread: id.clone(),
                                    turn: turn as u64,
                                }));
                            }
                        }),
                        detail: vec![],
                        path: path.clone(),
                        question: None,
                        rows: rows,
                        select: select,
                        toolbar: vec![(Action::ThreadNew, Icon::Add, "New thread from the selected turn")],
                        watch: watch,
                    });
                },
                ["thread", id, "turns", turn] => {
                    let Ok(turn) = turn.parse::<u64>() else {
                        return forge_error(path, "Not a turn");
                    };
                    let path = path.clone();
                    let id = id.to_string();
                    let info = match forge_send(ReqThreadInfo { id: id.clone() }).await {
                        Ok(info) => info,
                        Err(e) => return forge_error(path, &e),
                    };
                    let mut detail = vec![];
                    let mut projects = vec![];
                    let mut errors = vec![];
                    if turn == 0 {
                        for name in info.thread.projects.keys() {
                            projects.push(name.clone());
                        }
                    } else {
                        let Some(at) = info.thread.turns.get(turn as usize - 1) else {
                            return forge_error(path, "There's no such turn");
                        };
                        for message in &at.messages {
                            detail.push(message.text.clone());
                        }
                        if let Some(build) = &at.build {
                            detail.push(if build.passed {
                                "Build passed".to_string()
                            } else {
                                "Build failed".to_string()
                            });
                            errors = build.errors.clone();
                        }
                        for (name, project) in &info.thread.projects {
                            if project.added_turn > turn {
                                continue;
                            }
                            projects.push(name.clone());
                        }
                    }
                    let mut rows = vec![];
                    if turn > 0 {
                        rows.push(MenuRow {
                            faded: false,
                            icon: Some(Icon::Code),
                            target: Some((true, format!("{}/diff", path))),
                            text: "Diff".to_string(),
                        });
                    }
                    rows.extend(projects.iter().map(|name| MenuRow {
                        faded: false,
                        icon: Some(Icon::Folder),
                        target: Some(
                            (
                                true,
                                format!(
                                    "forge:/project/{}/code/{}",
                                    name,
                                    forge_rev_encode(&format!("thread:{}:{}", id, turn))
                                ),
                            ),
                        ),
                        text: name.clone(),
                    }));
                    let errors_start = rows.len();
                    rows.extend(errors.iter().map(|error| MenuRow {
                        faded: false,
                        icon: Some(Icon::Error),
                        target: None,
                        text: format!("{} {}: {}", error.server, error.source, error.message),
                    }));
                    let watch = vec!["forge:".to_string(), format!("forge:/thread/{}", id)];
                    return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                        act: Rc::new({
                            let forge = forge.clone();
                            let path = path.clone();
                            move |panel, action, selected| {
                                match action {
                                    Action::ThreadDiff if turn > 0 => {
                                        return PanelResult::Jump(PanelResultJump {
                                            location: None,
                                            path: format!("{}/diff", path),
                                        });
                                    },
                                    Action::ThreadNew => {
                                        return forge_thread_create(&forge, panel, ThreadBase::Turn(ThreadBaseTurn {
                                            thread: id.clone(),
                                            turn: turn,
                                        }));
                                    },
                                    Action::AiOpenReference | Action::AiReferenceAppend => {
                                        let Some(error) =
                                            selected
                                                .and_then(|i| i.checked_sub(errors_start))
                                                .and_then(|i| errors.get(i)) else {
                                                return PanelResult::Unused(action);
                                            };
                                        let Some(host) = forge.host.borrow().upgrade() else {
                                            return PanelResult::Used;
                                        };
                                        forge_reference(&forge, &host, panel, match action {
                                            Action::AiOpenReference => HostReferenceTarget::ThreadNew,
                                            _ => HostReferenceTarget::Thread,
                                        }, PanelReference {
                                            location: Some(error.source.clone()),
                                            quote: Some(error.message.clone()),
                                        });
                                        return PanelResult::Used;
                                    },
                                    action => return PanelResult::Unused(action),
                                }
                            }
                        }),
                        detail: detail,
                        path: path.clone(),
                        question: None,
                        rows: rows,
                        select: select,
                        toolbar: vec![(Action::ThreadNew, Icon::Add, "New thread from this turn")],
                        watch: watch,
                    });
                },
                ["thread", id, "turns", turn, "diff"] => {
                    let Ok(turn) = turn.parse::<u64>() else {
                        return forge_error(path, "Not a turn");
                    };
                    return forge_thread_diff(&forge, path.clone(), id.to_string(), Some(turn)).await;
                },
                _ => return forge_error(path, "Not a forge path"),
            }
        }

        let start = match forge_send(ReqForgeStart {}).await {
            Ok(start) => start,
            Err(e) => {
                set_root(vec![presentation_page_error(PresentationPageError { text: e }).root]);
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
                set_root(vec![presentation_page_error(PresentationPageError { text: e }).root]);
                return;
            },
        };
        panel_theme_apply(
            &gloo_utils::document().document_element().unwrap().dyn_into::<web_sys::HtmlElement>().unwrap(),
            &theme,
            false,
        );
        let forge = Rc::new(Forge {
            host: RefCell::new(Weak::new()),
            keys: keys.clone(),
            logged_in: start.logged_in,
            reconnect: RefCell::new(None),
            socket: RefCell::new(None),
            threads: RefCell::new(HashMap::new()),
        });
        let open: HostOpen = Rc::new({
            let forge = forge.clone();
            move |host, dir, path, select| {
                return Box::pin(forge_open(forge.clone(), host.clone(), dir, path, select));
            }
        });
        let reference: HostReference = Rc::new({
            let forge = forge.clone();
            move |host, panel, target, reference| forge_reference(&forge, host, panel, target, reference)
        });
        let host = host_new(keys, theme, open, reference);
        *forge.host.borrow_mut() = Rc::downgrade(&host);
        let root = forge_open(forge.clone(), host.clone(), true, "forge:/projects".to_string(), None).await;
        forge_connect(&forge);
        set_root(vec![host.root.clone()]);
        host_start(&host, root);
        set_root_non_dom((host, forge));
    });
}
