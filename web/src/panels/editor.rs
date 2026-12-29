use {
    base64::Engine,
    crate::{
        lang::Lang,
        panels::{
            Panel,
            PanelChange,
            PanelReference,
            PanelResult,
            panel_key_stroke,
        },
        presentation::presentation_panel_editor,
    },
    merman_api::{
        EXPORT_PATH,
        ExportOpen,
        ExportOpenLocal,
        ExportOpenPlugin,
        ReqDocEdit,
        ReqDocOpen,
        ReqDocStep,
        ReqDocSync,
        ReqDocWrite,
        ReqFileRead,
        ReqFileWrite,
        ReqFlush,
        ReqLangExportOpen,
        ReqLangExportRead,
        ReqLangFlush,
    },
    merman_core::{
        direction::DirectionConvert,
        keys::{
            Action,
            KeyResolve,
            KeyStroke,
            Keymap,
        },
        spec::SpecDirection,
    },
    merman_langserver::CompileError,
    rooting::El,
    std::{
        any::Any,
        cell::{
            Cell,
            RefCell,
        },
        rc::{
            Rc,
            Weak,
        },
    },
    wasm_bindgen::{
        JsCast,
        JsValue,
        closure::Closure,
    },
    wasm_bindgen_futures::JsFuture,
    web_sys::{
        KeyboardEvent,
        MouseEvent,
    },
};

struct Doc {
    editor: String,
    path: String,
    revision: u64,
}

fn editor_call(state: &State, name: &str, args: &[JsValue]) -> Option<JsValue> {
    let function = {
        let instance = state.instance.borrow();
        let exports = &instance.as_ref()?.exports;
        match js_sys::Reflect::get(exports, &JsValue::from_str(name))
            .ok()
            .and_then(|f| f.dyn_into::<js_sys::Function>().ok()) {
            Some(function) => function,
            None => {
                drop(instance);
                editor_status(state, &format!("The editor has no export {}", name));
                *state.instance.borrow_mut() = None;
                return None;
            },
        }
    };
    let array = js_sys::Array::new();
    for arg in args {
        array.push(arg);
    }
    match function.apply(&JsValue::NULL, &array) {
        Ok(value) => return Some(value),
        Err(e) => {
            editor_status(state, &format!("{} failed: {:?}", name, e));
            *state.instance.borrow_mut() = None;
            return None;
        },
    }
}

fn editor_deliver(state: &State, bytes: &[u8]) -> Option<i32> {
    let ptr =
        editor_call(state, "alloc", &[JsValue::from_f64(bytes.len() as f64)])
            .and_then(|p| p.as_f64())
            .map(|p| p as i32)?;
    let instance = state.instance.borrow();
    let instance = instance.as_ref()?;
    editor_memory_view(state, instance, ptr, bytes.len() as i32)?.copy_from(bytes);
    return Some(ptr);
}

fn editor_doc_contents(state: &State) -> Option<Vec<u8>> {
    let ptr = editor_call(state, "doc_ptr", &[])?.as_f64()? as i32;
    let len = editor_call(state, "doc_len", &[])?.as_f64()? as i32;
    return editor_memory_read(state, ptr, len);
}

fn editor_doc_sync(state: &Rc<State>, force: bool) {
    let Some((path, revision)) = state.doc.borrow().as_ref().map(|d| (d.path.clone(), d.revision)) else {
        return;
    };
    wasm_bindgen_futures::spawn_local({
        let client = state.lang.client.clone();
        let state: Weak<State> = Rc::downgrade(state);
        async move {
            let response = client.client_send(ReqDocSync {
                path: path,
                revision: if force {
                    None
                } else {
                    Some(revision)
                },
            }).await;
            let Some(state) = state.upgrade() else {
                return;
            };
            let response = match response {
                Ok(response) => response,
                Err(e) => {
                    editor_status(&state, &e);
                    return;
                },
            };
            if let Some(doc) = state.doc.borrow_mut().as_mut() {
                doc.revision = response.revision;
            }
            let Some(contents) = response.contents_base64 else {
                return;
            };
            let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(contents) else {
                editor_status(&state, "Error decoding the document's base64");
                return;
            };
            let Some(ptr) = editor_deliver(&state, &bytes) else {
                return;
            };
            editor_call(&state, "on_doc", &[JsValue::from_f64(ptr as f64), JsValue::from_f64(bytes.len() as f64)]);
        }
    });
    return;
}

fn editor_flush(state: &Rc<State>, path: String) {
    wasm_bindgen_futures::spawn_local({
        let client = state.lang.client.clone();
        let state: Weak<State> = Rc::downgrade(state);
        async move {
            let flushed = client.client_send(ReqFlush {
                client: client.id.to_string(),
                path: path,
            }).await;
            if let Err(e) = flushed {
                if let Some(state) = state.upgrade() {
                    editor_status(&state, &e);
                }
                return;
            }
            if let Err(e) = client.client_send(ReqLangFlush {}).await {
                if let Some(state) = state.upgrade() {
                    editor_status(&state, &e);
                }
            }
        }
    });
    return;
}

fn editor_memory_read(state: &State, ptr: i32, len: i32) -> Option<Vec<u8>> {
    let instance = state.instance.borrow();
    let instance = instance.as_ref()?;
    return Some(editor_memory_view(state, instance, ptr, len)?.to_vec());
}

/// A view of the editor's memory at `ptr` for `len` bytes; a region outside the
/// memory (the editor's bug) is reported and none.
fn editor_memory_view(state: &State, instance: &Instance, ptr: i32, len: i32) -> Option<js_sys::Uint8Array> {
    let buffer: js_sys::ArrayBuffer = instance.memory.buffer().unchecked_into();
    if ptr < 0 || len < 0 || (ptr as u64) + (len as u64) > buffer.byte_length() as u64 {
        editor_status(state, &format!("The editor passed a memory region outside its memory ({}, {})", ptr, len));
        return None;
    }
    return Some(js_sys::Uint8Array::new_with_byte_offset_and_length(&buffer, ptr as u32, len as u32));
}

fn editor_node_deliver(state: &State) {
    let EditorTarget::Node(node) = &state.target else {
        return;
    };
    if state.instance.borrow().is_none() {
        return;
    }
    let Some(bytes) = (node.node_get)() else {
        editor_status(state, "The node is gone");
        return;
    };
    let Some(ptr) = editor_deliver(state, &bytes) else {
        return;
    };
    editor_call(state, "on_doc", &[JsValue::from_f64(ptr as f64), JsValue::from_f64(bytes.len() as f64)]);
    return;
}

fn editor_refresh(state: &Rc<State>) {
    /// The path of the file `name` beside the editor's module; a name reaching outside
    /// the module's directory (a path separator, `.`, `..`) is reported and none.
    fn editor_target_file(state: &State, name: &str) -> Option<String> {
        if name.is_empty() || name.contains('/') || name.contains('\\') || name == "." || name == ".." {
            editor_status(state, &format!("The editor named a file outside its working directory: {}", name));
            return None;
        }
        let parent = state.path.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
        return Some(format!("{}/{}", parent, name));
    }

    fn editor_string(state: &State, ptr: i32, len: i32) -> Option<String> {
        return Some(String::from_utf8_lossy(&editor_memory_read(state, ptr, len)?).into_owned());
    }

    fn editor_fs_done(state: &State, req: i32, result: Result<Vec<u8>, String>) {
        let (status, ptr, len) = match result {
            Ok(bytes) if bytes.is_empty() => (0, 0, 0),
            Ok(bytes) => match editor_deliver(state, &bytes) {
                Some(ptr) => (0, ptr, bytes.len() as i32),
                None => return,
            },
            Err(_) => (1, 0, 0),
        };
        editor_call(
            state,
            "on_fs",
            &[
                JsValue::from_f64(req as f64),
                JsValue::from_f64(status as f64),
                JsValue::from_f64(ptr as f64),
                JsValue::from_f64(len as f64),
            ],
        );
        return;
    }

    let (program_version, export) = match &state.program {
        EditorProgram::Module(path) => {
            let Some(program) = state.lang.lang_export(path) else {
                if state.loaded.get().is_none() {
                    editor_status(state, "Waiting for the editor's build");
                }
                return;
            };
            (program.ended_ms, ExportOpen::Local(ExportOpenLocal {
                import_state: program.import_state,
                server: program.server,
                source: program.source,
            }))
        },
        EditorProgram::Plugin(id) => {
            let Some(version) = state.lang.lang_plugin_version(id, &state.path) else {
                if state.loaded.get().is_none() {
                    editor_status(state, "The plugin isn't registered or isn't enabled in this project");
                }
                return;
            };
            (version, ExportOpen::Plugin(ExportOpenPlugin { id: id.clone() }))
        },
    };
    let target_ended_ms = match state.target {
        EditorTarget::Export => match state.lang.lang_export(&state.path) {
            Some(export) => export.ended_ms,
            None => {
                if state.loaded.get().is_none() {
                    editor_status(state, "Waiting for the export's build");
                }
                return;
            },
        },
        EditorTarget::File | EditorTarget::Module | EditorTarget::Node(_) => 0,
    };
    let loaded = (program_version, target_ended_ms);
    if state.loaded.get() == Some(loaded) {
        return;
    }
    state.loaded.set(Some(loaded));
    editor_stop(state);
    editor_status(state, "Loading");
    let files = match &state.program {
        EditorProgram::Module(_) => "files/",
        EditorProgram::Plugin(_) => "editor/files/",
    };
    let open = ReqLangExportOpen { export: export };
    let imports = js_sys::Object::new();
    let mut closures: Vec<Box<dyn Any>> = vec![];
    let define = |name: &str, function: &JsValue| {
        js_sys::Reflect::set(&imports, &JsValue::from_str(name), function).unwrap();
    };
    {
        let state: Weak<State> = Rc::downgrade(state);
        let closure = Closure::wrap(Box::new(move |req: i32, ptr: i32, len: i32| {
            let Some(state) = state.upgrade() else {
                return;
            };
            if matches!(state.target, EditorTarget::Node(_)) {
                editor_fs_done(&state, req, Err("a node has no files".to_string()));
                return;
            }
            if matches!(state.target, EditorTarget::Export) {
                let Some((name, export)) =
                    editor_string(&state, ptr, len).zip(state.lang.lang_export(&state.path)) else {
                        editor_fs_done(&state, req, Err("bad path".to_string()));
                        return;
                    };
                wasm_bindgen_futures::spawn_local({
                    let client = state.lang.client.clone();
                    let state: Weak<State> = Rc::downgrade(&state);
                    async move {
                        let result = match client.client_send(ReqLangExportRead {
                            import_state: export.import_state,
                            path: name.split('/').map(|s| s.to_string()).collect(),
                            server: export.server,
                            source: export.source,
                        }).await {
                            Ok(resp) => base64::engine::general_purpose::STANDARD
                                .decode(resp.bytes_base64)
                                .map_err(|e| format!("Error decoding the export file's base64: {}", e)),
                            Err(e) => Err(e),
                        };
                        let Some(state) = state.upgrade() else {
                            return;
                        };
                        editor_fs_done(&state, req, result);
                    }
                });
                return;
            }
            let Some(path) = editor_string(&state, ptr, len).and_then(|n| editor_target_file(&state, &n)) else {
                editor_fs_done(&state, req, Err("bad path".to_string()));
                return;
            };
            wasm_bindgen_futures::spawn_local({
                let client = state.lang.client.clone();
                let state: Weak<State> = Rc::downgrade(&state);
                async move {
                    let result = match client.client_send(ReqFileRead { path: path }).await {
                        Ok(resp) => base64::engine::general_purpose::STANDARD
                            .decode(resp.bytes_base64)
                            .map_err(|e| format!("Error decoding the file's base64: {}", e)),
                        Err(e) => Err(e),
                    };
                    let Some(state) = state.upgrade() else {
                        return;
                    };
                    editor_fs_done(&state, req, result);
                }
            });
        }) as Box<dyn FnMut(i32, i32, i32)>);
        define("fs_read", closure.as_ref());
        closures.push(Box::new(closure));
    }
    {
        let state: Weak<State> = Rc::downgrade(state);
        let closure = Closure::wrap(Box::new(move |req: i32, path_ptr: i32, path_len: i32, ptr: i32, len: i32| {
            let Some(state) = state.upgrade() else {
                return;
            };
            if matches!(state.target, EditorTarget::Node(_)) {
                editor_fs_done(&state, req, Err("a node has no files".to_string()));
                return;
            }
            if matches!(state.target, EditorTarget::Export) {
                editor_fs_done(&state, req, Err("an export is read only".to_string()));
                return;
            }
            let Some((path, bytes)) =
                editor_string(&state, path_ptr, path_len)
                    .and_then(|n| editor_target_file(&state, &n))
                    .and_then(|path| Some((path, editor_memory_read(&state, ptr, len)?))) else {
                    editor_fs_done(&state, req, Err("bad path".to_string()));
                    return;
                };
            wasm_bindgen_futures::spawn_local({
                let client = state.lang.client.clone();
                let state: Weak<State> = Rc::downgrade(&state);
                async move {
                    let result = client.client_send(ReqFileWrite {
                        client: client.id.to_string(),
                        bytes_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
                        path: path.clone(),
                    }).await;
                    let Some(state) = state.upgrade() else {
                        return;
                    };
                    if result.is_ok() {
                        editor_flush(&state, path);
                    }
                    editor_fs_done(&state, req, result.map(|_| vec![]));
                }
            });
        }) as Box<dyn FnMut(i32, i32, i32, i32, i32)>);
        define("fs_write", closure.as_ref());
        closures.push(Box::new(closure));
    }
    {
        let state: Weak<State> = Rc::downgrade(state);
        let closure = Closure::wrap(Box::new(move |name_ptr: i32, name_len: i32, key_ptr: i32, key_len: i32| {
            let Some(state) = state.upgrade() else {
                return;
            };
            if let EditorTarget::Node(_) = &state.target {
                editor_node_deliver(&state);
                return;
            }
            let Some((path, key)) =
                editor_string(&state, name_ptr, name_len)
                    .and_then(|n| if matches!(state.target, EditorTarget::File) {
                        Some(state.path.clone())
                    } else {
                        editor_target_file(&state, &n)
                    })
                    .and_then(|path| Some((path, editor_string(&state, key_ptr, key_len)?))) else {
                    return;
                };
            let request = ReqDocOpen {
                editor: format!("{}#{}", state.program.editor_program_key(), key),
                path: path,
            };
            wasm_bindgen_futures::spawn_local({
                let client = state.lang.client.clone();
                let state: Weak<State> = Rc::downgrade(&state);
                async move {
                    let (editor, path) = (request.editor.clone(), request.path.clone());
                    let response = client.client_send(request).await;
                    let Some(state) = state.upgrade() else {
                        return;
                    };
                    let response = match response {
                        Ok(response) => response,
                        Err(e) => {
                            editor_status(&state, &e);
                            return;
                        },
                    };
                    *state.doc.borrow_mut() = Some(Doc {
                        editor: editor,
                        path: path,
                        revision: response.revision,
                    });
                    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(response.contents_base64) else {
                        editor_status(&state, "Error decoding the document's base64");
                        return;
                    };
                    let Some(ptr) = editor_deliver(&state, &bytes) else {
                        return;
                    };
                    editor_call(
                        &state,
                        "on_doc",
                        &[JsValue::from_f64(ptr as f64), JsValue::from_f64(bytes.len() as f64)],
                    );
                }
            });
        }) as Box<dyn FnMut(i32, i32, i32, i32)>);
        define("doc_open", closure.as_ref());
        closures.push(Box::new(closure));
    }
    {
        let state: Weak<State> = Rc::downgrade(state);
        let closure = Closure::wrap(Box::new(move |ptr: i32, len: i32| {
            let Some(state) = state.upgrade() else {
                return;
            };
            let Some(level) = editor_memory_read(&state, ptr, len) else {
                return;
            };
            let Some(contents) = editor_doc_contents(&state) else {
                return;
            };
            if let EditorTarget::Node(node) = &state.target {
                if let Err(e) = (node.node_set)(&contents) {
                    editor_status(&state, &e);
                }
                return;
            }
            let Some(request) = state.doc.borrow().as_ref().map(|doc| ReqDocEdit {
                client: state.lang.client.id.to_string(),
                contents_base64: base64::engine::general_purpose::STANDARD.encode(contents),
                editor: doc.editor.clone(),
                level_base64: base64::engine::general_purpose::STANDARD.encode(level),
                path: doc.path.clone(),
                revision: doc.revision,
            }) else {
                editor_status(&state, "The editor edited a document before opening one");
                return;
            };
            wasm_bindgen_futures::spawn_local({
                let client = state.lang.client.clone();
                let state: Weak<State> = Rc::downgrade(&state);
                async move {
                    let response = client.client_send(request).await;
                    let Some(state) = state.upgrade() else {
                        return;
                    };
                    match response {
                        Ok(response) if response.accepted => {
                            let path = state.doc.borrow_mut().as_mut().map(|doc| {
                                doc.revision = response.revision;
                                return doc.path.clone();
                            });
                            if let Some(path) = path {
                                editor_flush(&state, path);
                            }
                        },
                        Ok(_) => editor_doc_sync(&state, true),
                        Err(e) => editor_status(&state, &e),
                    }
                }
            });
        }) as Box<dyn FnMut(i32, i32)>);
        define("doc_edit", closure.as_ref());
        closures.push(Box::new(closure));
    }
    {
        let state: Weak<State> = Rc::downgrade(state);
        let closure = Closure::wrap(Box::new(move |ptr: i32, len: i32| {
            let Some(state) = state.upgrade() else {
                return;
            };
            let Some(text) = editor_string(&state, ptr, len) else {
                return;
            };
            web_sys::console::log_1(&JsValue::from_str(&text));
        }) as Box<dyn FnMut(i32, i32)>);
        define("log", closure.as_ref());
        closures.push(Box::new(closure));
    }
    let host = js_sys::Object::new();
    js_sys::Reflect::set(&host, &JsValue::from_str("imports"), &imports).unwrap();
    {
        let state: Weak<State> = Rc::downgrade(state);
        let closure = Closure::wrap(Box::new(move |instance: JsValue| {
            let Some(state) = state.upgrade() else {
                return;
            };

            // a wasm instance's exports object has a null prototype, so `dyn_into::<Object>`
            // (an `instanceof` check) refuses it: it is an object all the same
            let Ok(exports) = js_sys::Reflect::get(&instance, &JsValue::from_str("exports")) else {
                editor_status(&state, "The editor's wasm instance has no exports");
                return;
            };
            let exports: js_sys::Object = exports.unchecked_into();
            let Some(memory) =
                js_sys::Reflect::get(&exports, &JsValue::from_str("memory"))
                    .ok()
                    .and_then(|m| m.dyn_into::<js_sys::WebAssembly::Memory>().ok()) else {
                    editor_status(&state, "The editor's wasm doesn't export its memory");
                    return;
                };
            *state.instance.borrow_mut() = Some(Instance {
                exports: exports,
                memory: memory,
            });
        }) as Box<dyn FnMut(JsValue)>);
        js_sys::Reflect::set(&host, &JsValue::from_str("attach"), closure.as_ref()).unwrap();
        closures.push(Box::new(closure));
    }
    *state.closures.borrow_mut() = closures;
    let opts = js_sys::Object::new();
    js_sys::Reflect::set(&opts, &JsValue::from_str("root"), &state.root.raw()).unwrap();
    js_sys::Reflect::set(&opts, &JsValue::from_str("host"), &host).unwrap();
    wasm_bindgen_futures::spawn_local({
        let client = state.lang.client.clone();
        let state: Weak<State> = Rc::downgrade(state);
        async move {
            let started: Result<(), String> = async {
                // the export's files are served under an id the server mints for this open
                let base = format!("{}{}/{}", client.client_url(EXPORT_PATH), client.client_send(open).await?.id, files);
                js_sys::Reflect::set(
                    &opts,
                    &JsValue::from_str("wasm"),
                    &JsValue::from_str(&format!("{}main.wasm", base)),
                ).unwrap();

                // `import()` is syntax, not a function wasm-bindgen can bind: a JS function
                // wrapping it
                let import = js_sys::Function::new_with_args("url", "return import(url);");
                let module =
                    JsFuture::from(
                        import
                            .call1(&JsValue::NULL, &JsValue::from_str(&format!("{}main.js", base)))
                            .map_err(|e| format!("Error importing the editor: {:?}", e))?
                            .dyn_into::<js_sys::Promise>()
                            .map_err(|e| format!("Error importing the editor: {:?}", e))?,
                    )
                        .await
                        .map_err(|e| format!("Error importing the editor: {:?}", e))?;
                let start =
                    js_sys::Reflect::get(&module, &JsValue::from_str("start"))
                        .ok()
                        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
                        .ok_or_else(|| "The editor's main.js doesn't export start".to_string())?;
                JsFuture::from(
                    start
                        .call1(&JsValue::NULL, &opts)
                        .map_err(|e| format!("Error starting the editor: {:?}", e))?
                        .dyn_into::<js_sys::Promise>()
                        .map_err(|e| format!("Error starting the editor: {:?}", e))?,
                )
                    .await
                    .map_err(|e| format!("Error starting the editor: {:?}", e))?;
                return Ok(());
            }.await;
            let Some(state) = state.upgrade() else {
                return;
            };
            if state.loaded.get() != Some(loaded) {
                // a newer export's load replaced this one
                return;
            }
            match started {
                Ok(()) => editor_status(&state, ""),
                Err(e) => editor_status(&state, &e),
            }
        }
    });
    return;
}

fn editor_status(state: &State, text: &str) {
    state.status.ref_text(text);
    return;
}

fn editor_stop(state: &State) {
    if state.instance.borrow().is_some() {
        editor_call(state, "stop", &[]);
    }
    *state.instance.borrow_mut() = None;
    *state.doc.borrow_mut() = None;
    state.closures.borrow_mut().clear();
    state.root.ref_clear();
    return;
}

#[derive(Clone)]
pub struct EditorNode {
    pub node_get: Rc<dyn Fn() -> Option<Vec<u8>>>,
    pub node_set: Rc<dyn Fn(&[u8]) -> Result<(), String>>,
}

pub struct EditorPanel(Rc<State>);

impl EditorPanel {
    pub fn editor_new(
        keys: Keymap,
        lang: Rc<Lang>,
        path: String,
        program: EditorProgram,
        target: EditorTarget,
    ) -> EditorPanel {
        let ret = presentation_panel_editor();
        ret.status.ref_text("Loading");
        let state = Rc::new(State {
            closures: RefCell::new(vec![]),
            doc: RefCell::new(None),
            element: ret.root,
            instance: RefCell::new(None),
            keys: keys,
            lang: lang,
            loaded: Cell::new(None),
            path: path,
            pending: RefCell::new(vec![]),
            program: program,
            root: ret.host,
            status: ret.status,
            target: target,
        });
        editor_refresh(&state);
        return EditorPanel(state);
    }

    pub fn editor_node_changed(&self) {
        editor_node_deliver(&self.0);
        return;
    }

    pub fn editor_plugins_changed(&self) {
        if let EditorProgram::Plugin(_) = &self.0.program {
            editor_refresh(&self.0);
        }
        return;
    }
}

impl Panel for EditorPanel {
    fn panel_attach(&self) -> El {
        return self.0.element.clone();
    }

    fn panel_changed(&self, path: &str) -> Option<PanelChange> {
        if self.0.doc.borrow().as_ref().is_none_or(|doc| doc.path != path) {
            return None;
        }
        editor_doc_sync(&self.0, false);
        return Some(PanelChange::Handled);
    }

    fn panel_cursor_reference(&self) -> Option<String> {
        return None;
    }

    fn panel_detach(&self) {
        editor_stop(&self.0);
    }

    fn panel_editable(&self, _editable: bool) { }

    fn panel_focusable(&self) -> bool {
        return true;
    }

    fn panel_focused(&self, _focused: bool) { }

    fn panel_key(&self, e: &KeyboardEvent) -> PanelResult {
        let state = &self.0;
        let Some(stroke) =
            panel_key_stroke(e, DirectionConvert::new(SpecDirection::Right, SpecDirection::Down)) else {
                return PanelResult::Ignored;
            };
        let action = match state.keys.keymap_read(&mut state.pending.borrow_mut(), stroke, None, false) {
            KeyResolve::Unbound | KeyResolve::Type => return PanelResult::Ignored,
            KeyResolve::Pending => return PanelResult::Used,
            KeyResolve::Action(action) => action,
        };
        let redo = match action {
            Action::Undo => false,
            Action::Redo => true,
            Action::PanelExit => return PanelResult::Unused(Action::PanelExit),
            _ => return PanelResult::Ignored,
        };
        let Some(request) = state.doc.borrow().as_ref().map(|doc| ReqDocStep {
            client: state.lang.client.id.to_string(),
            editor: doc.editor.clone(),
            path: doc.path.clone(),
            redo: redo,
            revision: doc.revision,
        }) else {
            return PanelResult::Ignored;
        };
        wasm_bindgen_futures::spawn_local({
            let client = state.lang.client.clone();
            let state: Weak<State> = Rc::downgrade(state);
            async move {
                let response = client.client_send(request).await;
                let Some(state) = state.upgrade() else {
                    return;
                };
                let response = match response {
                    Ok(response) => response,
                    Err(e) => {
                        editor_status(&state, &e);
                        return;
                    },
                };
                let behind = state.doc.borrow().as_ref().is_some_and(|doc| doc.revision != response.revision);
                if let Some(doc) = state.doc.borrow_mut().as_mut() {
                    doc.revision = response.revision;
                }
                let Some(level) = response.level_base64 else {
                    if behind {
                        editor_doc_sync(&state, true);
                    }
                    return;
                };
                let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(level) else {
                    editor_status(&state, "Error decoding the level's base64");
                    return;
                };
                let Some(ptr) = editor_deliver(&state, &bytes) else {
                    return;
                };
                editor_call(
                    &state,
                    "on_level",
                    &[
                        JsValue::from_f64(ptr as f64),
                        JsValue::from_f64(bytes.len() as f64),
                        JsValue::from_f64(redo as i32 as f64),
                    ],
                );
                let Some(contents) = editor_doc_contents(&state) else {
                    return;
                };
                let Some(request) = state.doc.borrow().as_ref().map(|doc| ReqDocWrite {
                    client: state.lang.client.id.to_string(),
                    contents_base64: base64::engine::general_purpose::STANDARD.encode(contents),
                    path: doc.path.clone(),
                    revision: doc.revision,
                }) else {
                    return;
                };
                let client = state.lang.client.clone();
                let weak: Weak<State> = Rc::downgrade(&state);
                drop(state);
                let response = client.client_send(request).await;
                let Some(state) = weak.upgrade() else {
                    return;
                };
                match response {
                    Ok(response) if response.accepted => {
                        let path = state.doc.borrow_mut().as_mut().map(|doc| {
                            doc.revision = response.revision;
                            return doc.path.clone();
                        });
                        if let Some(path) = path {
                            editor_flush(&state, path);
                        }
                    },
                    Ok(_) => editor_doc_sync(&state, true),
                    Err(e) => editor_status(&state, &e),
                }
            }
        });
        return PanelResult::Used;
    }

    fn panel_lang_errors(&self, path: &str, _errors: &[CompileError]) {
        let state = &self.0;
        let program = match &state.program {
            EditorProgram::Module(program) => program == path,
            EditorProgram::Plugin(_) => false,
        };
        if program || (matches!(state.target, EditorTarget::Export) && path == state.path) {
            editor_refresh(state);
        }
        return;
    }

    fn panel_lang_nodes(
        &self,
        _path: &str,
        _nodes: &[crate::lang::LangNode],
        _lang: &std::rc::Rc<crate::lang::Lang>,
    ) {
    }

    fn panel_mouse(&self, _e: &MouseEvent) -> PanelResult {
        return PanelResult::Ignored;
    }

    fn panel_parent(&self) -> Option<String> {
        return None;
    }

    fn panel_path(&self) -> String {
        return self.0.path.clone();
    }

    fn panel_reference(&self) -> Option<PanelReference> {
        return None;
    }

    fn panel_select(&self, _location: &str) { }

    fn panel_selection(&self) -> Option<(bool, String)> {
        return None;
    }

    fn panel_size(&self) -> f64 {
        return 30.;
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum EditorProgram {
    Module(String),
    Plugin(String),
}

impl EditorProgram {
    pub fn editor_program_key(&self) -> &str {
        match self {
            EditorProgram::Module(path) => return path,
            EditorProgram::Plugin(id) => return id,
        }
    }
}

#[derive(Clone)]
pub enum EditorTarget {
    Export,
    File,
    Module,
    Node(EditorNode),
}

struct Instance {
    exports: js_sys::Object,
    memory: js_sys::WebAssembly::Memory,
}

struct State {
    closures: RefCell<Vec<Box<dyn Any>>>,
    doc: RefCell<Option<Doc>>,
    element: El,
    instance: RefCell<Option<Instance>>,
    keys: Keymap,
    lang: Rc<Lang>,
    loaded: Cell<Option<(i64, i64)>>,
    path: String,
    pending: RefCell<Vec<KeyStroke>>,
    program: EditorProgram,
    root: El,
    status: El,
    target: EditorTarget,
}

impl Drop for State {
    fn drop(&mut self) {
        editor_stop(self);
    }
}
