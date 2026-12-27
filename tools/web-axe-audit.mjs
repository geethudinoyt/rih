#!/usr/bin/env node
// Rule-based WCAG scan of the RIH WebAssembly demo with axe-core, driven over
// the Chrome DevTools Protocol against an ALREADY RUNNING headless Chrome
// (same prerequisites as tools/web-a11y-audit.mjs: serve docs/web-demo and
// start Chrome with --remote-debugging-port=9344).
//
// It downloads axe-core from jsDelivr (network required), injects it into the
// demo page and runs `axe.run(document)`.
//
// Env: CDP_PORT (9344), WEB_DEMO_URL (http://127.0.0.1:8137/), AXE_VERSION (4.10.2).
// Output: JSON { violations, incomplete, passes, testEngine } on stdout.
// Exit codes: 0 = no violations, 1 = violations found, 2 = could not run.
// Scope: automated rule-based evidence for the standalone demo only; it does
// not replace manual keyboard/screen-reader acceptance.

import process from "node:process";

const CDP_PORT = Number.parseInt(process.env.CDP_PORT ?? "9344", 10);
const WEB_DEMO_URL = process.env.WEB_DEMO_URL ?? "http://127.0.0.1:8137/";
const AXE_VERSION = process.env.AXE_VERSION ?? "4.10.2";
const CDP_BASE = `http://127.0.0.1:${CDP_PORT}`;
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function fail(message, code = 2) {
  console.error(`web-axe-audit: ${message}`);
  process.exit(code);
}

let axeSource;
try {
  const response = await fetch(`https://cdn.jsdelivr.net/npm/axe-core@${AXE_VERSION}/axe.min.js`);
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  axeSource = await response.text();
} catch (error) {
  fail(`could not download axe-core ${AXE_VERSION}: ${error.message}`);
}

let target;
try {
  const response = await fetch(`${CDP_BASE}/json/new?about:blank`, { method: "PUT" });
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  target = await response.json();
} catch (error) {
  fail(`cannot reach Chrome DevTools at ${CDP_BASE}: ${error.message}`);
}

const ws = new WebSocket(target.webSocketDebuggerUrl);
let nextId = 1;
const pending = new Map();
ws.addEventListener("message", (event) => {
  const message = JSON.parse(String(event.data));
  if (message.id !== undefined && pending.has(message.id)) {
    pending.get(message.id)(message);
    pending.delete(message.id);
  }
});
await new Promise((resolve) => ws.addEventListener("open", resolve));
const send = (method, params = {}) =>
  new Promise((resolve) => {
    const id = nextId++;
    pending.set(id, resolve);
    ws.send(JSON.stringify({ id, method, params }));
  });

await send("Page.enable");
await send("Runtime.enable");
await send("Page.navigate", { url: WEB_DEMO_URL });
await sleep(Number.parseInt(process.env.WEB_DEMO_SETTLE_MS ?? "2500", 10));

const injected = await send("Runtime.evaluate", { expression: axeSource, returnByValue: true });
if (injected.result?.exceptionDetails) {
  fail(`axe-core injection failed: ${JSON.stringify(injected.result.exceptionDetails).slice(0, 300)}`);
}

const result = await send("Runtime.evaluate", {
  expression: `axe.run(document, { resultTypes: ['violations', 'incomplete', 'passes'] }).then((r) => JSON.stringify({
    axeVersion: axe.version,
    violations: r.violations.map((v) => ({ id: v.id, impact: v.impact, help: v.help, nodes: v.nodes.length, targets: v.nodes.slice(0, 3).map((n) => n.target.join(' ')) })),
    incomplete: r.incomplete.map((v) => ({ id: v.id, impact: v.impact, nodes: v.nodes.length })),
    passes: r.passes.length,
    testEngine: r.testEngine
  }))`,
  awaitPromise: true,
  returnByValue: true,
});
const value = result.result?.result?.value;
if (value === undefined) fail(`axe.run returned nothing: ${JSON.stringify(result).slice(0, 300)}`);
const summary = JSON.parse(value);
console.log(JSON.stringify({ audit: "web-axe-audit", timestamp: new Date().toISOString(), url: WEB_DEMO_URL, ...summary }, null, 2));
ws.close();
await fetch(`${CDP_BASE}/json/close/${target.id}`).catch(() => {});
process.exit(summary.violations.length === 0 ? 0 : 1);
