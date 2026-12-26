// Screenshots every case of web/static/index_test.html (or the ones named) into a
// directory, one PNG per case named after its id, for reviewing component changes.
//
//   node web/test/screenshots.mjs CHROMIUM OUT_DIR [CASE_ID...]
//
// web/test/screenshots.sh finds a chromium and runs this.
import { spawn } from "node:child_process";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const [chromiumPath, outDir, ...only] = process.argv.slice(2);
if (chromiumPath === undefined || outDir === undefined) {
  console.error("Usage: node screenshots.mjs CHROMIUM OUT_DIR [CASE_ID...]");
  process.exit(2);
}
const page = pathToFileURL(resolve(dirname(fileURLToPath(import.meta.url)), "../static/index_test.html")).href;
const profile = mkdtempSync(join(process.env.TMPDIR ?? tmpdir(), "merman-screenshots-"));
const chromium = spawn(
  chromiumPath,
  [
    "--headless=new",
    "--remote-debugging-port=0",
    `--user-data-dir=${profile}`,
    "--window-size=1600,1000",
    "--hide-scrollbars",
    "--no-first-run",
    "--allow-file-access-from-files",
    "about:blank",
  ],
  { stdio: ["ignore", "ignore", "pipe"] },
);
const stop = () => {
  chromium.kill("SIGKILL");
  rmSync(profile, { recursive: true, force: true });
};
process.on("SIGTERM", () => {
  stop();
  process.exit(1);
});
process.on("SIGINT", () => {
  stop();
  process.exit(1);
});

try {
  const browserUrl = await new Promise((done, fail) => {
    let err = "";
    chromium.stderr.on("data", (chunk) => {
      err += chunk;
      const found = err.match(/DevTools listening on (ws:\/\/\S+)/);
      if (found) {
        done(found[1]);
      }
    });
    chromium.on("exit", (code) => fail(new Error(`chromium exited (${code}):\n${err}`)));
  });
  // The initial tab: a tab opened over the protocol is a background tab, which stops
  // answering after its page loads.
  const port = new URL(browserUrl).port;
  const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  const target = targets.find((t) => t.type === "page");
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((done) => socket.addEventListener("open", done, { once: true }));
  let nextId = 1;
  const pending = new Map();
  const listeners = new Map();
  socket.addEventListener("message", (event) => {
    const message = JSON.parse(event.data);
    if (message.id !== undefined) {
      const { done, fail } = pending.get(message.id);
      pending.delete(message.id);
      if (message.error) {
        fail(new Error(JSON.stringify(message.error)));
      } else {
        done(message.result);
      }
    } else {
      listeners.get(message.method)?.(message.params);
    }
  });
  const send = (method, params = {}) =>
    new Promise((done, fail) => {
      const id = nextId++;
      pending.set(id, { done, fail });
      socket.send(JSON.stringify({ id, method, params }));
    });
  const evaluate = async (expression) => {
    const result = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (result.exceptionDetails) {
      throw new Error(JSON.stringify(result.exceptionDetails));
    }
    return result.result.value;
  };

  await send("Page.enable");
  const loaded = new Promise((done) => listeners.set("Page.loadEventFired", done));
  await send("Page.navigate", { url: page });
  await loaded;
  const ids = only.length > 0 ? only : await evaluate("window.mermanTestCases");
  mkdirSync(outDir, { recursive: true });
  for (const id of ids) {
    const rect = await evaluate(`(async () => {
      history.pushState(null, "", "#" + ${JSON.stringify(id)});
      dispatchEvent(new PopStateEvent("popstate"));
      await document.fonts.ready;
      await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      const holder = document.querySelector("#case > *");
      if (holder === null) {
        throw new Error("No case " + ${JSON.stringify(id)});
      }
      const r = holder.getBoundingClientRect();
      return { x: r.x, y: r.y, width: r.width, height: r.height };
    })()`);
    const shot = await send("Page.captureScreenshot", { format: "png", clip: { ...rect, scale: 1 } });
    writeFileSync(join(outDir, `${id}.png`), Buffer.from(shot.data, "base64"));
    console.log(join(outDir, `${id}.png`));
  }
  socket.close();
} finally {
  stop();
}
