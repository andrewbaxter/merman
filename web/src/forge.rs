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
        BuildProject,
        FORGE_API_PATH,
        FORGE_WS_PATH,
        ForgeEvent,
        ListEntry,
        ReqBlobRead,
        ReqBranchList,
        ReqBuildCreate,
        ReqBuildInfo,
        ReqBuildLand,
        ReqBuildList,
        ReqFolderCreate,
        ReqForgeStart,
        ReqProjectCreate,
        ReqProjectList,
        ReqProjectVisibility,
        ReqStart,
        ReqTreeList,
        RespBuildLand,
        RespList,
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
    std::{
        cell::{
            Cell,
            RefCell,
        },
        collections::HashMap,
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

struct Forge {
    builds: RefCell<HashMap<String, Rc<HostWorkspace>>>,
    composing: RefCell<HashMap<u64, Vec<BuildProject>>>,
    host: RefCell<Weak<Host>>,
    keys: Keymap,
    logged_in: bool,
    next_compose: Cell<u64>,
    reconnect: RefCell<Option<Timeout>>,
    socket: RefCell<Option<(WebSocket, Vec<EventListener>)>>,
}

async fn forge_send<I: ReqTrait>(req: I) -> Result<I::Resp, String> {
    return client_post(FORGE_API_PATH, &req.to_enum()).await;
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

fn forge_prompt<
    F: std::future::Future<Output = Result<(), String>> + 'static,
>(forge: &Rc<Forge>, title: &str, changed: String, run: impl Fn(String) -> F + 'static) -> Rc<dyn Panel> {
    let forge = forge.clone();
    let run = Rc::new(run);
    return PromptPanel::prompt_new(title, "", Rc::new(move |panel, text| {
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
                Err(e) => forge_post(&host, &panel, PanelResult::Replace(forge_error(String::new(), &e))),
            }
        });
        return PanelResult::Used;
    }));
}

async fn forge_workspace(forge: &Forge, id: &str) -> Result<Rc<HostWorkspace>, String> {
    if let Some(workspace) = forge.builds.borrow().get(id) {
        return Ok(workspace.clone());
    }
    let client = Client::client_new(&format!("/build/{}", id));
    let start = client.client_send(ReqStart {}).await?;
    let workspace =
        host_workspace_new(forge.keys.clone(), client, start.dir, start.locks, start.marks, start.editor_defaults);
    forge.builds.borrow_mut().insert(id.to_string(), workspace.clone());
    return Ok(workspace);
}

async fn forge_projects(forge: &Rc<Forge>, base: String, folder: String, select: Option<String>) -> Rc<dyn Panel> {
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
    let mut rows = vec![];
    for name in &listing.folders {
        rows.push(MenuRow {
            icon: Some("\u{e2c7}"),
            target: Some((true, format!("{}/{}", path, name))),
            text: name.clone(),
        });
    }
    let projects = listing.projects.iter().map(|p| (p.name.clone(), p.public)).collect::<Vec<_>>();
    for project in &listing.projects {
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
    let toolbar = if !forge.logged_in {
        vec![(Action::LogIn, "\u{ea77}", "Log in")]
    } else if pick {
        vec![]
    } else {
        vec![
            (Action::ProjectNew, "\u{e145}", "New project"),
            (Action::FolderNew, "\u{e2cc}", "New folder"),
            (Action::VisibilityToggle, "\u{e8f4}", "Make the selected project public or private"),
        ]
    };
    let folders = listing.folders.len();
    return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
        act: Rc::new({
            let forge = forge.clone();
            move |panel, action, selected| {
                match action {
                    Action::LogIn => {
                        _ = window().location().set_href("/login");
                        return PanelResult::Used;
                    },
                    Action::ProjectNew if forge.logged_in && !pick => {
                        let folder = folder.clone();
                        return PanelResult::Open(
                            forge_prompt(&forge, "New project name", "forge:/projects".to_string(), move |name| {
                                let folder = folder.clone();
                                return async move {
                                    forge_send(ReqProjectCreate {
                                        folder: folder,
                                        name: name,
                                    }).await?;
                                    return Ok(());
                                };
                            }),
                        );
                    },
                    Action::FolderNew if forge.logged_in && !pick => {
                        let folder = folder.clone();
                        return PanelResult::Open(
                            forge_prompt(&forge, "New folder name", "forge:/projects".to_string(), move |name| {
                                let path = if folder.is_empty() {
                                    name
                                } else {
                                    format!("{}/{}", folder, name)
                                };
                                return async move {
                                    forge_send(ReqFolderCreate { folder: path }).await?;
                                    return Ok(());
                                };
                            }),
                        );
                    },
                    Action::VisibilityToggle if forge.logged_in && !pick => {
                        let Some(index) = selected.and_then(|i| i.checked_sub(folders)) else {
                            return PanelResult::Used;
                        };
                        let (name, public) = projects[index].clone();
                        if public {
                            let host = forge.host.borrow().clone();
                            wasm_bindgen_futures::spawn_local(async move {
                                let result = forge_send(ReqProjectVisibility {
                                    name: name,
                                    public: false,
                                }).await;
                                if let Err(e) = result {
                                    forge_post(&host, &panel, PanelResult::Open(forge_error(String::new(), &e)));
                                }
                            });
                            return PanelResult::Used;
                        }
                        return PanelResult::Open({
                            let forge: &Rc<Forge> = &forge;
                            let name: String = name;
                            (|| -> Rc<dyn Panel> {
                                let detail =
                                    format!("Make {} public? Anyone will be able to read every branch of it.", name);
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

fn forge_compose(forge: &Rc<Forge>, compose: u64) -> Rc<dyn Panel> {
    let path = format!("forge:/compose/{}", compose);
    let projects = forge.composing.borrow().get(&compose).cloned().unwrap_or_default();
    let mut rows = projects.iter().map(|p| MenuRow {
        icon: Some("\u{e8f9}"),
        target: None,
        text: format!("{} from {}", p.name, p.base_branch),
    }).collect::<Vec<_>>();
    rows.push(MenuRow {
        icon: Some("\u{e145}"),
        target: Some((true, format!("forge:/pick/{}/projects", compose))),
        text: "Add a project".to_string(),
    });
    let add = rows.len() - 1;
    return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
        act: Rc::new({
            let forge = forge.clone();
            move |panel, action, _| {
                match action {
                    Action::BuildAdd => {
                        panel.panel_select(&format!("forge:/pick/{}/projects", compose));
                        return PanelResult::Selected;
                    },
                    Action::BuildCreate => {
                        let projects = forge.composing.borrow().get(&compose).cloned().unwrap_or_default();
                        let forge = forge.clone();
                        wasm_bindgen_futures::spawn_local(async move {
                            let host = forge.host.borrow().clone();
                            match forge_send(ReqBuildCreate { projects: projects }).await {
                                Ok(created) => {
                                    forge.composing.borrow_mut().remove(&compose);
                                    let build =
                                        forge_build(
                                            &forge,
                                            format!("forge:/build/{}", created.id),
                                            created.id,
                                            None,
                                        ).await;
                                    forge_post(&host, &panel, PanelResult::Replace(build));
                                },
                                Err(e) => forge_post(
                                    &host,
                                    &panel,
                                    PanelResult::Open(forge_error(String::new(), &e)),
                                ),
                            }
                        });
                        return PanelResult::Used;
                    },
                    action => return PanelResult::Unused(action),
                }
            }
        }),
        detail: vec!["A new build: pick projects and the branch each starts from, then create it.".to_string()],
        empty: "",
        path: path.clone(),
        rows: rows,
        select: Some(format!("forge:/pick/{}/projects", compose)).filter(|_| add == 0),
        toolbar: vec![
            (Action::BuildAdd, "\u{e145}", "Add a project"),
            (Action::BuildCreate, "\u{e86c}", "Create the build"),
        ],
        watch: vec![path],
    });
}

async fn forge_build(forge: &Rc<Forge>, path: String, id: String, select: Option<String>) -> Rc<dyn Panel> {
    let info = match forge_send(ReqBuildInfo { id: id.clone() }).await {
        Ok(info) => info,
        Err(e) => return forge_error(path, &e),
    };
    let workspace = match forge_workspace(forge, &id).await {
        Ok(workspace) => workspace,
        Err(e) => return forge_error(path, &e),
    };
    if let Some(host) = forge.host.borrow().upgrade() {
        host_workspace_set(&host, Some(workspace));
    }
    let detail = info.projects.iter().map(|p| {
        let mut state = vec![if p.updated {
            "up to date with its base"
        } else {
            "behind its base"
        }];
        if p.staged {
            state.push("staged changes");
        }
        if p.unstaged {
            state.push("unstaged changes");
        }
        if p.merging {
            state.push("merging");
        }
        return format!(
            "{} from {} at {}: {}",
            p.name,
            p.base_branch,
            &p.head[..p.head.len().min(10)],
            state.join(", ")
        );
    }).collect();
    return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
        act: Rc::new({
            let forge = forge.clone();
            let id = id.clone();
            move |_, action, _| {
                if action != Action::Land {
                    return PanelResult::Unused(action);
                }
                let id = id.clone();
                let forge2 = forge.clone();
                return PanelResult::Open(
                    PromptPanel::prompt_new("Land: the merge commit's message", "", Rc::new(move |panel, message| {
                        let host = forge2.host.borrow().clone();
                        let id = id.clone();
                        let forge = forge2.clone();
                        wasm_bindgen_futures::spawn_local(async move {
                            let lines = match forge_send(ReqBuildLand {
                                id: id.clone(),
                                message: message,
                            }).await {
                                Ok(RespBuildLand::Landed { landed }) => {
                                    let mut lines = vec!["Landed.".to_string()];
                                    lines.extend(landed.iter().map(|l| format!("{}: {}", l.project, l.commit)));
                                    if landed.is_empty() {
                                        lines =
                                            vec!["Nothing to land: every build branch is at its base.".to_string()];
                                    }
                                    lines
                                },
                                Ok(RespBuildLand::Busy) => vec![
                                    "Not landed: an ai session is running or a file is being edited.".to_string(),
                                ],
                                Ok(RespBuildLand::Merging { project }) => vec![
                                    format!("Not landed: {} is in the middle of a merge.", project),
                                ],
                                Ok(RespBuildLand::Unstaged { project }) => vec![
                                    format!("Not landed: {} has changes that aren't staged.", project),
                                ],
                                Ok(RespBuildLand::NotUpdated { project }) => vec![
                                    format!(
                                        "Not landed: {}'s build branch doesn't contain its base branch's latest commit; merge the base in first.",
                                        project
                                    ),
                                ],
                                Ok(RespBuildLand::Raced { landed, project }) => {
                                    let mut lines =
                                        vec![format!("Stopped: {}'s base branch moved while landing.", project)];
                                    lines.extend(
                                        landed.iter().map(|l| format!("Landed {}: {}", l.project, l.commit)),
                                    );
                                    lines
                                },
                                Err(e) => vec![e],
                            };
                            forge_post(&host, &panel, PanelResult::Replace({
                                let forge: &Forge = &forge;
                                let path: String = String::new();
                                let lines: Vec<String> = lines;
                                (|| -> Rc<dyn Panel> {
                                    return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                                        act: Rc::new(|_, action, _| PanelResult::Unused(action)),
                                        detail: lines,
                                        empty: "",
                                        path: path,
                                        rows: vec![],
                                        select: None,
                                        toolbar: vec![],
                                        watch: vec![],
                                    });
                                })()
                            }));
                            if let Some(host) = host.upgrade() {
                                host_changed(&host, format!("forge:/build/{}", id));
                            }
                        });
                        return PanelResult::Used;
                    })),
                );
            }
        }),
        detail: detail,
        empty: "",
        path: path.clone(),
        rows: vec![MenuRow {
            icon: Some("\u{e2c7}"),
            target: Some((true, info.dir.clone())),
            text: "Files".to_string(),
        }, MenuRow {
            icon: Some("\u{e0b7}"),
            target: Some((false, format!("{}/ai", path))),
            text: "AI".to_string(),
        }],
        select: select,
        toolbar: vec![(Action::Land, "\u{e2c6}", "Land: merge every build branch into its base")],
        watch: vec!["forge:".to_string(), path],
    });
}

async fn forge_open(
    forge: Rc<Forge>,
    host: Rc<Host>,
    dir: bool,
    path: String,
    select: Option<String>,
) -> Rc<dyn Panel> {
    if path.starts_with('/') {
        let Some(workspace) = host_workspace(&host) else {
            return forge_error(path, "Open a build first");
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
        [""] => {
            return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                act: Rc::new(|_, action, _| {
                    if action != Action::LogOut {
                        return PanelResult::Unused(action);
                    }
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
                }),
                detail: vec![],
                empty: "",
                path: path,
                rows: vec![MenuRow {
                    icon: Some("\u{e2c7}"),
                    target: Some((true, "forge:/projects".to_string())),
                    text: "Projects".to_string(),
                }, MenuRow {
                    icon: Some("\u{e869}"),
                    target: Some((true, "forge:/builds".to_string())),
                    text: "Builds".to_string(),
                }],
                select: select,
                toolbar: vec![(Action::LogOut, "\u{e9ba}", "Log out")],
                watch: vec![],
            });
        },
        ["projects", folder @ ..] => return forge_projects(
            &forge,
            "forge:/projects".to_string(),
            folder.join("/"),
            select,
        ).await,
        ["pick", compose, "projects", folder @ ..] => return forge_projects(
            &forge,
            format!("forge:/pick/{}/projects", compose),
            folder.join("/"),
            select,
        ).await,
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
                        .and_then(|n| n.parse::<u64>().ok());
                let branches = listing.branches.iter().map(|b| b.name.clone()).collect::<Vec<_>>();
                let rows = listing.branches.iter().map(|branch| MenuRow {
                    icon: Some("\u{e0b6}"),
                    target: match pick {
                        Some(_) => None,
                        None => Some((true, format!("forge:/project/{}/{}", project, {
                            let branch: &str = &branch.name;
                            (|| -> String {
                                return branch.replace('%', "%25").replace('/', "%2F");
                            })()
                        }))),
                    },
                    text: format!("{}  {}", branch.name, forge_age(branch.time_ms)),
                }).collect();
                return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                    act: Rc::new({
                        let forge = forge.clone();
                        move |_, action, selected| {
                            let (Some(compose), Some(index), Action::Enter | Action::Choose) =
                                (pick, selected, action) else {
                                    return PanelResult::Unused(action);
                                };
                            if let Some(projects) = forge.composing.borrow_mut().get_mut(&compose) {
                                projects.retain(|p| p.name != project);
                                projects.push(BuildProject {
                                    name: project.clone(),
                                    base_branch: branches[index].clone(),
                                });
                            }
                            let Some(host) = forge.host.borrow().upgrade() else {
                                return PanelResult::Used;
                            };
                            let compose_path = format!("forge:/compose/{}", compose);
                            host_focus_path(&host, &compose_path);
                            host_changed(&host, compose_path);
                            return PanelResult::Used;
                        }
                    }),
                    detail: vec![],
                    empty: "No branches",
                    path: path,
                    rows: rows,
                    select: select,
                    toolbar: vec![],
                    watch: vec!["forge:".to_string(), "forge:/projects".to_string()],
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
        ["builds"] => return {
            let forge: &Rc<Forge> = &forge;
            let select: Option<String> = select;
            let inlined: Rc<dyn Panel> = async {
                let path = "forge:/builds".to_string();
                let listing = match forge_send(ReqBuildList {}).await {
                    Ok(listing) => listing,
                    Err(e) => return forge_error(path, &e),
                };
                let rows = listing.builds.iter().map(|build| MenuRow {
                    icon: Some("\u{e869}"),
                    target: Some((true, format!("forge:/build/{}", build.id))),
                    text: format!(
                        "{}  {}",
                        build
                            .projects
                            .iter()
                            .map(|p| format!("{}@{}", p.name, p.base_branch))
                            .collect::<Vec<_>>()
                            .join(", "),
                        forge_age(build.updated_ms)
                    ),
                }).collect();
                return MenuPanel::menu_new(forge.keys.clone(), MenuSpec {
                    act: Rc::new({
                        let forge = forge.clone();
                        move |_, action, _| {
                            if action != Action::BuildNew {
                                return PanelResult::Unused(action);
                            }
                            let compose = forge.next_compose.get();
                            forge.next_compose.set(compose + 1);
                            forge.composing.borrow_mut().insert(compose, vec![]);
                            return PanelResult::Open(forge_compose(&forge, compose));
                        }
                    }),
                    detail: vec![],
                    empty: "No builds",
                    path: path,
                    rows: rows,
                    select: select,
                    toolbar: vec![(Action::BuildNew, "\u{e145}", "New build")],
                    watch: vec!["forge:".to_string(), "forge:/builds".to_string()],
                });
            }.await;
            inlined
        },
        ["compose", compose] => {
            let Ok(compose) = compose.parse::<u64>() else {
                return forge_error(path, "Not a build being composed");
            };
            return forge_compose(&forge, compose);
        },
        ["build", id] => return forge_build(&forge, path.clone(), id.to_string(), select).await,
        ["build", id, "ai"] => {
            return match forge_workspace(&forge, id).await {
                Ok(workspace) => {
                    host_workspace_set(&host, Some(workspace.clone()));
                    workspace.ai.clone()
                },
                Err(e) => forge_error(path, &e),
            };
        },
        _ => return forge_error(path, "Not a forge path"),
    }
}

fn forge_connect(forge: &Rc<Forge>) {
    let location = window().location();
    let scheme = if location.protocol().unwrap() == "https:" {
        "wss"
    } else {
        "ws"
    };
    let socket = WebSocket::new(&format!("{}://{}{}", scheme, location.host().unwrap(), FORGE_WS_PATH)).unwrap();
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
            let Ok(ForgeEvent::Changed { path }) =
                serde_json::from_str::<ForgeEvent>(&e.data().as_string().unwrap()) else {
                    return;
                };
            let host = forge.host.borrow().upgrade();
            if let Some(host) = host {
                host_changed(&host, path);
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

#[wasm_bindgen]
pub fn start_forge() {
    console_error_panic_hook::set_once();
    wasm_bindgen_futures::spawn_local(async {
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
            builds: RefCell::new(HashMap::new()),
            composing: RefCell::new(HashMap::new()),
            host: RefCell::new(Weak::new()),
            keys: keys.clone(),
            logged_in: start.logged_in,
            next_compose: Cell::new(0),
            reconnect: RefCell::new(None),
            socket: RefCell::new(None),
        });
        let open: HostOpen = Rc::new({
            let forge = forge.clone();
            move |host, dir, path, select| {
                return Box::pin(forge_open(forge.clone(), host.clone(), dir, path, select));
            }
        });
        let host = host_new(keys, theme, open);
        *forge.host.borrow_mut() = Rc::downgrade(&host);
        let root = if start.logged_in {
            "forge:/"
        } else {
            "forge:/projects"
        };
        let root = forge_open(forge.clone(), host.clone(), true, root.to_string(), None).await;
        forge_connect(&forge);
        set_root(vec![host.root.clone()]);
        host_start(&host, root);
        set_root_non_dom((host, forge));
    });
}
