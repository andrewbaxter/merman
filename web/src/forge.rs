use {
    crate::{
        client::{
            Client,
            client_post,
        },
        host::{
            Host,
            HostOpen,
            HostWorkspace,
            host_changed,
            host_code,
            host_focus_path,
            host_list,
            host_new,
            host_open,
            host_panel_host,
            host_start,
            host_workspace,
            host_workspace_new,
            host_workspace_set,
        },
        panels::{
            Panel,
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
        ReqBranchList,
        ReqEditorList,
        ReqEditorRemove,
        ReqEditorSet,
        ReqFolderCreate,
        ReqForgeStart,
        ReqGithubImport,
        ReqGithubInfo,
        ReqGithubTokenSet,
        ReqProjectAll,
        ReqProjectCreate,
        ReqProjectHidden,
        ReqProjectList,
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
        ThreadBaseMain,
        ThreadBaseTurn,
        ThreadInfo,
        ThreadState,
        TurnKind,
        forge::ReqTrait,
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
        el,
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

            fn forge_age(ms: i64) -> String {
                let seconds = ((js_sys::Date::now() as i64 - ms) / 1000).max(0);
                for (unit, size) in [("d", 86400), ("h", 3600), ("m", 60)] {
                    if seconds >= size {
                        return format!("{}{} ago", seconds / size, unit);
                    }
                }
                return format!("{}s ago", seconds);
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

            async fn forge_projects(
                forge: &Rc<Forge>,
                base: String,
                folder: String,
                select: Option<String>,
            ) -> Rc<dyn Panel> {
                let path = if folder.is_empty() {
                    base.clone()
                } else {
                    format!("{}/{}", base, folder)
                };
                let listing = match forge_send(ReqProjectList { folder: folder.clone() }).await {
                    Ok(listing) => listing,
                    Err(e) => return forge_error(path, &e),
                };
                let pick = base.starts_with("forge:/pick/");
                let project_base = format!("{}project", base.strip_suffix("projects").unwrap());
                let off = forge_tags_off();
                let shown = listing.projects.iter().filter(|p| match p.tags.is_empty() {
                    true => !off.untagged,
                    false => p.tags.iter().any(|t| !off.tags.contains(t)),
                }).collect::<Vec<_>>();
                let mut rows = vec![MenuRow {
                    icon: Some("\u{e892}"),
                    target: Some((true, "forge:/tags".to_string())),
                    text: match listing.projects.len() - shown.len() {
                        0 => "Tags".to_string(),
                        filtered => format!("Tags  {} filtered out", filtered),
                    },
                }];
                for name in &listing.folders {
                    rows.push(MenuRow {
                        icon: Some("\u{e2c7}"),
                        target: Some((true, format!("{}/{}", path, name))),
                        text: name.clone(),
                    });
                }
                let projects = shown.iter().map(|p| (p.name.clone(), p.public)).collect::<Vec<_>>();
                for project in &shown {
                    rows.push(MenuRow {
                        icon: Some(if project.public {
                            "\u{e80b}"
                        } else {
                            "\u{e897}"
                        }),
                        target: Some((true, format!("{}/{}", project_base, project.name))),
                        text: format!("{}  {}", project.name, forge_age(project.updated_ms)),
                    });
                }
                if forge.logged_in && !pick && folder.is_empty() {
                    rows.push(MenuRow {
                        icon: Some("\u{e8b8}"),
                        target: Some((true, "forge:/configuration".to_string())),
                        text: "Configuration".to_string(),
                    });
                }
                let toolbar = if !forge.logged_in {
                    vec![(Action::LogIn, "\u{ea77}", "Log in")]
                } else if pick {
                    vec![]
                } else {
                    vec![
                        (Action::ProjectNew, "\u{e145}", "New project"),
                        (Action::FolderNew, "\u{e2cc}", "New folder"),
                        (Action::VisibilityToggle, "\u{e8f4}", "Make the selected project public or private"),
                        (Action::LogOut, "\u{e9ba}", "Log out"),
                    ]
                };
                let projects_first = 1 + listing.folders.len();
                return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                    act: Rc::new({
                        let forge = forge.clone();
                        move |panel, action, selected| {
                            match action {
                                Action::LogIn => {
                                    _ = window().location().set_href("/login");
                                    return PanelResult::Used;
                                },
                                Action::LogOut if forge.logged_in && !pick => {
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
                                Action::ProjectNew if forge.logged_in && !pick => {
                                    let folder = folder.clone();
                                    return PanelResult::Open(
                                        forge_prompt(
                                            &forge,
                                            "New project name",
                                            false,
                                            vec![],
                                            "forge:/projects".to_string(),
                                            move |name| {
                                                let folder = folder.clone();
                                                return async move {
                                                    forge_send(ReqProjectCreate {
                                                        folder: folder,
                                                        name: name,
                                                    }).await?;
                                                    return Ok(());
                                                };
                                            },
                                        ),
                                    );
                                },
                                Action::FolderNew if forge.logged_in && !pick => {
                                    let folder = folder.clone();
                                    return PanelResult::Open(
                                        forge_prompt(
                                            &forge,
                                            "New folder name",
                                            false,
                                            vec![],
                                            "forge:/projects".to_string(),
                                            move |name| {
                                                let path = if folder.is_empty() {
                                                    name
                                                } else {
                                                    format!("{}/{}", folder, name)
                                                };
                                                return async move {
                                                    forge_send(ReqFolderCreate { folder: path }).await?;
                                                    return Ok(());
                                                };
                                            },
                                        ),
                                    );
                                },
                                Action::VisibilityToggle if forge.logged_in && !pick => {
                                    let Some((name, public)) =
                                        selected
                                            .and_then(|i| i.checked_sub(projects_first))
                                            .and_then(|i| projects.get(i).cloned()) else {
                                            return PanelResult::Used;
                                        };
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
                                            let detail =
                                                format!(
                                                    "Make {} public? Anyone will be able to read every branch of it.",
                                                    name
                                                );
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
                                                                    PanelResult::Replace(
                                                                        forge_error(String::new(), &e),
                                                                    ),
                                                                ),
                                                            }
                                                        });
                                                        return PanelResult::Used;
                                                    }
                                                }),
                                                detail: vec![detail],
                                                empty: "",
                                                path: String::new(),
                                                rows: vec![MenuRow {
                                                    icon: None,
                                                    target: None,
                                                    text: "Keep it private".to_string(),
                                                }, MenuRow {
                                                    icon: Some("\u{e80b}"),
                                                    target: None,
                                                    text: "Make it public".to_string(),
                                                }],
                                                select: None,
                                                toolbar: vec![],
                                                watch: vec![],
                                            });
                                        })()
                                    });
                                },
                                action => return PanelResult::Unused(action),
                            }
                        }
                    }),
                    detail: vec![],
                    empty: "No projects",
                    path: path,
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
                        start.marks,
                        start.editor_defaults,
                        start.single_session,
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
                let mut detail = vec![format!("{}  {}", info.thread.title, match info.thread.state {
                    ThreadState::Open => match &info.working {
                        Some(working) => format!("(working: {})", working),
                        None => "(waiting on you)".to_string(),
                    },
                    ThreadState::Halted => "(halted)".to_string(),
                    ThreadState::Merged => "(merged)".to_string(),
                })];
                for p in &info.projects {
                    let mut state = vec![if p.updated {
                        "up to date with its base"
                    } else {
                        "behind its base"
                    }];
                    if p.changed {
                        state.push("uncommitted changes");
                    }
                    if p.merging {
                        state.push("merging");
                    }
                    detail.push(
                        format!(
                            "{} from {} at {}: {}",
                            p.name,
                            p.base_branch,
                            &p.head[..p.head.len().min(10)],
                            state.join(", ")
                        ),
                    );
                }
                if !open {
                    for name in info.thread.projects.keys() {
                        detail.push(name.clone());
                    }
                }
                let mut rows = vec![];
                if open {
                    rows.push(MenuRow {
                        icon: Some("\u{e0b7}"),
                        target: Some((false, format!("{}/ai", path))),
                        text: "AI".to_string(),
                    });
                    rows.push(MenuRow {
                        icon: Some("\u{e2c7}"),
                        target: Some((true, info.dir.clone())),
                        text: "Code".to_string(),
                    });
                }
                rows.push(MenuRow {
                    icon: Some("\u{e86f}"),
                    target: Some((true, format!("{}/diff", path))),
                    text: "Diff".to_string(),
                });
                rows.push(MenuRow {
                    icon: Some("\u{e889}"),
                    target: Some((true, format!("{}/turns", path))),
                    text: format!("Turns ({})", info.thread.turns.len()),
                });
                rows.push(match &info.thread.parent {
                    Some(parent) => MenuRow {
                        icon: Some("\u{e5c4}"),
                        target: Some((true, format!("forge:/thread/{}/turns/{}", parent.thread, parent.turn))),
                        text: format!("Parent (from turn {})", parent.turn),
                    },
                    None => MenuRow {
                        icon: Some("\u{e5c4}"),
                        target: Some(
                            (
                                true,
                                format!(
                                    "forge:/project/{}",
                                    info.thread.projects.keys().next().cloned().unwrap_or_default()
                                ),
                            ),
                        ),
                        text: "Parent (main)".to_string(),
                    },
                });
                let toolbar = match info.thread.state {
                    ThreadState::Open => vec![
                        (Action::ThreadCheckpoint, "\u{e86c}", "Checkpoint: commit the changes so far as a turn"),
                        (Action::ThreadRename, "\u{e3c9}", "Rename the thread"),
                        (Action::ThreadAddProject, "\u{e145}", "Add a project to the thread"),
                        (Action::Land, "\u{e2c6}", "Merge the thread into its parent thread, or into main"),
                        (
                            Action::ThreadHalt,
                            "\u{e034}",
                            "Halt: close the turn and put the thread away, keeping its branches",
                        ),
                    ],
                    ThreadState::Halted => vec![
                        (Action::ThreadRename, "\u{e3c9}", "Rename the thread"),
                        (Action::ThreadHalt, "\u{e037}", "Unhalt: check the thread's branches out again"),
                    ],
                    ThreadState::Merged => vec![(Action::ThreadRename, "\u{e3c9}", "Rename the thread")],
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
                                                String::new(),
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
                                                empty: "",
                                                path: String::new(),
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
                    empty: "",
                    path: path.clone(),
                    rows: rows,
                    select: select,
                    toolbar: toolbar,
                    watch: vec!["forge:".to_string(), path],
                });
            }

            fn forge_rev_encode(rev: &str) -> String {
                return rev.replace('%', "%25").replace('/', "%2F");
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
                    empty: "No changes",
                    path: path,
                    rows: vec![],
                    select: None,
                    toolbar: vec![],
                    watch: watch,
                });
            }

            fn forge_thread_row(project: &str, thread: &ThreadInfo) -> MenuRow {
                let others = thread.projects.iter().filter(|p| *p != project).cloned().collect::<Vec<_>>();
                let mut text = format!("{}  {}", thread.title, forge_age(thread.updated_ms));
                if !others.is_empty() {
                    text.push_str(&format!("  with {}", others.join(", ")));
                }
                if let Some(working) = &thread.working {
                    text.push_str(&format!("  ({})", working));
                }
                return MenuRow {
                    icon: Some(if thread.working.is_some() {
                        "\u{e863}"
                    } else {
                        match thread.state {
                            ThreadState::Open => "\u{e3c9}",
                            ThreadState::Halted => "\u{e034}",
                            ThreadState::Merged => "\u{e876}",
                        }
                    }),
                    target: Some((true, format!("forge:/thread/{}", thread.id))),
                    text: text,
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
                [""] | ["projects"] => return forge_projects(
                    &forge,
                    "forge:/projects".to_string(),
                    String::new(),
                    select,
                ).await,
                ["projects", folder @ ..] => return forge_projects(
                    &forge,
                    "forge:/projects".to_string(),
                    folder.join("/"),
                    select,
                ).await,
                ["pick", thread, "projects", folder @ ..] => return forge_projects(
                    &forge,
                    format!("forge:/pick/{}/projects", thread),
                    folder.join("/"),
                    select,
                ).await,
                ["configuration"] => return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                    act: Rc::new(|_, action, _| PanelResult::Unused(action)),
                    detail: vec![],
                    empty: "",
                    path: path,
                    rows: vec![MenuRow {
                        icon: Some("\u{e3c9}"),
                        target: Some((true, "forge:/configuration/editors".to_string())),
                        text: "Editors".to_string(),
                    }, MenuRow {
                        icon: Some("\u{e86f}"),
                        target: Some((true, "forge:/configuration/github".to_string())),
                        text: "GitHub".to_string(),
                    }, MenuRow {
                        icon: Some("\u{e8f4}"),
                        target: Some((true, "forge:/configuration/projects".to_string())),
                        text: "Projects".to_string(),
                    }],
                    select: select,
                    toolbar: vec![],
                    watch: vec![],
                }),
                ["configuration", "editors"] => {
                    let listing = match forge_send(ReqEditorList {}).await {
                        Ok(listing) => listing,
                        Err(e) => return forge_error(path, &e),
                    };
                    let editors =
                        listing.editors.iter().map(|e| (e.path.clone(), e.disabled)).collect::<Vec<_>>();
                    let rows = listing.editors.iter().map(|e| MenuRow {
                        icon: Some(if e.disabled {
                            "\u{e8f5}"
                        } else {
                            "\u{e3c9}"
                        }),
                        target: None,
                        text: if e.disabled {
                            format!("{}  (disabled)", e.display)
                        } else {
                            e.display.clone()
                        },
                    }).collect();
                    return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                        act: Rc::new({
                            let forge = forge.clone();
                            move |panel, action, selected| {
                                let Some((editor, disabled)) =
                                    selected.and_then(|i| editors.get(i).cloned()) else {
                                        return PanelResult::Unused(action);
                                    };
                                let host = forge.host.borrow().clone();
                                match action {
                                    Action::Enter | Action::Choose | Action::EditorDisable => {
                                        wasm_bindgen_futures::spawn_local(async move {
                                            let result = forge_send(ReqEditorSet {
                                                disabled: !disabled,
                                                path: editor,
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
                                    Action::EditorRemove => {
                                        wasm_bindgen_futures::spawn_local(async move {
                                            if let Err(e) = forge_send(ReqEditorRemove { path: editor }).await {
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
                        detail: vec![
                            "Files marked as editors in threads. A disabled editor keeps its mark but isn't built or offered.".to_string(),
                        ],
                        empty: "No editors",
                        path: path,
                        rows: rows,
                        select: select,
                        toolbar: vec![
                            (Action::EditorDisable, "\u{e8f5}", "Disable or enable the selected editor"),
                            (Action::EditorRemove, "\u{e872}", "Remove the selected editor"),
                        ],
                        watch: vec!["forge:".to_string(), "forge:/configuration/editors".to_string()],
                    });
                },
                ["configuration", "github"] => {
                    let info = match forge_send(ReqGithubInfo {}).await {
                        Ok(info) => info,
                        Err(e) => return forge_error(path, &e),
                    };
                    let repos = info.repos.iter().map(|r| (r.full_name.clone(), r.imported)).collect::<Vec<_>>();
                    let rows = info.repos.iter().map(|r| MenuRow {
                        icon: Some(if r.imported {
                            "\u{e876}"
                        } else {
                            "\u{e2c7}"
                        }),
                        target: None,
                        text: if r.imported {
                            format!("{}  (imported)", r.full_name)
                        } else {
                            r.full_name.clone()
                        },
                    }).collect();
                    let detail = vec![if info.token {
                        "A token is set: your repositories are listed below, and branches of imported projects can be pushed.".to_string()
                    } else {
                        "No token: only public repositories can be imported, by name, and nothing can be pushed.".to_string()
                    }];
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
                        detail: detail,
                        empty: "No repositories listed",
                        path: path,
                        rows: rows,
                        select: select,
                        toolbar: vec![
                            (Action::GithubTokenSet, "\u{e73c}", "Set the github token"),
                            (Action::GithubTokenClear, "\u{e872}", "Clear the github token"),
                            (Action::GithubImport, "\u{e2c0}", "Import a repository by name"),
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
                        let mut text = p.name.clone();
                        if p.hidden {
                            text.push_str("  (hidden)");
                        }
                        if let Some(remote) = &p.remote {
                            text.push_str(&format!("  from github {}", remote));
                        }
                        return MenuRow {
                            icon: Some(if p.hidden {
                                "\u{e8f5}"
                            } else {
                                "\u{e8f4}"
                            }),
                            target: None,
                            text: text,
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
                        detail: vec!["Hidden projects are left out of the project list.".to_string()],
                        empty: "No projects",
                        path: path,
                        rows: rows,
                        select: select,
                        toolbar: vec![
                            (Action::ProjectHiddenToggle, "\u{e8f5}", "Hide or show the selected project"),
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
                        fn forge_tags_check(on: bool) -> Option<&'static str> {
                            return Some(if on {
                                "\u{e834}"
                            } else {
                                "\u{e835}"
                            });
                        }

                        let mut rows = vec![MenuRow {
                            icon: Some("\u{e877}"),
                            target: None,
                            text: "All on".to_string(),
                        }, MenuRow {
                            icon: Some("\u{e9d3}"),
                            target: None,
                            text: "All off".to_string(),
                        }, MenuRow {
                            icon: forge_tags_check(!off.untagged),
                            target: None,
                            text: "Untagged".to_string(),
                        }];
                        rows.extend(tags.iter().map(|tag| MenuRow {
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
                        detail: vec![
                            "The project list shows projects with a tag that's on. This browser remembers the choice.".to_string(),
                        ],
                        empty: "",
                        path: path,
                        rows: rows,
                        select: select,
                        toolbar: vec![],
                        watch: vec!["forge:".to_string(), "forge:/tags".to_string()],
                    });
                    *menu_slot.borrow_mut() = Rc::downgrade(&menu);
                    return menu;
                },
                ["tags", "project", project] => {
                    let project = project.to_string();
                    let listing = match forge_send(ReqBranchList { project: project.clone() }).await {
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
                        icon: Some("\u{e892}"),
                        target: None,
                        text: tag.clone(),
                    }).collect();
                    let toolbar = if forge.logged_in {
                        vec![
                            (Action::ProjectTagAdd, "\u{e609}", "Add a tag to the project"),
                            (Action::ProjectTagRemove, "\u{e872}", "Remove the selected tag from the project"),
                        ]
                    } else {
                        vec![]
                    };
                    let changed = format!("forge:/tags/project/{}", project);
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
                        empty: "No tags",
                        path: path,
                        rows: rows,
                        select: select,
                        toolbar: toolbar,
                        watch: vec!["forge:".to_string(), changed],
                    });
                },
                ["project", project] | ["pick", _, "project", project] => return {
                    let forge: &Rc<Forge> = &forge;
                    let path: String = path.clone();
                    let project: String = project.to_string();
                    let select: Option<String> = select;
                    let inlined: Rc<dyn Panel> = async {
                        let listing = match forge_send(ReqBranchList { project: project.clone() }).await {
                            Ok(listing) => listing,
                            Err(e) => return forge_error(path, &e),
                        };
                        let pick =
                            path
                                .strip_prefix("forge:/pick/")
                                .and_then(|rest| rest.split('/').next())
                                .map(|t| t.to_string());
                        let branches = listing.branches.iter().map(|b| b.name.clone()).collect::<Vec<_>>();
                        let mut rows = vec![];
                        if pick.is_none() {
                            rows.push(MenuRow {
                                icon: Some("\u{e892}"),
                                target: Some((true, format!("forge:/tags/project/{}", project))),
                                text: match listing.tags.is_empty() {
                                    true => "Tags".to_string(),
                                    false => format!("Tags  {}", listing.tags.join(", ")),
                                },
                            });
                        }
                        rows.extend(listing.branches.iter().map(|branch| MenuRow {
                            icon: Some("\u{e0b6}"),
                            target: match pick {
                                Some(_) => None,
                                None => Some(
                                    (true, format!("forge:/project/{}/{}", project, forge_rev_encode(&branch.name))),
                                ),
                            },
                            text: format!("{}  {}", branch.name, forge_age(branch.time_ms)),
                        }));
                        let mut merged = 0;
                        let mut watch = vec!["forge:".to_string(), "forge:/projects".to_string()];
                        if forge.logged_in && pick.is_none() {
                            match forge_send(ReqThreadList { project: project.clone() }).await {
                                Ok(listing) => {
                                    for thread in &listing.threads {
                                        if thread.state == ThreadState::Merged {
                                            merged += 1;
                                            continue;
                                        }
                                        rows.push(forge_thread_row(&project, thread));
                                    }
                                    if merged > 0 {
                                        rows.push(MenuRow {
                                            icon: Some("\u{e876}"),
                                            target: Some((true, format!("forge:/merged/{}", project))),
                                            text: format!("Merged threads ({})", merged),
                                        });
                                    }
                                },
                                Err(e) => return forge_error(path, &e),
                            }
                            watch.push(format!("forge:/project/{}/threads", project));
                        }
                        let remote = listing.remote.clone();
                        let toolbar = if pick.is_none() && forge.logged_in {
                            let mut toolbar =
                                vec![(Action::ThreadNew, "\u{e145}", "New thread from the selected branch")];
                            if remote.is_some() {
                                toolbar.push(
                                    (Action::ProjectPush, "\u{e2c3}", "Push the selected branch to github"),
                                );
                            }
                            toolbar
                        } else {
                            vec![]
                        };
                        return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                            act: Rc::new({
                                let forge = forge.clone();
                                move |panel, action, selected| {
                                    match (&pick, action) {
                                        (Some(thread), Action::Enter | Action::Choose) => {
                                            let Some(index) = selected else {
                                                return PanelResult::Unused(action);
                                            };
                                            let thread = thread.clone();
                                            let forge = forge.clone();
                                            let project = project.clone();
                                            let branch = branches[index].clone();
                                            wasm_bindgen_futures::spawn_local(async move {
                                                let host = forge.host.borrow().clone();
                                                let result = forge_send(ReqThreadAddProject {
                                                    base_branch: branch,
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
                                        (None, Action::ThreadNew) => {
                                            let Some(branch) =
                                                selected
                                                    .and_then(|i| i.checked_sub(1))
                                                    .and_then(|i| branches.get(i)) else {
                                                    return PanelResult::Open(
                                                        forge_error(
                                                            String::new(),
                                                            "Select a branch to start the thread from",
                                                        ),
                                                    );
                                                };
                                            return forge_thread_create(&forge, panel, ThreadBase::Main(ThreadBaseMain {
                                                branch: branch.clone(),
                                                project: project.clone(),
                                            }));
                                        },
                                        (None, Action::ProjectPush) => {
                                            let Some(remote) = remote.clone() else {
                                                return PanelResult::Unused(action);
                                            };
                                            let Some(branch) =
                                                selected
                                                    .and_then(|i| i.checked_sub(1))
                                                    .and_then(|i| branches.get(i))
                                                    .cloned() else {
                                                    return PanelResult::Open(
                                                        forge_error(String::new(), "Select a branch to push"),
                                                    );
                                                };
                                            let forge = forge.clone();
                                            let project = project.clone();
                                            wasm_bindgen_futures::spawn_local(async move {
                                                let host = forge.host.borrow().clone();
                                                let result = forge_send(ReqProjectPush {
                                                    branch: branch.clone(),
                                                    project: project,
                                                }).await;
                                                let shown = match result {
                                                    Ok(_) => MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                                                        act: Rc::new(|_, action, _| PanelResult::Unused(action)),
                                                        detail: vec![
                                                            format!("Pushed {} to github.com/{}", branch, remote),
                                                        ],
                                                        empty: "",
                                                        path: String::new(),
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
                                        },
                                        (_, action) => return PanelResult::Unused(action),
                                    }
                                }
                            }),
                            detail: vec![],
                            empty: "No branches",
                            path: path,
                            rows: rows,
                            select: select,
                            toolbar: toolbar,
                            watch: watch,
                        });
                    }.await;
                    inlined
                },
                ["merged", project] => return {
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
                                .map(|t| forge_thread_row(&project, t))
                                .collect();
                        return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                            act: Rc::new(|_, action, _| PanelResult::Unused(action)),
                            detail: vec![],
                            empty: "No merged threads",
                            path: path,
                            rows: rows,
                            select: select,
                            toolbar: vec![],
                            watch: vec!["forge:".to_string(), format!("forge:/project/{}/threads", project)],
                        });
                    }.await;
                    inlined
                },
                ["project", project, branch, inner @ ..] => {
                    let branch = {
                        let branch: &str = branch;
                        (|| -> String {
                            return branch.replace("%2F", "/").replace("%25", "%");
                        })()
                    };
                    if dir {
                        return {
                            let project: String = project.to_string();
                            let branch: String = branch;
                            let path: String = path.clone();
                            let dir: String = inner.join("/");
                            let select: Option<String> = select;
                            let host: &Host = &host;
                            let inlined: Rc<dyn Panel> = async {
                                let listing = match forge_send(ReqTreeList {
                                    dir: dir,
                                    project: project,
                                    rev: branch,
                                }).await {
                                    Ok(listing) => listing,
                                    Err(e) => return forge_error(path, &e),
                                };
                                let select = select.or_else(|| host.selections.borrow().get(&path).cloned());
                                return Rc::new(FilesystemPanel::filesystem_new(host.keys.clone(), RespList {
                                    entries: listing.entries.into_iter().map(|e| ListEntry {
                                        path: format!("{}/{}", path, e.name),
                                        dir: e.dir,
                                        name: e.name,
                                    }).collect(),
                                    dir: path,
                                    location: None,
                                    parent: None,
                                }, select, None));
                            }.await;
                            inlined
                        };
                    }
                    let file = inner.join("/");
                    match forge_send(ReqBlobRead {
                        path: file,
                        project: project.to_string(),
                        rev: branch,
                    }).await {
                        Ok(blob) => return host_code(&host, path, &blob.syntax, &blob.source, select, None),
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
                        icon: Some("\u{e5c4}"),
                        target: Some((true, format!("{}/0", path))),
                        text: "Start".to_string(),
                    }];
                    for turn in &info.thread.turns {
                        let kind = match turn.kind {
                            TurnKind::Ai => "ai",
                            TurnKind::Manual => "manual",
                            TurnKind::Merge => "merge",
                        };
                        let note =
                            turn.messages.first().map(|m| m.text.lines().next().unwrap_or_default().to_string());
                        rows.push(MenuRow {
                            icon: Some(match turn.kind {
                                TurnKind::Ai => "\u{e0b7}",
                                TurnKind::Manual => "\u{e3c9}",
                                TurnKind::Merge => "\u{e2c6}",
                            }),
                            target: Some((true, format!("{}/{}", path, turn.number))),
                            text: format!(
                                "{}. {}  {}{}{}",
                                turn.number,
                                kind,
                                forge_age(turn.ended_ms),
                                match &turn.build {
                                    Some(build) if !build.passed => "  (build failed)",
                                    _ => "",
                                },
                                match note {
                                    Some(note) => format!("  {}", note),
                                    None => String::new(),
                                }
                            ),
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
                                let Some(turn) = selected.filter(|i| *i > 0) else {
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
                        empty: "",
                        path: path.clone(),
                        rows: rows,
                        select: select,
                        toolbar: vec![(Action::ThreadNew, "\u{e145}", "New thread from the selected turn")],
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
                    if turn == 0 {
                        detail.push("The code the thread started from.".to_string());
                        for (name, project) in &info.thread.projects {
                            projects.push((name.clone(), project.base_commit.clone()));
                        }
                    } else {
                        let Some(at) = info.thread.turns.get(turn as usize - 1) else {
                            return forge_error(path, "There's no such turn");
                        };
                        for message in &at.messages {
                            detail.push(
                                format!(
                                    "{}: {}",
                                    serde_json::to_value(message.role).unwrap().as_str().unwrap(),
                                    message.text
                                ),
                            );
                        }
                        if let Some(build) = &at.build {
                            detail.push(if build.passed {
                                "Build passed".to_string()
                            } else {
                                format!("Build failed: {} errors", build.errors.len())
                            });
                            for error in &build.errors {
                                detail.push(format!("{} {}: {}", error.server, error.source, error.message));
                            }
                        }
                        for (name, project) in &info.thread.projects {
                            if project.added_turn > turn {
                                continue;
                            }
                            projects.push(
                                (name.clone(), at.commits.get(name).unwrap_or(&project.base_commit).clone()),
                            );
                        }
                    }
                    let mut rows = vec![];
                    if turn > 0 {
                        rows.push(MenuRow {
                            icon: Some("\u{e86f}"),
                            target: Some((true, format!("{}/diff", path))),
                            text: "Diff".to_string(),
                        });
                    }
                    rows.extend(projects.iter().map(|(name, commit)| MenuRow {
                        icon: Some("\u{e2c7}"),
                        target: Some(
                            (
                                true,
                                format!(
                                    "forge:/project/{}/{}",
                                    name,
                                    forge_rev_encode(&format!("thread:{}:{}", id, turn))
                                ),
                            ),
                        ),
                        text: format!("{} at {}", name, &commit[..commit.len().min(10)]),
                    }));
                    let watch = vec!["forge:".to_string(), format!("forge:/thread/{}", id)];
                    return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                        act: Rc::new({
                            let forge = forge.clone();
                            let path = path.clone();
                            move |panel, action, _| {
                                if action == Action::ThreadDiff && turn > 0 {
                                    return PanelResult::Jump(PanelResultJump {
                                        location: None,
                                        path: format!("{}/diff", path),
                                    });
                                }
                                if action != Action::ThreadNew {
                                    return PanelResult::Unused(action);
                                }
                                if turn == 0 {
                                    return PanelResult::Open(
                                        forge_error(String::new(), "A thread starts from a turn, not the start"),
                                    );
                                }
                                return forge_thread_create(&forge, panel, ThreadBase::Turn(ThreadBaseTurn {
                                    thread: id.clone(),
                                    turn: turn,
                                }));
                            }
                        }),
                        detail: detail,
                        empty: "No projects",
                        path: path.clone(),
                        rows: rows,
                        select: select,
                        toolbar: vec![(Action::ThreadNew, "\u{e145}", "New thread from this turn")],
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
        let host = host_new(keys, theme, open);
        *forge.host.borrow_mut() = Rc::downgrade(&host);
        let root = forge_open(forge.clone(), host.clone(), true, "forge:/projects".to_string(), None).await;
        forge_connect(&forge);
        set_root(vec![host.root.clone()]);
        host_start(&host, root);
        set_root_non_dom((host, forge));
    });
}
