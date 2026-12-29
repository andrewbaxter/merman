/// <reference path="presentation.d.ts" />
// The cases index_test.html shows: every component from style.js in its states, with
// no, a little and a lot of made up data. The index on the left links to each case by
// its id in the url's hash, so a case can be opened, reloaded and screenshotted on its
// own.
"use strict";
{
  const p = window.mermanPresentation;

  // The theme the forge ships with (merman.json) and the default spacing, as the
  // editor would set them from its config.
  /** @type {{[k: string]: string}} */
  const themeVars = {
    "--merman-background": "#222222",
    "--merman-cursor-color": "#ffffff",
    "--merman-details-background": "#19191980",
    "--merman-invalid-color": "#ff8080",
    "--merman-font-family": "monospace",
    "--merman-font-size": "4mm",
    "--merman-error-mark-color": "#ff8080",
    "--merman-hover-color": "#888888",
    "--merman-icon-color": "#7f9cc6",
    "--merman-text-color": "#cacaca",
    "--merman-spacing-ai_input": "1mm",
    "--merman-spacing-ai_message_gap": "2mm",
    "--merman-spacing-details": "2mm",
    "--merman-spacing-error": "4mm",
    "--merman-spacing-inline_gap": "1.5mm",
    "--merman-spacing-list": "3mm",
    "--merman-spacing-list_indent": "6mm",
    "--merman-spacing-panel": "3mm",
    "--merman-spacing-row_converse": "0.8mm",
    "--merman-spacing-row_transverse": "0.25mm",
    "--merman-spacing-status": "5mm",
    "--merman-spacing-toolbar_gap": "2mm",
    "--merman-style-keyword-color": "#e66ea5",
    "--merman-style-identifier-color": "#d8c3ff",
    "--merman-style-literal-color": "#79bf97",
    "--merman-style-string-color": "#f79578",
    "--merman-style-ai_user-color": "#d8c3ff",
    "--merman-style-ai_assistant-color": "#cacaca",
    "--merman-style-ai_heading-color": "#ffb86c",
    "--merman-style-ai_code-color": "#79bf97",
    "--merman-style-ai_link-color": "#7dd4fb",
    "--merman-style-ai_error-color": "#ff8080",
  };
  for (const [name, value] of Object.entries(themeVars)) {
    document.documentElement.style.setProperty(name, value);
  }
  p.themeRoot({ root: document.documentElement, embed: false });

  // Panel widths are what each panel asks the editor for, in cm.
  const width = { list: 10, narrow: 8, prompt: 12, wide: 30 };

  /** @typedef {{ el: HTMLElement, size: number, focused: boolean }} CasePanel */
  /** @typedef {{ kind: "panels", panels: CasePanel[] } | { kind: "page", el: HTMLElement } | { kind: "app", el: HTMLElement, row: HTMLElement, status: HTMLElement, panels: CasePanel[] }} CaseView */
  /** @typedef {{ group: string, id: string, title: string, build: () => CaseView }} Case */

  /** @type {Case[]} */
  const cases = [];
  /** @type {(group: string, id: string, title: string, build: () => CaseView) => void} */
  const add = (group, id, title, build) => {
    cases.push({ group: group, id: id, title: title, build: build });
  };
  /** @type {(size: number, focused: boolean, el: HTMLElement) => CaseView} */
  const one = (size, focused, el) => ({ kind: "panels", panels: [{ el: el, size: size, focused: focused }] });

  /** @typedef {{ icon?: Icon, spans?: ListSpan[], text: string, marks?: ListMark[], faded?: boolean, error?: boolean, children?: Row[] }} Row */
  /** @type {(args: { toolbar?: ToolbarButton[], question?: string, details?: string[], rows: Row[], selected?: number }) => HTMLElement} */
  const list = (args) => {
    const panel = p.panelList({
      toolbar: args.toolbar === undefined ? undefined : p.toolbar({ buttons: args.toolbar }).root,
      question: args.question,
      details: args.details ?? [],
    });
    // Rows are numbered for `selected` as the list numbers them: each row, then the rows nested under it.
    let next = 0;
    /** @type {(row: Row) => HTMLElement} */
    const draw = (row) => {
      const index = next;
      next += 1;
      return p.listRow({
        icon: row.icon,
        spans: row.spans ?? [],
        text: row.text,
        marks: row.marks ?? [],
        faded: row.faded ?? false,
        error: row.error ?? false,
        selected: args.selected === index,
        children: (row.children ?? []).map(draw),
      }).root;
    };
    panel.rows.append(...args.rows.map(draw));
    return panel.root;
  };
  /** @type {<T>(count: number, make: (i: number) => T) => T[]} */
  const many = (count, make) => Array.from({ length: count }, (_, i) => make(i));

  // Filesystem pane ///////////////////////////////////////////////////////////////

  /** @type {Row[]} */
  const filesystemFew = [
    { icon: "folder", text: "builders" },
    { icon: "folder", text: "tests" },
    { icon: "blank", text: "app.atz", marks: [{ icon: "star", title: "A root: the language server builds this file" }] },
    { icon: "blank", text: "http.atz" },
    { icon: "blank", text: "old_parser.atz", faded: true },
    { icon: "blank", text: "README.md" },
  ];
  /** @type {ToolbarButton[]} */
  const filesystemToolbar = [
    { icon: "note_add", title: "New file" },
    { icon: "create_new_folder", title: "New folder" },
    { icon: "drive_file_rename_outline", title: "Rename the selected file or folder" },
    { icon: "delete", title: "Delete the selected file or folder" },
  ];
  add("Filesystem", "filesystem-empty", "An empty directory", () =>
    one(width.list, true, list({ toolbar: filesystemToolbar, rows: [] })),
  );
  add("Filesystem", "filesystem-few", "A few entries, a root and an unbuilt file, focused", () =>
    one(width.list, true, list({ toolbar: filesystemToolbar, rows: filesystemFew, selected: 2 })),
  );
  add("Filesystem", "filesystem-unfocused", "A few entries, not focused", () =>
    one(width.list, false, list({ toolbar: filesystemToolbar, rows: filesystemFew })),
  );
  add("Filesystem", "filesystem-read-only", "Read only (a project's code, or Claude is working): no toolbar", () =>
    one(width.list, true, list({ rows: filesystemFew, selected: 2 })),
  );
  add("Filesystem", "filesystem-rename", "Renaming the selected file", () => ({
    kind: "panels",
    panels: [
      { el: list({ toolbar: filesystemToolbar, rows: filesystemFew, selected: 3 }), size: width.list, focused: false },
      {
        el: p.panelPrompt({ title: "Rename", initial: "http.atz", secret: false }).root,
        size: width.prompt,
        focused: true,
      },
    ],
  }));
  add("Filesystem", "filesystem-delete", "Confirming a folder's deletion", () => ({
    kind: "panels",
    panels: [
      { el: list({ toolbar: filesystemToolbar, rows: filesystemFew, selected: 0 }), size: width.list, focused: false },
      {
        el: list({
          question: "Delete the folder builders and everything in it?",
          rows: [{ icon: "blank", text: "Keep it" }, { icon: "delete", text: "Delete it" }],
          selected: 1,
        }),
        size: width.list,
        focused: true,
      },
    ],
  }));
  add("Filesystem", "filesystem-many", "Hundreds of entries, scrolled to the selection", () =>
    one(
      width.list,
      true,
      list({
        toolbar: filesystemToolbar,
        rows: many(300, (i) =>
          i < 20
            ? { icon: "folder", text: `module_${i}` }
            : {
                icon: "blank",
                text: `generated_file_with_a_long_name_${i}.atz`,
                faded: i % 7 === 0,
                marks: i % 13 === 0 ? [{ icon: "star", title: "A root" }] : [],
              },
        ),
        selected: 4,
      }),
    ),
  );

  // Forge panes ///////////////////////////////////////////////////////////////////

  /** @type {ToolbarButton[]} */
  const projectsToolbar = [
    { icon: "add", title: "New project" },
    { icon: "logout", title: "Log out" },
  ];
  add("Forge projects", "projects", "Projects with a toolbar", () =>
    one(
      width.list,
      true,
      list({
        toolbar: projectsToolbar,
        rows: [
          { icon: "label", text: "Tags" },
          { icon: "public", text: "merman" },
          { icon: "blank", text: "alligatorus" },
          { icon: "blank", text: "ecosystem" },
          { icon: "settings", text: "Configuration" },
        ],
        selected: 1,
      }),
    ),
  );
  add("Forge projects", "projects-logged-out", "Logged out: no projects, toolbar", () =>
    one(
      width.list,
      true,
      list({
        toolbar: [{ icon: "login", title: "Log in" }],
        rows: [],
      }),
    ),
  );
  add("Forge project", "project", "Code, threads, history and settings, with a push toolbar", () =>
    one(
      width.list,
      true,
      list({
        toolbar: [{ icon: "cloud_upload", title: "Push the default branch to github" }],
        rows: [
          { icon: "folder", text: "Code" },
          { icon: "chat", text: "Threads" },
          { icon: "history", text: "History" },
          { icon: "settings", text: "Settings" },
        ],
        selected: 1,
      }),
    ),
  );
  add("Forge project", "project-logged-out", "Logged out: code and settings only", () =>
    one(
      width.list,
      true,
      list({
        rows: [
          { icon: "folder", text: "Code" },
          { icon: "settings", text: "Settings" },
        ],
      }),
    ),
  );
  add("Forge threads", "threads-many", "Hundreds of open and halted threads, some working, some blocked on sub-threads", () =>
    one(
      width.list,
      true,
      list({
        toolbar: [{ icon: "add", title: "New thread from the default branch" }],
        rows: many(250, (i) => ({
          icon: /** @type {Icon} */ (i % 4 === 3 ? "autorenew" : "blank"),
          faded: i % 4 === 3 || i % 3 === 1,
          text: `Change ${250 - i}: a thread title that goes on for a while`,
        })),
        selected: 0,
      }),
    ),
  );
  add("Forge history", "history", "Merged threads", () =>
    one(
      width.list,
      true,
      list({
        rows: many(37, (i) => ({
          icon: "done",
          text: `Change ${37 - i}`,
        })),
        selected: 0,
      }),
    ),
  );
  add("Forge settings", "settings", "Tags, visibility and plugins, with the visibility toolbar", () =>
    one(
      width.list,
      true,
      list({
        toolbar: [{ icon: "visibility", title: "Make the project public or private" }],
        rows: [
          { icon: "label", text: "Tags" },
          { icon: "public", text: "Public" },
          { icon: "extension", text: "Plugins" },
        ],
        selected: 1,
      }),
    ),
  );
  add("Forge settings", "settings-plugins", "A project's plugins: following the default, enabled here, disabled here", () =>
    one(
      width.list,
      true,
      list({
        toolbar: [
          {
            icon: "visibility_off",
            title: "Switch the selected plugin between enabled here, disabled here and the default",
          },
        ],
        rows: [
          { text: "Calligraphy: enabled by default" },
          { text: "Rendered page: enabled here, disabled by default" },
          { text: "Color swatch: disabled here, enabled by default", faded: true },
        ],
        selected: 1,
      }),
    ),
  );
  add("Forge thread", "thread", "Long explanation lines and a full toolbar", () =>
    one(
      width.list,
      true,
      list({
        toolbar: [
          { icon: "check_circle", title: "Checkpoint" },
          { icon: "edit", title: "Rename the thread" },
          { icon: "add", title: "Add a project to the thread" },
          { icon: "upload", title: "Merge the thread into its parent thread, or into main" },
          { icon: "pause", title: "Halt" },
        ],
        details: ["Rework the forge's project list"],
        rows: [
          { icon: "chat", text: "Claude" },
          { icon: "folder", text: "merman" },
          { icon: "folder", text: "alligatorus" },
          { icon: "code", text: "Changes" },
          { icon: "history", text: "Turns" },
          { icon: "arrow_back", text: "Parent" },
        ],
        selected: 0,
      }),
    ),
  );
  add("Forge tags", "tags", "Tag filter checkboxes", () =>
    one(
      width.list,
      true,
      list({
        rows: [
          { icon: "check_box", text: "Untagged" },
          { icon: "check_box", text: "compiler" },
          { icon: "check_box_outline_blank", text: "editor" },
          { icon: "check_box", text: "ecosystem" },
          { icon: "done_all", text: "All on" },
          { icon: "remove_done", text: "All off" },
        ],
        selected: 2,
      }),
    ),
  );

  // Workspace panes ///////////////////////////////////////////////////////////////

  add("Compile logs", "lang-empty", "Before any compile", () =>
    one(width.wide, true, list({ rows: [] })),
  );
  add("Compile logs", "lang-errors", "Logs, errors, and an error with a related location", () =>
    one(
      width.wide,
      true,
      list({
        rows: [
          { text: "Listening on port 8080" },
          { error: true, text: "Type mismatch: expected `int`, got `string`" },
          {
            error: true,
            text: "the module has compile errors",
            children: [{ text: "the imported module" }],
          },
          { error: true, text: "A very long error message that wraps past the width of the panel ".repeat(3) },
        ],
        selected: 3,
      }),
    ),
  );
  add("Compile logs", "lang-many", "Thousands of errors", () =>
    one(
      width.wide,
      true,
      list({
        rows: many(1000, (i) => ({ error: true, text: `Unknown name \`x${i}\`` })),
      }),
    ),
  );

  /** @type {(name: string) => ListSpan[]} */
  const preview = (name) => [
    { text: name, color: "var(--merman-style-keyword-color)", font: "monospace" },
    { text: " (", color: "var(--merman-text-color)", font: "monospace" },
    { text: "x", color: "var(--merman-style-identifier-color)", font: "monospace" },
    { text: ")", color: "var(--merman-text-color)", font: "monospace" },
  ];
  add("Gap choices", "choices-none", "Nothing matching", () =>
    one(width.narrow, false, list({ rows: [] })),
  );
  add("Gap choices", "choices-few", "A few, with syntax previews", () =>
    one(
      width.narrow,
      false,
      list({
        rows: [
          { spans: preview("if"), text: "if" },
          { spans: preview("loop"), text: "loop" },
          { text: "number" },
          { spans: preview("match"), text: "match" },
        ],
        selected: 1,
      }),
    ),
  );
  add("Gap choices", "choices-many", "Many", () =>
    one(
      width.narrow,
      false,
      list({
        rows: many(80, (i) => ({ spans: preview(`kw${i}`), text: `keyword ${i}` })),
        selected: 0,
      }),
    ),
  );
  add("Save conflict", "conflict", "Keep or discard", () =>
    one(
      width.narrow,
      true,
      list({
        question: "The file changed since it was opened. Keep your changes?",
        rows: [
          { icon: "save", text: "Keep my changes (overwrite the file)" },
          { icon: "refresh", text: "Discard my changes (reload the file)" },
        ],
        selected: 0,
      }),
    ),
  );
  add("Editor choice", "editors", "The code panel, an editor for the file, an editor for its output, its webpage", () =>
    one(
      width.list,
      true,
      list({
        details: ["Open as"],
        rows: [
          { text: "Code" },
          { text: "Calligraphy" },
          { text: "Rendered page" },
          { text: "Webpage" },
        ],
        selected: 1,
      }),
    ),
  );

  // Plugins pane //////////////////////////////////////////////////////////////////

  add("Plugins", "plugins", "Plugins, one disabled", () =>
    one(
      width.list,
      true,
      list({
        toolbar: [
          {
            icon: "visibility_off",
            title: "Enable or disable the selected plugin for projects that don't set it themselves",
          },
        ],
        rows: [
          { text: "Calligraphy" },
          { text: "Rendered page", faded: true },
        ],
        selected: 0,
      }),
    ),
  );

  // Prompt pane ///////////////////////////////////////////////////////////////////

  /** @type {(args: { title: string, initial: string, secret: boolean, suggestions: string[], selected?: number }) => HTMLElement} */
  const prompt = (args) => {
    const panel = p.panelPrompt({ title: args.title, initial: args.initial, secret: args.secret });
    args.suggestions.forEach((suggestion, i) => {
      panel.suggestions.append(
        p.listRow({ spans: [], text: suggestion, marks: [], faded: false, error: false, selected: args.selected === i, children: [] }).root,
      );
    });
    return panel.root;
  };
  add("Prompt", "prompt-plain", "A name, no suggestions", () =>
    one(width.prompt, true, prompt({ title: "New project name", initial: "", secret: false, suggestions: [] })),
  );
  add("Prompt", "prompt-suggestions", "Suggestions, one highlighted", () =>
    one(
      width.prompt,
      true,
      prompt({
        title: "Add a tag",
        initial: "co",
        secret: false,
        suggestions: ["compiler", "codegen", "colors"],
        selected: 1,
      }),
    ),
  );
  add("Prompt", "prompt-secret", "A secret", () =>
    one(width.prompt, true, prompt({ title: "Github token", initial: "ghp_abcdef", secret: true, suggestions: [] })),
  );
  add("Prompt", "prompt-many", "Many suggestions", () =>
    one(
      width.prompt,
      true,
      prompt({
        title: "Import a repository",
        initial: "",
        secret: false,
        suggestions: many(120, (i) => `someone/repository-${i}`),
      }),
    ),
  );

  // Errors any pane can show in place of its contents ///////////////////////////////

  add("Errors", "error-dir", "A directory that couldn't be read", () =>
    one(width.narrow, false, p.panelError({ text: "Permission denied (os error 13)" }).root),
  );
  add("Errors", "error-file", "A file that doesn't match its syntax", () =>
    one(
      width.wide,
      false,
      p.panelError({
        text:
          "Source doesn't match syntax:\n" +
          many(12, (i) => `  at .v1[${i}].variant: expected one of call, bind, literal; got \`lambda\``).join("\n"),
      }).root,
    ),
  );
  add("Errors", "error-follow", "Following with the cursor outside a link", () =>
    one(width.narrow, false, p.panelError({ text: "The cursor is not in a link" }).root),
  );
  add("Errors", "error-follow-incomplete", "Following a link whose target isn't filled in", () =>
    one(width.narrow, false, p.panelError({ text: "The link's element `1x` is not an element id" }).root),
  );
  add("Errors", "error-follow-url", "The browser refused to open a link's URL", () =>
    one(width.narrow, false, p.panelError({ text: "The browser didn't open https://example.com/a/long/path?q=1" }).root),
  );

  // AI pane ///////////////////////////////////////////////////////////////////////

  /** @type {(args: { older?: string, messages: HTMLElement[] }) => HTMLElement} */
  const ai = (args) => {
    const panel = p.panelAi({
      toolbar: p.toolbar({
        buttons: [
          { icon: "compress", title: "Compact: summarize the session so far to free up context" },
          { icon: "psychology", title: "Model: choose the model" },
          { icon: "data_usage", title: "Context limit: compact the session when its context reaches this size" },
        ],
      }).root,
    });
    if (args.older !== undefined) {
      panel.older.append(p.aiOlder({ text: args.older }).root);
    }
    panel.messages.append(...args.messages);
    return panel.root;
  };
  const messageToolbar = () =>
    p.toolbar({
      buttons: [
        { icon: "call_split", title: "New thread about this message, or the selected part of it" },
        { icon: "chat_bubble", title: "Quote this message, or the selected part of it, in the prompt" },
      ],
    }).root;
  /** @type {(kind: AiMessageKind, text: string) => HTMLElement} */
  const message = (kind, text) =>
    p.aiMessage({
      kind: kind,
      time: "14:02:11",
      toolbar: kind === "system" ? undefined : messageToolbar(),
      segments: [{ text: text, marks: [] }],
    }).root;
  const conversation = () => [
    message("user", "How do the per-file locks expire?"),
    p.aiTool({
      time: "14:02:12",
      name: "Read",
      gist: "server/src/locks.rs",
      body: JSON.stringify({ file_path: "server/src/locks.rs" }, null, 2),
      open: false,
    }).root,
    p.aiTool({
      time: "14:02:13",
      name: "Bash",
      gist: "Find where heartbeats are sent",
      body: JSON.stringify({ command: "grep -rn heartbeat web/src", description: "Find where heartbeats are sent" }, null, 2),
      open: true,
    }).root,
    p.aiMessage({
      kind: "assistant",
      time: "14:02:20",
      toolbar: messageToolbar(),
      segments: [
        { text: "Expiry", marks: ["heading"] },
        { text: "\n\nEach lock stores a ", marks: [] },
        { text: "heartbeat", marks: ["code"] },
        { text: " time. A lock is ", marks: [] },
        { text: "released", marks: ["strong"] },
        { text: " when no page has sent one for ", marks: [] },
        { text: "30 seconds", marks: ["emphasis"] },
        { text: "; see ", marks: [] },
        { text: "the design notes", marks: ["link"] },
        { text: ".", marks: [] },
      ],
    }).root,
    message("system", "Turn 3 recorded: merman 7d2be41"),
    message("system", "Claude exited (exit status: 1):\nError: connection reset"),
  ];
  add("AI", "ai-empty", "No messages yet", () => one(width.wide, true, ai({ messages: [] })));
  add("AI", "ai-conversation", "A short conversation with tools, markdown and system lines", () =>
    one(width.wide, true, ai({ messages: conversation() })),
  );
  add("AI", "ai-long", "A long session, older messages hidden", () =>
    one(
      width.wide,
      true,
      ai({
        older: "View older messages",
        messages: many(5, () => conversation()).flat(),
      }),
    ),
  );
  add("AI", "ai-history", "All messages shown", () =>
    one(
      width.wide,
      true,
      ai({
        older: "Show recent messages only",
        messages: many(40, () => conversation()).flat(),
      }),
    ),
  );
  add("AI", "ai-long-message", "One very long assistant message", () =>
    one(width.wide, true, ai({ messages: [message("assistant", "All work and no play. ".repeat(400))] })),
  );

  add("AI model choice", "models", "The models", () =>
    one(
      width.narrow,
      true,
      list({
        rows: [{ text: "Default" }, { text: "Opus" }, { text: "Sonnet" }, { text: "Haiku" }],
        selected: 0,
      }),
    ),
  );

  // Editor pane ///////////////////////////////////////////////////////////////////

  add("Editor", "editor-loading", "An editor or plugin loading", () => {
    const panel = p.panelEditor();
    panel.status.textContent = "Loading";
    return one(width.wide, true, panel.root);
  });
  add("Editor", "editor-disabled", "A plugin that isn't enabled in the file's project", () => {
    const panel = p.panelEditor();
    panel.status.textContent = "The plugin isn't registered or isn't enabled in this project";
    return one(width.wide, true, panel.root);
  });
  add("Editor", "editor-failed", "An editor that failed", () => {
    const panel = p.panelEditor();
    panel.status.textContent = "render failed: RuntimeError: unreachable executed";
    return one(width.wide, true, panel.root);
  });

  // Webpage pane //////////////////////////////////////////////////////////////////

  add("Webpage", "webpage-loading", "A webpage export loading", () => {
    const panel = p.panelWebpage();
    panel.status.textContent = "Loading";
    return one(width.wide, true, panel.root);
  });
  add("Webpage", "webpage-shown", "A webpage export shown", () => {
    const panel = p.panelWebpage();
    /** @type {HTMLIFrameElement} */ (panel.frame).srcdoc = "<h1>Hello</h1><p>A page the module built.</p>";
    return one(width.wide, true, panel.root);
  });

  // Code pane /////////////////////////////////////////////////////////////////////

  /** @type {(toolbar: boolean, errors: string[], plugin?: HTMLElement) => CaseView} */
  const details = (toolbar, errors, plugin) => {
    const holder = document.createElement("div");
    holder.classList.add("merman_display_details");
    const shown = p.codeDetails({
        toolbar: toolbar
          ? p.toolbar({
              buttons: [
                { icon: "call_split", title: "New thread about the cursor's location and its errors" },
                {
                  icon: "chat_bubble",
                  title: "Mention the cursor's location and its errors in this thread's chat",
                },
              ],
            }).root
          : undefined,
        errors: errors,
      }).root;
    if (plugin) {
      shown.append(plugin);
    }
    holder.append(shown);
    return { kind: "page", el: holder };
  };
  add("Code", "details-toolbar", "Details: toolbar only", () => details(true, []));
  add("Code", "details-errors", "Details: toolbar and errors", () =>
    details(true, ["Type mismatch: expected `int`, got `string`", "Unknown name `respnse`"]),
  );
  add("Code", "details-node", "Details of a call a node plugin decorates: the plugin's editor under the errors", () => {
    const panel = p.panelEditor();
    panel.status.textContent = "";
    const swatch = document.createElement("div");
    swatch.style.cssText = "width: 2cm; height: 1cm; background: color(srgb 1 0.5 0.25 / 1)";
    panel.host.append(swatch);
    return details(true, ["Unknown name `alpah`"], panel.root);
  });
  add("Code", "details-embed", "Details embedded (no toolbar), many errors", () =>
    details(false, many(12, (i) => "Something is wrong here ".repeat(i % 4 + 1))),
  );

  // Whole page ///////////////////////////////////////////////////////////////////

  /** @type {(args: { ai: "off" | "thinking" | "waiting", buttons: HTMLElement[], panels: CasePanel[] }) => CaseView} */
  const app = (args) => {
    const status = p.status();
    status.ai.append(
      p.statusButton({
        icon: { off: /** @type {Icon} */ ("chat_bubble"), thinking: /** @type {Icon} */ ("hourglass_empty"), waiting: /** @type {Icon} */ ("chat") }[args.ai],
        title: "Claude",
        spin: false,
        off: args.ai === "off",
      }).root,
    );
    status.panel.append(...args.buttons);
    const row = p.panels().root;
    return { kind: "app", el: p.app({ status: status.root, panels: row }).root, row: row, status: status.root, panels: args.panels };
  };
  const statusAll = () => [
    p.statusButton({ icon: "lock", title: "Read only", spin: false, off: false }).root,
    p.statusButton({ icon: "star", title: "A root", spin: false, off: false }).root,
    p.statusButton({ icon: "autorenew", title: "Compiling", spin: true, off: false }).root,
    p.statusButton({ icon: "list_alt", title: "Compile logs and errors", spin: false, off: false, badge: "12" }).root,
    p.statusButton({ icon: "extension", title: "Open the file as", spin: false, off: false }).root,
  ];
  add("Page", "status-all", "Every status button, Claude thinking", () =>
    app({ ai: "thinking", buttons: statusAll(), panels: [] }),
  );
  add("Page", "status-quiet", "Unbuilt file, logs with no server, Claude off", () =>
    app({
      ai: "off",
      buttons: [
        p.statusButton({ icon: "star_border", title: "Not built", spin: false, off: false }).root,
        p.statusButton({ icon: "list_alt", title: "Compile logs and errors", spin: false, off: true }).root,
      ],
      panels: [],
    }),
  );
  add("Page", "app-forge", "The forge: projects, a thread and Claude", () =>
    app({
      ai: "waiting",
      buttons: [],
      panels: [
        {
          size: width.list,
          focused: false,
          el: list({
            toolbar: projectsToolbar,
            rows: [
              { icon: "public", text: "merman" },
              { icon: "blank", text: "alligatorus" },
            ],
          }),
        },
        {
          size: width.list,
          focused: true,
          el: list({
            rows: [
              { icon: "chat", text: "Claude" },
              { icon: "folder", text: "merman" },
              { icon: "history", text: "Turns" },
            ],
            selected: 0,
          }),
        },
        { size: width.wide, focused: false, el: ai({ messages: conversation() }) },
      ],
    }),
  );
  add("Page", "app-workspace", "A workspace: directory, file errors, logs", () =>
    app({
      ai: "off",
      buttons: statusAll(),
      panels: [
        { size: width.list, focused: true, el: list({ rows: filesystemFew, selected: 4 }) },
        {
          size: width.wide,
          focused: false,
          el: list({
            rows: [{ error: true, text: "Type mismatch" }],
          }),
        },
      ],
    }),
  );

  add("Page", "error-page", "The editor couldn't start", () => ({
    kind: "page",
    el: p.pageError({ text: "Errors in key bindings:\n  ctrl+s is bound to both save and search" }).root,
  }));

  // Loading page //////////////////////////////////////////////////////////////////

  /** @type {(percent: number, error: string) => CaseView} */
  const loading = (percent, error) => {
    const page = p.pageLoading();
    page.progress.style.width = `${percent}%`;
    page.error.textContent = error;
    return { kind: "page", el: page.root };
  };
  add("Loading", "loading-start", "The viewer starting to download", () => loading(0, ""));
  add("Loading", "loading-partway", "The viewer partway downloaded", () => loading(60, ""));
  add("Loading", "loading-done", "The viewer downloaded", () => loading(100, ""));
  add("Loading", "loading-failed", "The viewer failing to download", () =>
    loading(35, "Error: Downloading the viewer failed: 404 Not Found"),
  );

  // The index and the case view /////////////////////////////////////////////////

  /** @type {(container: HTMLElement, panels: CasePanel[], status: HTMLElement | undefined) => void} */
  const placePanels = (container, panels, status) => {
    // As the editor places them (host.rs): each panel's asked-for width is scaled so the
    // row is filled exactly, so a panel wider than the row shrinks to it, and the status
    // column takes its own width just before the focused panel.
    const statusWidth = status === undefined ? 0 : status.offsetWidth;
    const width = container.clientWidth - statusWidth;
    const used = panels.reduce((sum, panel) => sum + (panel.size * 96) / 2.54, 0);
    let edge = 0;
    for (const panel of panels) {
      if (status !== undefined && panel.focused) {
        status.style.left = `${Math.round(edge)}px`;
        edge += statusWidth;
      }
      const left = Math.round(edge);
      edge += (((panel.size * 96) / 2.54) * width) / used;
      panel.el.style.left = `${left}px`;
      panel.el.style.width = `${Math.round(edge) - left}px`;
      p.panelFocusSet({ root: panel.el, focused: panel.focused });
      container.append(panel.el);
    }
  };

  /** @type {any} */ (window).mermanTestCases = cases.map((c) => c.id);

  addEventListener("DOMContentLoaded", () => {
    const index = document.createElement("nav");
    index.classList.add("test_index");
    const view = document.createElement("div");
    view.classList.add("test_case");
    view.id = "case";
    const right = document.createElement("div");
    right.classList.add("test_view");
    right.append(view);
    const root = document.createElement("div");
    root.classList.add("test_root");
    root.append(index, right);
    document.body.append(root);

    /** @type {Map<string, HTMLAnchorElement>} */
    const links = new Map();
    let group = "";
    for (const c of cases) {
      if (c.group !== group) {
        group = c.group;
        const heading = document.createElement("h2");
        heading.textContent = group;
        index.append(heading);
      }
      const link = document.createElement("a");
      link.href = `#${c.id}`;
      link.textContent = c.title;
      link.addEventListener("click", (ev) => {
        ev.preventDefault();
        history.pushState(null, "", `#${c.id}`);
        show();
      });
      links.set(c.id, link);
      index.append(link);
    }

    const show = () => {
      const id = decodeURIComponent(location.hash.slice(1));
      for (const [linkId, link] of links) {
        link.classList.toggle("test_current", linkId === id);
      }
      view.replaceChildren();
      const c = cases.find((c) => c.id === id);
      if (c === undefined) {
        return;
      }
      const built = c.build();
      const holder = document.createElement("div");
      switch (built.kind) {
        case "panels":
          holder.classList.add("test_case_panels");
          view.append(holder);
          placePanels(holder, built.panels, undefined);
          break;
        case "page":
          holder.classList.add("test_case_page");
          holder.append(built.el);
          view.append(holder);
          break;
        case "app":
          // The row is sized by the page around it, so its panels are placed once it's shown.
          holder.classList.add("test_case_page");
          holder.append(built.el);
          view.append(holder);
          placePanels(built.row, built.panels, built.status);
          break;
      }
    };
    addEventListener("popstate", show);
    addEventListener("resize", show);
    show();
  });
}
