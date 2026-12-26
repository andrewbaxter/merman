use {
    aargvark::{
        Aargvark,
        vark,
    },
    http::Response,
    http_body_util::BodyExt,
    htwrap::htserve::responses::{
        Body,
        response_200_html,
        response_400,
        response_404,
    },
    hyper::{
        Request,
        body::Incoming,
        service::service_fn,
    },
    hyper_util::rt::TokioIo,
    loga::{
        ResultContext,
        ea,
    },
    merman_api::{
        API_PATH,
        EXPORT_PATH,
        WS_PATH,
    },
    merman_core::keys::Keymap,
    merman_files::{
        config,
        load_document,
    },
    merman_server::{
        history,
        static_response,
        workspace::{
            WorkspaceArgs,
            WorkspacePlugins,
            workspace_new,
            workspace_ws,
        },
    },
    std::{
        path::PathBuf,
        sync::Arc,
    },
    tao::{
        event::{
            Event,
            WindowEvent,
        },
        event_loop::{
            ControlFlow,
            EventLoop,
        },
        window::WindowBuilder,
    },
    wry::WebViewBuilder,
};

fn main() {
    match (|| -> Result<(), loga::Error> {
        /// View a JSON source file using a merman3 syntax definition.
        #[derive(Aargvark)]
        struct Args {
            browser: Option<()>,
            /// Don't open the page in a browser
            no_open: Option<()>,
            port: Option<u16>,
            source: Option<PathBuf>,
        }

        let args = vark::<Args>();
        let cwd = std::env::current_dir().context("Error getting the working directory")?;
        let source = cwd.join(args.source.unwrap_or_else(|| cwd.clone()));
        if !source.exists() {
            return Err(loga::err_with("The source file doesn't exist", ea!(source = source.display())));
        }
        let source_abs =
            std::fs::canonicalize(
                &source,
            ).context_with("Error resolving the source file", ea!(source = source.display()))?;
        let file = if source_abs.is_dir() {
            None
        } else {
            Some(source_abs.clone())
        };
        let dir = match &file {
            Some(file) => {
                let cwd = std::fs::canonicalize(&cwd).context("Error resolving the working directory")?;
                if !file.starts_with(&cwd) {
                    return Err(
                        loga::err_with(
                            "The source file must be inside the working directory",
                            ea!(source = file.display(), dir = cwd.display()),
                        ),
                    );
                }
                cwd
            },
            None => source_abs.clone(),
        };
        let config = config::config_load(&dir, &cwd)?;
        if let Err(errors) = Keymap::keymap_resolve(&config.keys) {
            return Err(
                loga::agg_err_with(
                    "Errors in key bindings",
                    errors.0.into_iter().map(|e| loga::err(e.to_string())).collect(),
                    ea!(config_files = config.config_files()),
                ),
            );
        }
        let demo = args.browser.is_some();
        let html = if demo {
            /// Make JSON safe to embed in a `<script>` element.
            fn embed_json(json: &str) -> String {
                return json.replace("</", "<\\/").replace("<!--", "<\\u0021--");
            }

            let Some(source) = &file else {
                return Err(
                    loga::err_with(
                        "The demo shows one file, so it needs a file to show",
                        ea!(source = source_abs.display()),
                    ),
                );
            };
            let loaded = load_document(&config, source)?;
            let (syntax_text, source_text, document) = (loaded.syntax_text, loaded.source_text, loaded.document);
            eprintln!("Matched {} atoms", document.atoms.len());
            include_str!("../static/demo.html")
                .replace("__MERMAN_SYNTAX__", &embed_json(&syntax_text))
                .replace("__MERMAN_SOURCE__", &embed_json(&source_text))
                .replace("__MERMAN_KEYS__", &embed_json(&serde_json::to_string(&config.keys).unwrap()))
                .replace("__MERMAN_THEME__", &embed_json(&serde_json::to_string(&config.theme).unwrap()))
        } else {
            include_str!("../static/ide.html").to_string()
        };
        let log = loga::Log::new_root(loga::INFO);
        let rt =
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .context("Error starting async runtime")?;
        let base_dirs = directories::BaseDirs::new().context("Error finding the home directory")?;
        let locations_dir = base_dirs.cache_dir().join("merman").join("locations");
        let locations = rt.block_on(merman_server::locations_open(&locations_dir))?;
        let dir_escaped = dir.to_string_lossy().chars().map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                return c.to_string();
            }
            return format!("%{:02X}", c as u32);
        }).collect::<String>();
        let listener =
            rt
                .block_on(tokio::net::TcpListener::bind(("127.0.0.1", args.port.unwrap_or(0))))
                .context("Error binding port")?;
        let url = format!("http://{}/", listener.local_addr().context("Error getting listen address")?);
        let history =
            history::history_open(
                &base_dirs.data_local_dir().join("merman").join("history.sqlite"),
                Box::new(|_| { }),
            )?;
        let workspace = rt.block_on(async {
            return workspace_new(WorkspaceArgs {
                ai_sandbox: merman_server::ai::AiSandbox::ai_sandbox_host(),
                ai_logs: base_dirs.data_local_dir().join("merman").join("ai").join(&dir_escaped),
                api_url: url.clone(),
                config: Arc::new(config),
                dir: dir,
                file: file,
                history: history,
                langserver_logs: base_dirs.data_local_dir().join("merman").join("langserver").join(&dir_escaped),
                locations: locations,
                log: log.clone(),
                plugins: WorkspacePlugins::Own,
            });
        })?;
        let html = Arc::new(html.into_bytes());
        eprintln!("Serving at {} (ctrl-c to stop)", url);
        let serve = {
            let workspace = workspace.clone();
            async move {
                loop {
                    let (stream, _) = match listener.accept().await {
                        Ok(x) => x,
                        Err(e) => {
                            log.log(loga::DEBUG, format!("Error accepting connection: {}", e));
                            continue;
                        },
                    };
                    let workspace = workspace.clone();
                    let html = html.clone();
                    let log = log.clone();
                    tokio::spawn(async move {
                        let service = service_fn(|mut req: Request<Incoming>| {
                            let workspace = workspace.clone();
                            let html = html.clone();
                            return async move {
                                let response: Response<Body> = async {
                                    if req.uri().path() == WS_PATH && hyper_tungstenite::is_upgrade_request(&req) {
                                        return workspace_ws(&workspace, &mut req);
                                    }
                                    let path = req.uri().path().trim_end_matches('/').to_string();
                                    if path == API_PATH {
                                        let body = match req.into_body().collect().await {
                                            Ok(b) => b.to_bytes(),
                                            Err(e) => return response_400(
                                                format!("Error reading request body: {}", e),
                                            ),
                                        };
                                        return workspace.workspace_api(&body).await;
                                    }
                                    if let Some(rest) = path.strip_prefix(EXPORT_PATH) {
                                        return workspace.workspace_export(rest).await;
                                    }
                                    if path.is_empty() {
                                        return response_200_html(html.to_vec());
                                    }
                                    return static_response(&path).unwrap_or_else(response_404);
                                }.await;
                                return Ok(response) as Result<_, std::convert::Infallible>;
                            };
                        });
                        if let Err(e) =
                            hyper::server::conn::http1::Builder::new()
                                .serve_connection(TokioIo::new(stream), service)
                                .with_upgrades()
                                .await {
                            log.log(loga::DEBUG, format!("Error serving connection: {}", e));
                        }
                    });
                }
            }
        };
        if args.no_open.is_some() || demo {
            if args.no_open.is_none() {
                if let Err(e) = open::that_detached(&url) {
                    eprintln!("Error opening browser: {}", e);
                }
            }
            rt.block_on(async {
                tokio::select!{
                    _ = serve => {
                    },
                    _ = tokio:: signal:: ctrl_c() => {
                        workspace.workspace_shutdown().await;
                    },
                }
            });
            return Ok(());
        }
        rt.spawn(serve);
        let title =
            format!(
                "{} - merman",
                source_abs
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| source_abs.display().to_string())
            );
        {
            let event_loop = {
                let hook = std::panic::take_hook();
                std::panic::set_hook(Box::new(|_| { }));
                let res = std::panic::catch_unwind(|| EventLoop::new());
                std::panic::set_hook(hook);
                res.map_err(
                    |_| loga::err(
                        "Error opening a window (is a display available?) - try viewing in a browser with --browser",
                    ),
                )
            }?;
            let window =
                WindowBuilder::new().with_title(&title).build(&event_loop).context("Error creating window")?;
            let builder =
                WebViewBuilder::new().with_url(&url).with_initialization_script("window.mermanWebview = true;");
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "ios", target_os = "android"))]
            let _webview = builder.build(&window).context("Error creating webview")?;
            #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "ios", target_os = "android")))]
            let _webview = {
                use {
                    tao::platform::unix::WindowExtUnix,
                    wry::WebViewBuilderExtUnix,
                };

                let vbox = window.default_vbox().context("Window has no gtk container to put the webview in")?;
                builder.build_gtk(vbox).context("Error creating webview")?
            };
            event_loop.run(move |event, _, control_flow| {
                *control_flow = ControlFlow::Wait;
                if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event {
                    rt.block_on(workspace.workspace_shutdown());
                    *control_flow = ControlFlow::Exit;
                }
            })
        }
    })() {
        Ok(_) => (),
        Err(e) => loga::fatal(e),
    }
}
