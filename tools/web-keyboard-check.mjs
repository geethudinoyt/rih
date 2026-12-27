#!/usr/bin/env node
// Automated keyboard-operation checks for the RIH WebAssembly demo (`web_demo`).
//
// Companion to `tools/web-a11y-audit.mjs` (which covers the AX tree and Tab
// order). This script drives an ALREADY RUNNING headless Chrome over CDP and
// exercises the controls through keyboard events only:
//   - Tab to the DOM-mirror button, press Enter -> canvas renders a new accent
//   - press Space -> accent toggles back (canvas hash matches the first frame)
//   - Tab to the text input, insert text -> input value updates and the bridge
//     reports the SetValue action in the console
//   - Backspace removes a character
//   - Shift+Tab moves focus from the input back to the button
//
// Prerequisites are the same as web-a11y-audit.mjs: wasm bindings in
// docs/web-demo/pkg (gitignored), a static server, and headless Chrome with
// remote debugging. Env: CDP_PORT (9344), WEB_DEMO_URL
// (http://127.0.0.1:8137/), WEB_DEMO_SETTLE_MS (1500).
//
// Output: JSON summary on stdout. Exit 0 = all hard checks passed, 1 = a hard
// check failed, 2 = the script could not run.
// Scope: automated evidence only; a manual keyboard-only and screen-reader
// pass is still required.

import process from "node:process";

const CDP_PORT = Number.parseInt(process.env.CDP_PORT ?? "9344", 10);
const WEB_DEMO_URL = process.env.WEB_DEMO_URL ?? "http://127.0.0.1:8137/";
const SETTLE_MS = Number.parseInt(process.env.WEB_DEMO_SETTLE_MS ?? "1500", 10);
const CDP_BASE = `http://127.0.0.1:${CDP_PORT}`;
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

class Cdp {
  constructor(wsUrl) {
    this.nextId = 1;
    this.pending = new Map();
    this.consoleMessages = [];
    this.ws = new WebSocket(wsUrl);
    this.ws.addEventListener("message", (event) => {
      let message;
      try {
        message = JSON.parse(String(event.data));
      } catch {
        return;
      }
      if (message.id !== undefined && this.pending.has(message.id)) {
        const { resolve, reject } = this.pending.get(message.id);
        this.pending.delete(message.id);
        if (message.error) reject(new Error(message.error.message ?? JSON.stringify(message.error)));
        else resolve(message.result ?? {});
      } else if (message.method === "Runtime.consoleAPICalled") {
        const text = (message.params.args ?? [])
          .map((arg) => (arg.value !== undefined ? String(arg.value) : arg.description ?? ""))
          .join(" ");
        this.consoleMessages.push(text);
      }
    });
  }
  ready() {
    return new Promise((resolve, reject) => {
      this.ws.addEventListener("open", () => resolve());
      this.ws.addEventListener("error", () => reject(new Error("websocket error")));
    });
  }
  send(method, params = {}) {
    return new Promise((resolve, reject) => {
      const id = this.nextId++;
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }
  async eval(expression) {
    const result = await this.send("Runtime.evaluate", {
      expression,
      returnByValue: true,
      awaitPromise: true,
    });
    if (result.exceptionDetails) {
      throw new Error(`evaluate failed: ${JSON.stringify(result.exceptionDetails).slice(0, 300)}`);
    }
    return result.result?.value;
  }
  async key(key, code, windowsVirtualKeyCode, { text, modifiers = 0 } = {}) {
    const base = { key, code, windowsVirtualKeyCode, nativeVirtualKeyCode: windowsVirtualKeyCode, modifiers };
    await this.send("Input.dispatchKeyEvent", {
      type: text === undefined ? "rawKeyDown" : "keyDown",
      ...base,
      ...(text === undefined ? {} : { text }),
    });
    await this.send("Input.dispatchKeyEvent", { type: "keyUp", ...base });
    await sleep(150);
  }
  async tab(modifiers = 0) {
    await this.key("Tab", "Tab", 9, { modifiers });
  }
}

function fail(message, code = 2) {
  console.error(`web-keyboard-check: ${message}`);
  process.exit(code);
}

let target;
try {
  const response = await fetch(`${CDP_BASE}/json/new?about:blank`, { method: "PUT" });
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  target = await response.json();
} catch (error) {
  fail(`cannot reach Chrome DevTools at ${CDP_BASE}: ${error.message}`);
}

const cdp = new Cdp(target.webSocketDebuggerUrl);
await cdp.ready();
try {
  await cdp.send("Page.enable");
  await cdp.send("Runtime.enable");
  await cdp.send("Page.navigate", { url: WEB_DEMO_URL });
  await sleep(SETTLE_MS);
} catch (error) {
  fail(`navigation failed: ${error.message}`);
}

const active = () =>
  cdp.eval(`(() => { const a = document.activeElement; return a ? { tag: a.tagName.toLowerCase(), label: a.getAttribute('aria-label'), id: a.getAttribute('data-rih-semantic-id') } : null; })()`);
const canvasHash = () =>
  cdp.eval(`(() => { const c = document.querySelector('#rih-root canvas'); if (!c) return null; const d = c.toDataURL(); let h = 0; for (let i = 0; i < d.length; i++) h = (h * 31 + d.charCodeAt(i)) >>> 0; return h; })()`);
const inputValue = () =>
  cdp.eval(`(() => { const i = document.querySelector('#rih-a11y input'); return i ? i.value : null; })()`);
const buttonLabel = () =>
  cdp.eval(`(() => { const b = document.querySelector('#rih-a11y button'); return b ? b.getAttribute('aria-label') : null; })()`);

const checks = {};
function check(name, hard, pass, detail) {
  checks[name] = { hard, pass, detail };
}

const initialHash = await canvasHash();
const label = await buttonLabel();

// Tab 1: canvas, Tab 2: button, Tab 3: text input.
await cdp.tab();
await cdp.tab();
const onButton = await active();
const reachedButton = onButton?.tag === "button";
check("tab-reaches-button", true, reachedButton, `activeElement after 2 Tabs: ${JSON.stringify(onButton)}`);

let enterChanged = false;
let spaceRestored = false;
if (reachedButton) {
  await cdp.key("Enter", "Enter", 13, { text: "\r" });
  await sleep(250);
  const afterEnter = await canvasHash();
  enterChanged = afterEnter !== null && initialHash !== null && afterEnter !== initialHash;
  await cdp.key(" ", "Space", 32, { text: " " });
  await sleep(250);
  const afterSpace = await canvasHash();
  spaceRestored = afterSpace !== null && afterSpace === initialHash;
}
check(
  "enter-activates-button",
  true,
  enterChanged,
  `Enter on focused button (${label ?? "?"}) changed the rendered canvas`,
);
check(
  "space-activates-button",
  true,
  spaceRestored,
  "Space on the focused button toggled the accent back to the original canvas frame",
);

await cdp.tab();
const onInput = await active();
const reachedInput = onInput?.tag === "input";
check("tab-reaches-text-input", true, reachedInput, `activeElement: ${JSON.stringify(onInput)}`);

let typedValue = null;
let afterBackspace = null;
if (reachedInput) {
  await cdp.send("Input.insertText", { text: "hello" });
  await sleep(250);
  typedValue = await inputValue();
  await cdp.key("Backspace", "Backspace", 8);
  await sleep(250);
  afterBackspace = await inputValue();
}
check("typing-updates-text-input", true, typedValue === "hello", `input.value after insertText("hello"): ${JSON.stringify(typedValue)}`);
check("backspace-edits-text-input", true, afterBackspace === "hell", `input.value after Backspace: ${JSON.stringify(afterBackspace)}`);

const bridgeLogged = cdp.consoleMessages.some((m) => m.includes("RIH text input demo-text: hello"));
check("bridge-receives-set-value", true, bridgeLogged, "console log 'RIH text input demo-text: hello' observed");

// Shift+Tab from the input returns to the button.
await cdp.tab(8);
const backOnButton = await active();
check(
  "shift-tab-moves-back-to-button",
  true,
  backOnButton?.tag === "button",
  `activeElement after Shift+Tab: ${JSON.stringify(backOnButton)}`,
);

const hardChecksPassed = Object.values(checks).every((c) => !c.hard || c.pass);
const failedHardChecks = Object.entries(checks)
  .filter(([, c]) => c.hard && !c.pass)
  .map(([name]) => name);

const summary = {
  audit: "web-keyboard-check",
  timestamp: new Date().toISOString(),
  url: WEB_DEMO_URL,
  cdpPort: CDP_PORT,
  checks,
  failedHardChecks,
  hardChecksPassed,
  exitCode: hardChecksPassed ? 0 : 1,
};
console.log(JSON.stringify(summary, null, 2));
cdp.ws.close();
await fetch(`${CDP_BASE}/json/close/${target.id}`).catch(() => {});
process.exit(summary.exitCode);
