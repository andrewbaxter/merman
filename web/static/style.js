/// <reference path="presentation.d.ts" />
// The components the editor's interface is built from. Each takes plain values and
// returns the elements it built; nothing here knows about the editor's state. The
// rules for the classes used here are in merman.css. index_test.html shows every
// component in its states with made up data.
"use strict";
{
  /** @type {{[k in Icon]: string}} */
  const icons = {
    add: "",
    arrow_back: "",
    autorenew: "",
    blank: "",
    build: "",
    call_split: "",
    chat: "",
    chat_bubble: "",
    check_box: "",
    check_box_outline_blank: "",
    check_circle: "",
    cloud_download: "",
    cloud_upload: "",
    code: "",
    compress: "",
    create_new_folder: "",
    data_usage: "",
    delete: "",
    done: "",
    done_all: "",
    drive_file_rename_outline: "",
    edit: "",
    error: "",
    extension: "",
    folder: "",
    history: "",
    hourglass_empty: "",
    key: "",
    label: "",
    list_alt: "",
    lock: "",
    login: "",
    logout: "",
    new_label: "",
    note_add: "",
    pause: "",
    play_arrow: "",
    psychology: "",
    public: "",
    refresh: "",
    remove_done: "",
    save: "",
    settings: "",
    star: "",
    star_border: "",
    upload: "",
    visibility: "",
    visibility_off: "",
  };

  /** @type {(tag: string, classes: string[], children?: (Node | string)[]) => HTMLElement} */
  const e = (tag, classes, children = []) => {
    const out = document.createElement(tag);
    out.classList.add(...classes);
    out.append(...children);
    return out;
  };

  // The autorenew glyph turns wherever it's shown, so it reads as working on something.
  /** @type {(icon: Icon, classes: string[]) => HTMLElement} */
  const iconEl = (icon, classes) => {
    const out = e("span", ["merman_icon", ...classes], [icons[icon]]);
    if (icon === "autorenew") {
      out.classList.add("merman_icon_spin");
    }
    return out;
  };

  /** @type {(root: HTMLElement, title: string) => HTMLElement} */
  const titled = (root, title) => {
    root.title = title;
    return root;
  };

  /** @type {Presentation} */
  const presentation = {
    app: (args) => ({
      root: e("div", ["merman_root"], [args.status, args.panels]),
    }),
    status: () => {
      const back = titled(
        e("span", ["merman_status_icon"], [icons.arrow_back]),
        "Back",
      );
      const ai = e("span", []);
      const panel = e("div", ["merman_status_panel"]);
      return {
        root: e("div", ["merman_status"], [back, ai, panel]),
        back: back,
        ai: ai,
        panel: panel,
      };
    },
    statusButton: (args) => {
      const root = titled(e("span", ["merman_status_icon"], [icons[args.icon]]), args.title);
      if (args.spin) {
        root.classList.add("merman_status_spin");
      }
      if (args.off) {
        root.classList.add("merman_status_off");
      }
      if (args.badge !== undefined) {
        root.classList.add("merman_status_badge_holder");
        root.append(e("span", ["merman_status_badge"], [args.badge]));
      }
      return { root: root };
    },
    themeRoot: (args) => {
      args.root.classList.add("merman_themed");
      if (args.embed) {
        args.root.classList.add("merman_embed");
      }
    },
    panels: () => ({ root: e("div", ["merman_panels"]) }),
    panelFocusSet: (args) => {
      args.root.classList.toggle("merman_panel_focus", args.focused);
    },
    panelList: (args) => {
      const rows = e("div", ["merman_rows"]);
      const children = [];
      if (args.toolbar !== undefined) {
        children.push(args.toolbar);
      }
      if (args.question !== undefined) {
        children.push(e("div", ["merman_dialog_title"], [args.question]));
      }
      for (const line of args.details) {
        children.push(e("div", ["merman_list_detail"], [line]));
      }
      children.push(rows);
      return {
        root: e("div", ["merman_panel", "merman_panel_list"], children),
        rows: rows,
      };
    },
    listRow: (args) => {
      const line = e("div", ["merman_row"]);
      if (args.selected) {
        line.classList.add("merman_row_select");
      }
      if (args.error) {
        line.classList.add("merman_row_error");
      }
      if (args.icon !== undefined) {
        line.append(iconEl(args.icon, []));
      }
      for (const span of args.spans) {
        const out = e("span", ["merman_span"], [span.text]);
        out.style.color = span.color;
        out.style.fontFamily = span.font;
        line.append(out);
      }
      line.append(e("span", ["merman_name"], [args.text]));
      for (const mark of args.marks) {
        line.append(titled(iconEl(mark.icon, ["merman_mark"]), mark.title));
      }
      const root = e("div", ["merman_row_item"], [line, e("div", ["merman_row_children"], args.children)]);
      if (args.faded) {
        root.classList.add("merman_row_faded");
      }
      return { root: root, line: line };
    },
    toolbar: (args) => {
      const buttons = args.buttons.map((button) =>
        titled(e("div", ["merman_toolbar_button", "merman_icon"], [icons[button.icon]]), button.title),
      );
      return { root: e("div", ["merman_toolbar"], buttons), buttons: buttons };
    },
    panelPrompt: (args) => {
      const input = /** @type {HTMLInputElement} */ (e("input", ["merman_prompt_input"]));
      input.type = args.secret ? "password" : "text";
      input.value = args.initial;
      const suggestions = e("div", ["merman_prompt_suggestions"]);
      return {
        root: e("div", ["merman_panel", "merman_panel_prompt"], [
          e("div", ["merman_dialog_title"], [args.title]),
          input,
          suggestions,
        ]),
        input: input,
        suggestions: suggestions,
      };
    },
    panelError: (args) => ({ root: e("pre", ["merman_panel", "merman_error"], [args.text]) }),
    pageError: (args) => ({ root: e("pre", ["merman_error"], [args.text]) }),
    pageLoading: () => {
      const icon = e("img", ["merman_loading_icon"]);
      /** @type {HTMLImageElement} */ (icon).src = "./icon.svg";
      const progress = e("div", ["merman_loading_progress"]);
      const error = e("div", ["merman_loading_error"]);
      return {
        root: e("div", ["merman_loading"], [icon, e("div", ["merman_loading_bar"], [progress]), error]),
        progress: progress,
        error: error,
      };
    },
    panelAi: (args) => {
      const older = e("div", []);
      const messages = e("div", ["merman_ai_messages"]);
      const log = e("div", ["merman_ai_log"], [older, messages]);
      const input = e("div", ["merman_ai_input"]);
      input.contentEditable = "true";
      return {
        root: e("div", ["merman_panel", "merman_panel_ai"], [args.toolbar, log, input]),
        log: log,
        older: older,
        messages: messages,
        input: input,
      };
    },
    aiOlder: (args) => ({ root: e("div", ["merman_ai_older"], [args.text]) }),
    aiMessage: (args) => {
      const text = e(
        "span",
        ["merman_ai_text"],
        args.segments.map((segment) =>
          e(
            "span",
            segment.marks.map((mark) => `merman_md_${mark}`),
            [segment.text],
          ),
        ),
      );
      const children = [];
      if (args.toolbar !== undefined) {
        children.push(e("div", ["merman_ai_msg_toolbar"], [args.toolbar]));
      }
      children.push(e("span", ["merman_ai_time"], [args.time]), text);
      return { root: e("div", ["merman_ai_msg", `merman_ai_${args.kind}`], children) };
    },
    aiTool: (args) => {
      const root = /** @type {HTMLDetailsElement} */ (e("details", ["merman_ai_msg", "merman_ai_tool"], [
        e("summary", [], [
          e("span", ["merman_ai_time"], [args.time]),
          e("span", ["merman_ai_text"], [`${args.name} ${args.gist}`]),
        ]),
        e("div", ["merman_ai_text"], [args.body]),
      ]));
      root.open = args.open;
      return { root: root };
    },
    panelEditor: () => {
      const host = e("div", ["merman_editor_root"]);
      const status = e("div", ["merman_editor_status"]);
      return {
        root: e("div", ["merman_panel", "merman_panel_editor"], [
          e("div", ["merman_editor"], [host, status]),
        ]),
        host: host,
        status: status,
      };
    },
    panelWebpage: () => {
      const frame = e("iframe", ["merman_webpage_frame"]);
      const status = e("div", ["merman_editor_status"]);
      return {
        root: e("div", ["merman_panel", "merman_panel_editor"], [
          e("div", ["merman_editor"], [frame, status]),
        ]),
        frame: frame,
        status: status,
      };
    },
    codeDetails: (args) => {
      const children = [];
      if (args.toolbar !== undefined) {
        children.push(args.toolbar);
      }
      if (args.errors.length > 0) {
        children.push(
          e(
            "div",
            ["merman_details_errors"],
            args.errors.map((error) => e("div", ["merman_error"], [error])),
          ),
        );
      }
      return { root: e("div", [], children) };
    },
  };
  window.mermanPresentation = presentation;
}
