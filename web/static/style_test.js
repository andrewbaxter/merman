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
    "--merman-background": "#2b2b2b",
    "--merman-cursor-color": "#ffffff",
    "--merman-details-background": "#19191980",
    "--merman-invalid-color": "#ff8080",
    "--merman-font-family": "monospace",
    "--merman-font-size": "4mm",
    "--merman-error-mark-color": "#ff8080",
    "--merman-hover-color": "#888888",
    "--merman-icon-color": "#e0c060",
    "--merman-text-color": "#cacaca",
    "--merman-spacing-ai_input": "1mm",
    "--merman-spacing-ai_message_gap": "2mm",
    "--merman-spacing-ai_toolbar": "1.5mm",
    "--merman-spacing-details": "2mm",
    "--merman-spacing-error": "4mm",
    "--merman-spacing-inline_gap": "1.5mm",
    "--merman-spacing-panel": "3mm",
    "--merman-spacing-row_converse": "0.8mm",
    "--merman-spacing-row_transverse": "0.25mm",
    "--merman-spacing-status_back_gap": "5mm",
    "--merman-spacing-status_icon": "2mm",
    "--merman-spacing-status_top": "2mm",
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
  /** @typedef {{ kind: "panels", panels: CasePanel[] } | { kind: "page", el: HTMLElement }} CaseView */
  /** @typedef {{ group: string, id: string, title: string, build: () => CaseView }} Case */

  /** @type {Case[]} */
  const cases = [];
  /** @type {(group: string, id: string, title: string, build: () => CaseView) => void} */
  const add = (group, id, title, build) => {
    cases.push({ group: group, id: id, title: title, build: build });
  };
  /** @type {(size: number, focused: boolean, el: HTMLElement) => CaseView} */
  const one = (size, focused, el) => ({ kind: "panels", panels: [{ el: el, size: size, focused: focused }] });

  /** @typedef {{ icon?: Icon, spans?: ListSpan[], text: string, marks?: ListMark[], faded?: boolean }} Row */
  /** @type {(args: { toolbar?: ToolbarButton[], details?: string[], rows: Row[], empty: string, selected?: number }) => HTMLElement} */
  const list = (args) => {
    const panel = p.panelList({
      toolbar: args.toolbar === undefined ? undefined : p.toolbar({ buttons: args.toolbar }).root,
      details: args.details ?? [],
    });
    if (args.rows.length === 0) {
      panel.rows.append(p.listEmpty({ text: args.empty }).root);
    }
    args.rows.forEach((row, i) => {
      panel.rows.append(
        p.listRow({
          icon: row.icon,
          spans: row.spans ?? [],
          text: row.text,
          marks: row.marks ?? [],
          faded: row.faded ?? false,
          selected: args.selected === i,
        }).root,
      );
    });
    return panel.root;
  };
  /** @type {<T>(count: number, make: (i: number) => T) => T[]} */
  const many = (count, make) => Array.from({ length: count }, (_, i) => make(i));

  // Lists ///////////////////////////////////////////////////////////////////////

  /** @type {Row[]} */
  const filesystemFew = [
    { icon: "folder", text: "builders" },
    { icon: "folder", text: "tests" },
    { icon: "blank", text: "app.atz", marks: [{ icon: "star", title: "A root: the language server builds this file" }] },
    { icon: "blank", text: "http.atz" },
    { icon: "blank", text: "old_parser.atz", faded: true },
    { icon: "blank", text: "README.md" },
  ];
  add("Filesystem", "filesystem-empty", "An empty directory", () =>
    one(width.list, true, list({ rows: [], empty: "empty" })),
  );
  add("Filesystem", "filesystem-few", "A few entries, a root and an unbuilt file, focused", () =>
    one(width.list, true, list({ rows: filesystemFew, empty: "empty", selected: 2 })),
  );
  add("Filesystem", "filesystem-unfocused", "A few entries, not focused", () =>
    one(width.list, false, list({ rows: filesystemFew, empty: "empty" })),
  );
  add("Filesystem", "filesystem-many", "Hundreds of entries, scrolled to the selection", () =>
    one(
      width.list,
      true,
      list({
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
        empty: "empty",
        selected: 4,
      }),
    ),
  );

  /** @type {ToolbarButton[]} */
  const projectsToolbar = [
    { icon: "add", title: "New project" },
    { icon: "create_new_folder", title: "New folder" },
    { icon: "visibility", title: "Make the selected project public or private" },
    { icon: "logout", title: "Log out" },
  ];
  add("Menus", "menu-projects", "Forge projects with a toolbar", () =>
    one(
      width.list,
      true,
      list({
        toolbar: projectsToolbar,
        rows: [
          { icon: "label", text: "Tags" },
          { icon: "folder", text: "libraries" },
          { icon: "public", text: "merman" },
          { icon: "lock", text: "alligatorus" },
          { icon: "lock", text: "ecosystem" },
          { icon: "settings", text: "Configuration" },
        ],
        empty: "No projects",
        selected: 2,
      }),
    ),
  );
  add("Menus", "menu-empty", "No rows, toolbar and explanation", () =>
    one(
      width.list,
      true,
      list({
        toolbar: [{ icon: "login", title: "Log in" }],
        details: ["Log in to see private projects and to make changes."],
        rows: [],
        empty: "No projects",
      }),
    ),
  );
  add("Menus", "menu-thread", "A thread: long explanation lines and a full toolbar", () =>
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
        details: [
          "Open, from main: merman (master), alligatorus (master)",
          "Started 3 days ago, last turn 2 hours ago. Claude is waiting for you.",
        ],
        rows: [
          { icon: "chat", text: "Claude" },
          { icon: "folder", text: "merman" },
          { icon: "folder", text: "alligatorus" },
          { icon: "code", text: "Changes" },
          { icon: "history", text: "Turns (14)" },
          { icon: "arrow_back", text: "Parent: main" },
        ],
        empty: "",
        selected: 0,
      }),
    ),
  );
  add("Menus", "menu-many", "Hundreds of threads", () =>
    one(
      width.list,
      true,
      list({
        toolbar: [{ icon: "add", title: "New thread" }],
        rows: many(250, (i) => ({
          icon: /** @type {Icon[]} */ (["edit", "pause", "done", "autorenew"])[i % 4],
          text: `Change ${250 - i} — a thread title that goes on for a while`,
        })),
        empty: "No threads",
        selected: 0,
      }),
    ),
  );
  add("Menus", "menu-tags", "Tag filter checkboxes", () =>
    one(
      width.list,
      true,
      list({
        rows: [
          { icon: "check_box", text: "Untagged" },
          { icon: "check_box", text: "compiler" },
          { icon: "check_box_outline_blank", text: "editor" },
          { icon: "check_box", text: "ecosystem" },
          { icon: "done_all", text: "All" },
          { icon: "remove_done", text: "None" },
        ],
        empty: "",
        selected: 2,
      }),
    ),
  );

  add("Lists", "lang-empty", "Compile logs before any compile", () =>
    one(width.wide, true, list({ rows: [], empty: "No compiles yet" })),
  );
  add("Lists", "lang-errors", "Compiling, with logs, errors and related locations", () =>
    one(
      width.wide,
      true,
      list({
        rows: [
          { icon: "autorenew", text: "Compiling (alligatorus)" },
          { text: "alligatorus — import state 3 — 14:02:11 (812 ms)" },
          { icon: "list_alt", text: "Resolved 41 imports" },
          { icon: "error", text: "#1204 Type mismatch: expected `int`, got `string`" },
          { text: "    Declared here: types.atz#88" },
          { icon: "error", text: "http.atz#17 Unknown name `respnse`" },
          { icon: "error", text: "#3 " + "A very long error message that wraps past the width of the panel ".repeat(3) },
        ],
        empty: "No compiles yet",
        selected: 3,
      }),
    ),
  );
  add("Lists", "lang-many", "Thousands of errors", () =>
    one(
      width.wide,
      true,
      list({
        rows: many(1000, (i) => ({ icon: "error", text: `#${i * 3} Unknown name \`x${i}\`` })),
        empty: "No compiles yet",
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
  add("Lists", "choices-none", "Gap choices, nothing matching", () =>
    one(width.narrow, false, list({ rows: [], empty: "Nothing matches" })),
  );
  add("Lists", "choices-few", "Gap choices with syntax previews", () =>
    one(
      width.narrow,
      false,
      list({
        rows: [
          { spans: preview("if"), text: " — if" },
          { spans: preview("loop"), text: " — loop" },
          { text: "number" },
          { spans: preview("match"), text: " — match" },
        ],
        empty: "Nothing matches",
        selected: 1,
      }),
    ),
  );
  add("Lists", "choices-many", "Many gap choices", () =>
    one(
      width.narrow,
      false,
      list({
        rows: many(80, (i) => ({ spans: preview(`kw${i}`), text: ` — keyword ${i}` })),
        empty: "Nothing matches",
        selected: 0,
      }),
    ),
  );
  add("Lists", "conflict", "Save conflict", () =>
    one(
      width.narrow,
      true,
      list({
        rows: [
          { icon: "save", text: "Keep my changes (overwrite the file)" },
          { icon: "refresh", text: "Discard my changes (reload the file)" },
        ],
        empty: "",
        selected: 0,
      }),
    ),
  );
  add("Lists", "models", "AI models", () =>
    one(
      width.narrow,
      true,
      list({
        rows: [{ text: "Default" }, { text: "Opus" }, { text: "Sonnet" }, { text: "Haiku" }],
        empty: "",
        selected: 0,
      }),
    ),
  );
  add("Lists", "editors", "Choosing a file's editor", () =>
    one(
      width.list,
      true,
      list({
        toolbar: [{ icon: "visibility_off", title: "Enable or disable the selected plugin" }],
        rows: [
          { icon: "code", text: "Code" },
          { icon: "edit", text: "Editor Calligraphy (calligraphy)" },
          { icon: "extension", text: "Output: rendered page" },
          { icon: "visibility_off", text: "Editor Old (old-editor)", faded: true },
        ],
        empty: "",
        selected: 1,
      }),
    ),
  );

  // Prompts //////////////////////////////////////////////////////////////////////

  /** @type {(args: { title: string, initial: string, secret: boolean, suggestions: string[], selected?: number }) => HTMLElement} */
  const prompt = (args) => {
    const panel = p.panelPrompt({ title: args.title, initial: args.initial, secret: args.secret });
    args.suggestions.forEach((suggestion, i) => {
      panel.suggestions.append(
        p.listRow({ spans: [], text: suggestion, marks: [], faded: false, selected: args.selected === i }).root,
      );
    });
    return panel.root;
  };
  add("Prompts", "prompt-plain", "A name, no suggestions", () =>
    one(width.prompt, true, prompt({ title: "New project name", initial: "", secret: false, suggestions: [] })),
  );
  add("Prompts", "prompt-suggestions", "Suggestions, one highlighted", () =>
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
  add("Prompts", "prompt-secret", "A secret", () =>
    one(width.prompt, true, prompt({ title: "Github token", initial: "ghp_abcdef", secret: true, suggestions: [] })),
  );
  add("Prompts", "prompt-many", "Many suggestions", () =>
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

  // Errors ///////////////////////////////////////////////////////////////////////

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
  add("Errors", "error-page", "The editor couldn't start", () => ({
    kind: "page",
    el: p.pageError({ text: "Errors in key bindings:\n  ctrl+s is bound to both save and search" }).root,
  }));

  // AI ///////////////////////////////////////////////////////////////////////////

  /** @type {(args: { older?: string, messages: HTMLElement[] }) => HTMLElement} */
  const ai = (args) => {
    const panel = p.panelAi({
      toolbar: p.toolbar({
        buttons: [
          { icon: "compress", title: "Compact: summarize the session so far to free up context" },
          { icon: "psychology", title: "Model: choose the model" },
        ],
      }).root,
    });
    if (args.older !== undefined) {
      panel.older.append(p.aiOlder({ text: args.older }).root);
    }
    panel.messages.append(...args.messages);
    return panel.root;
  };
  /** @type {(kind: AiMessageKind, text: string) => HTMLElement} */
  const message = (kind, text) =>
    p.aiMessage({ kind: kind, time: "14:02:11", segments: [{ text: text, marks: [] }] }).root;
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
        older: "View 212 older messages",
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

  // Editor plugins ///////////////////////////////////////////////////////////////

  add("Editors", "editor-loading", "An editor plugin loading", () => {
    const panel = p.panelEditor();
    panel.status.textContent = "Loading";
    return one(width.wide, true, panel.root);
  });
  add("Editors", "editor-failed", "An editor plugin that failed", () => {
    const panel = p.panelEditor();
    panel.status.textContent = "render failed: RuntimeError: unreachable executed";
    return one(width.wide, true, panel.root);
  });

  // Code panel details ///////////////////////////////////////////////////////////

  /** @type {(toolbar: boolean, errors: string[]) => CaseView} */
  const details = (toolbar, errors) => {
    const holder = document.createElement("div");
    holder.classList.add("merman_display_details");
    holder.append(
      p.codeDetails({
        toolbar: toolbar
          ? p.toolbar({ buttons: [{ icon: "chat_bubble", title: "Ask Claude about the cursor's location" }] }).root
          : undefined,
        errors: errors,
      }).root,
    );
    return { kind: "page", el: holder };
  };
  add("Code details", "details-toolbar", "Toolbar only", () => details(true, []));
  add("Code details", "details-errors", "Toolbar and errors", () =>
    details(true, ["Type mismatch: expected `int`, got `string`", "Unknown name `respnse`"]),
  );
  add("Code details", "details-embed", "Embedded (no toolbar), many errors", () =>
    details(false, many(12, (i) => `Error ${i}: ` + "something is wrong here ".repeat(i % 4 + 1))),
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
    const panels = p.panels().root;
    placePanels(panels, args.panels);
    return { kind: "page", el: p.app({ status: status.root, panels: panels }).root };
  };
  const statusAll = () => [
    p.statusButton({ icon: "lock", title: "Read only", spin: false, off: false }).root,
    p.statusButton({ icon: "star", title: "A root", spin: false, off: false }).root,
    p.statusButton({ icon: "autorenew", title: "Compiling", spin: true, off: false }).root,
    p.statusButton({ icon: "list_alt", title: "Compile logs and errors", spin: false, off: false, badge: "12" }).root,
    p.statusButton({ icon: "extension", title: "Choose the file's editor", spin: false, off: false }).root,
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
              { icon: "folder", text: "libraries" },
              { icon: "public", text: "merman" },
              { icon: "lock", text: "alligatorus" },
            ],
            empty: "",
          }),
        },
        {
          size: width.list,
          focused: true,
          el: list({
            rows: [
              { icon: "chat", text: "Claude" },
              { icon: "folder", text: "merman" },
              { icon: "history", text: "Turns (14)" },
            ],
            empty: "",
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
        { size: width.list, focused: true, el: list({ rows: filesystemFew, empty: "empty", selected: 4 }) },
        {
          size: width.wide,
          focused: false,
          el: list({
            rows: [
              { text: "alligatorus — import state 3 — 14:02:11 (812 ms)" },
              { icon: "error", text: "#1204 Type mismatch" },
            ],
            empty: "",
          }),
        },
      ],
    }),
  );

  // The index and the case view /////////////////////////////////////////////////

  /** @type {(container: HTMLElement, panels: CasePanel[]) => void} */
  const placePanels = (container, panels) => {
    let left = 0;
    for (const panel of panels) {
      const px = Math.round((panel.size * 96) / 2.54);
      panel.el.style.left = `${left}px`;
      panel.el.style.width = `${px}px`;
      p.panelFocusSet({ root: panel.el, focused: panel.focused });
      container.append(panel.el);
      left += px;
    }
  };

  /** @type {any} */ (window).mermanTestCases = cases.map((c) => c.id);

  addEventListener("DOMContentLoaded", () => {
    const index = document.createElement("nav");
    index.classList.add("test_index");
    const title = document.createElement("div");
    title.classList.add("test_title");
    const view = document.createElement("div");
    view.classList.add("test_case");
    view.id = "case";
    const right = document.createElement("div");
    right.classList.add("test_view");
    right.append(title, view);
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
        title.textContent = id === "" ? "Choose a case" : `No case ${id}`;
        return;
      }
      title.textContent = `${c.group}: ${c.title} (#${c.id})`;
      const built = c.build();
      const holder = document.createElement("div");
      switch (built.kind) {
        case "panels":
          holder.classList.add("test_case_panels");
          holder.style.width = `${built.panels.reduce((sum, panel) => sum + Math.round((panel.size * 96) / 2.54), 0)}px`;
          placePanels(holder, built.panels);
          break;
        case "page":
          holder.classList.add("test_case_page");
          holder.append(built.el);
          break;
      }
      view.append(holder);
    };
    addEventListener("popstate", show);
    show();
  });
}
