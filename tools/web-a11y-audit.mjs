#!/usr/bin/env node
// Automated browser accessibility audit for the RIH WebAssembly demo (`web_demo`).
//
// This script drives an ALREADY RUNNING headless Chrome over the Chrome DevTools
// Protocol. It starts neither Chrome nor the static server.
//
// Prerequisites:
//   1. Build/generate the wasm bindings into docs/web-demo/pkg (gitignored) and
//      serve the demo, e.g.:
//        python -m http.server 8137 --directory docs/web-demo
//   2. Start headless Chrome with remote debugging, e.g.:
//        chrome --headless=new --remote-debugging-port=9344 \
//          --user-data-dir=<temp dir> --no-first-run \
//          --no-default-browser-check --disable-extensions about:blank
//
// Environment overrides:
//   CDP_PORT           Chrome remote debugging port (default 9344)
//   WEB_DEMO_URL       page under audit (default http://127.0.0.1:8137/)
//   WEB_DEMO_SETTLE_MS wait after the page load event for wasm init (default 1500)
//
// What it checks:
//   - Full accessibility tree (Accessibility.getFullAXTree): node counts, and
//     role/name/focusable/focused for button, textbox, link, canvas and img roles.
//   - Accessible names on at least one button and one textbox (hard check).
//   - Tab traversal (up to 8 presses via Input.dispatchKeyEvent): focus order
//     from document.activeElement, whether the button and text input are
//     reachable, whether focus moves, and computed :focus-visible outline.
//   - Canvas accessible name / aria attributes (informational, reported honestly).
//
// Output: JSON summary on stdout.
// Exit codes: 0 = all hard checks passed, 1 = a hard check failed,
//             2 = audit could not run (server/CDP/navigation/protocol error).
//
// Scope: this is automated evidence only. It does not replace a manual
// keyboard-only walkthrough or screen-reader (NVDA/Narrator/VoiceOver) passes.

import process from "node:process";

const CDP_PORT = Number.parseInt(process.env.CDP_PORT ?? "9344", 10);
const WEB_DEMO_URL = process.env.WEB_DEMO_URL ?? "http://127.0.0.1:8137/";
const SETTLE_MS = Number.parseInt(process.env.WEB_DEMO_SETTLE_MS ?? "1500", 10);
const MAX_TABS = 8;
const TAB_DELAY_MS = 120;
const READY_TIMEOUT_MS = 8000;
const PROTOCOL_TIMEOUT_MS = 20000;
const CDP_BASE = `http://127.0.0.1:${CDP_PORT}`;
const INTERESTING_ROLES = new Set(["button", "textbox", "link", "canvas", "img", "image"]);

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function cdpFetch(path, init) {
  let response;
  try {
    response = await fetch(`${CDP_BASE}${path}`, init);
  } catch (error) {
    throw new Error(
      `Cannot reach Chrome DevTools at ${CDP_BASE}${path}: ${error.message}. ` +
        `Is Chrome running with --remote-debugging-port=${CDP_PORT}?`,
    );
  }
  if (!response.ok) {
    throw new Error(`CDP HTTP ${path} returned ${response.status}`);
  }
  return response;
}

class CdpConnection {
  constructor(wsUrl) {
    this.nextId = 1;
    this.pending = new Map();
    this.listeners = new Map();
    this.ws = new WebSocket(wsUrl);
    this.ws.addEventListener("message", (event) => {
      let message;
      try {
        message = JSON.parse(typeof event.data === "string" ? event.data : String(event.data));
      } catch {
        return;
      }
      if (message.id !== undefined) {
        const pending = this.pending.get(message.id);
        if (!pending) return;
        this.pending.delete(message.id);
        clearTimeout(pending.timer);
        if (message.error) {
          const data = message.error.data ? ` (${message.error.data})` : "";
          pending.reject(new Error(`${pending.method}: ${message.error.message}${data}`));
        } else {
          pending.resolve(message.result ?? {});
        }
        return;
      }
      if (message.method) {
        for (const handler of this.listeners.get(message.method) ?? []) {
          try {
            handler(message.params ?? {});
          } catch {
            // Event handlers are advisory; protocol replies carry the audit data.
          }
        }
      }
    });
    this.ws.addEventListener("close", () => {
      for (const pending of this.pending.values()) {
        clearTimeout(pending.timer);
        pending.reject(new Error("CDP WebSocket closed before reply"));
      }
      this.pending.clear();
    });
  }

  static async connect(wsUrl) {
    const connection = new CdpConnection(wsUrl);
    await new Promise((resolve, reject) => {
      const timer = setTimeout(
        () => reject(new Error("Timed out opening CDP WebSocket")),
        PROTOCOL_TIMEOUT_MS,
      );
      connection.ws.addEventListener(
        "open",
        () => {
          clearTimeout(timer);
          resolve();
        },
        { once: true },
      );
      connection.ws.addEventListener(
        "error",
        () => {
          clearTimeout(timer);
          reject(new Error("CDP WebSocket connection error"));
        },
        { once: true },
      );
    });
    return connection;
  }

  on(method, handler) {
    if (!this.listeners.has(method)) this.listeners.set(method, new Set());
    this.listeners.get(method).add(handler);
    return () => this.listeners.get(method)?.delete(handler);
  }

  send(method, params = {}) {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`${method}: timed out after ${PROTOCOL_TIMEOUT_MS} ms`));
      }, PROTOCOL_TIMEOUT_MS);
      this.pending.set(id, { resolve, reject, timer, method });
      try {
        this.ws.send(JSON.stringify({ id, method, params }));
      } catch (error) {
        clearTimeout(timer);
        this.pending.delete(id);
        reject(error);
      }
    });
  }

  close() {
    try {
      this.ws.close();
    } catch {
      // Already closed.
    }
  }
}

function axProperties(node) {
  const properties = {};
  for (const property of node.properties ?? []) {
    properties[property.name] = property.value?.value;
  }
  return properties;
}

function summarizeAxNode(node) {
  const properties = axProperties(node);
  return {
    role: node.role?.value ?? "",
    name: node.name?.value ?? "",
    focusable: Boolean(properties.focusable),
    focused: Boolean(properties.focused),
  };
}

const DEMO_READY_EXPR = `(() => {
  const canvas = document.querySelector("#rih-root canvas");
  const mount = document.getElementById("rih-a11y");
  return Boolean(canvas && mount && mount.querySelector("button") && mount.querySelector("input"));
})()`;

const ACTIVE_ELEMENT_EXPR = `(() => {
  const el = document.activeElement;
  if (!el) return null;
  const style = getComputedStyle(el);
  const outlineWidth = parseFloat(style.outlineWidth) || 0;
  return {
    tagName: el.tagName.toLowerCase(),
    id: el.id || null,
    ariaLabel: el.getAttribute("aria-label"),
    textContent: (el.textContent || "").replace(/\\s+/g, " ").trim().slice(0, 80),
    role: el.getAttribute("role"),
    type: el.getAttribute("type"),
    semanticId: el.getAttribute("data-rih-semantic-id"),
    tabIndex: el.tabIndex,
    isDocumentRoot: el === document.body || el === document.documentElement,
    matchesFocusVisible: el.matches(":focus-visible"),
    outline: {
      style: style.outlineStyle,
      width: style.outlineWidth,
      color: style.outlineColor,
      offset: style.outlineOffset,
      visible: style.outlineStyle !== "none" && outlineWidth > 0,
    },
    documentHasFocus: document.hasFocus(),
  };
})()`;

const CANVAS_EXPR = `(() => {
  const canvas = document.querySelector("#rih-root canvas");
  if (!canvas) return { present: false };
  const attributes = {};
  for (const attr of Array.from(canvas.attributes)) attributes[attr.name] = attr.value;
  const sources = {
    ariaLabel: canvas.getAttribute("aria-label"),
    ariaLabelledby: canvas.getAttribute("aria-labelledby"),
    ariaDescribedby: canvas.getAttribute("aria-describedby"),
    ariaDescription: canvas.getAttribute("aria-description"),
    title: canvas.getAttribute("title"),
  };
  const nonEmpty = (value) => typeof value === "string" && value.trim().length > 0;
  const ariaOnly = Object.fromEntries(
    Object.entries(attributes).filter(([name]) => name.startsWith("aria-") || name === "role"),
  );
  return {
    present: true,
    tagName: canvas.tagName.toLowerCase(),
    attributes,
    ariaAttributes: ariaOnly,
    accessibleNameSources: sources,
    hasAccessibleNameAttribute:
      nonEmpty(sources.ariaLabel) || nonEmpty(sources.ariaLabelledby) || nonEmpty(sources.title),
    hasAriaAttributes: Object.keys(ariaOnly).length > 0,
    fallbackText: (canvas.textContent || "").trim(),
    tabIndex: canvas.tabIndex,
    boundingBox: (() => {
      const rect = canvas.getBoundingClientRect();
      return { x: rect.x, y: rect.y, width: rect.width, height: rect.height };
    })(),
  };
})()`;

function focusKey(stop) {
  if (!stop) return "<null>";
  if (stop.isDocumentRoot) return `<${stop.tagName}>`;
  return [stop.tagName, stop.id ?? "", stop.semanticId ?? "", stop.type ?? "", stop.textContent].join("|");
}

function isButtonStop(stop) {
  if (!stop || stop.isDocumentRoot) return false;
  return stop.tagName === "button" || (stop.role ?? "").toLowerCase() === "button";
}

function isTextInputStop(stop) {
  if (!stop || stop.isDocumentRoot) return false;
  if (stop.tagName === "textarea") return true;
  if (stop.tagName === "input" && (stop.type ?? "text").toLowerCase() === "text") return true;
  return (stop.role ?? "").toLowerCase() === "textbox";
}

async function main() {
  const url = new URL(WEB_DEMO_URL).href;
  if (!Number.isFinite(CDP_PORT) || CDP_PORT <= 0) {
    throw new Error(`Invalid CDP_PORT: ${process.env.CDP_PORT}`);
  }

  let version = null;
  try {
    version = await (await cdpFetch("/json/version")).json();
  } catch {
    // cdpFetch for /json/new below reports a clearer connection error.
  }

  try {
    await fetch(url, { cache: "no-store" });
  } catch (error) {
    throw new Error(
      `Demo server ${url} is not reachable: ${error.message}. ` +
        `Start it with: python -m http.server 8137 --directory docs/web-demo`,
    );
  }

  const target = await (await cdpFetch("/json/new?about:blank", { method: "PUT" })).json();
  if (!target.id || !target.webSocketDebuggerUrl) {
    throw new Error("Chrome /json/new did not return a debuggable page target");
  }

  const cdp = await CdpConnection.connect(target.webSocketDebuggerUrl);
  try {
    await cdp.send("Page.enable");
    await cdp.send("Runtime.enable");
    await cdp.send("Accessibility.enable");
    await cdp.send("Page.bringToFront");

    const evaluate = async (expression) => {
      const reply = await cdp.send("Runtime.evaluate", {
        expression,
        returnByValue: true,
        awaitPromise: true,
      });
      if (reply.exceptionDetails) {
        const description =
          reply.exceptionDetails.exception?.description ??
          reply.exceptionDetails.text ??
          "unknown evaluation error";
        throw new Error(`Runtime.evaluate failed: ${description}`);
      }
      return reply.result?.value;
    };

    // 1. Navigate, wait for the load event, then settle for wasm initialization.
    let loadFiredResolve;
    const loadFired = new Promise((resolve) => {
      loadFiredResolve = resolve;
    });
    const offLoad = cdp.on("Page.loadEventFired", () => loadFiredResolve());
    let navigation;
    try {
      navigation = await cdp.send("Page.navigate", { url });
      if (navigation.errorText) {
        throw new Error(`Navigation to ${url} failed: ${navigation.errorText}`);
      }
      await Promise.race([
        loadFired,
        sleep(PROTOCOL_TIMEOUT_MS).then(() => {
          throw new Error(`Timed out waiting for Page.loadEventFired after navigating to ${url}`);
        }),
      ]);
    } finally {
      offLoad();
    }
    await sleep(SETTLE_MS);

    let readyWaitMs = 0;
    while (!(await evaluate(DEMO_READY_EXPR))) {
      if (readyWaitMs >= READY_TIMEOUT_MS) {
        throw new Error(
          `web_demo did not initialize within ${SETTLE_MS + READY_TIMEOUT_MS} ms ` +
            `(expected #rih-root canvas and #rih-a11y button/input). ` +
            `Check docs/web-demo/pkg bindings and the browser console.`,
        );
      }
      await sleep(250);
      readyWaitMs += 250;
    }

    // 2. Full accessibility tree snapshot.
    const { nodes = [] } = await cdp.send("Accessibility.getFullAXTree");
    const roleCounts = {};
    const interestingNodes = [];
    for (const node of nodes) {
      if (node.ignored) continue;
      const summary = summarizeAxNode(node);
      const roleKey = summary.role.toLowerCase();
      roleCounts[summary.role || "(empty)"] = (roleCounts[summary.role || "(empty)"] ?? 0) + 1;
      if (INTERESTING_ROLES.has(roleKey)) interestingNodes.push(summary);
    }
    const ignoredNodes = nodes.filter((node) => node.ignored).length;
    const buttons = interestingNodes.filter((node) => node.role.toLowerCase() === "button");
    const textboxes = interestingNodes.filter((node) => node.role.toLowerCase() === "textbox");
    const canvasAxNodes = interestingNodes.filter((node) =>
      ["canvas", "img", "image"].includes(node.role.toLowerCase()),
    );

    // 3. Canvas accessible name / aria attributes (DOM side plus AX side).
    const canvasDom = await evaluate(CANVAS_EXPR);
    const canvasAxName = canvasAxNodes
      .map((node) => node.name.trim())
      .find((name) => name.length > 0);
    const canvasNamedInAx = Boolean(canvasAxName);
    const canvasHasAriaOrLabel = Boolean(
      canvasDom.present && (canvasDom.hasAccessibleNameAttribute || canvasDom.hasAriaAttributes),
    );

    // 4. Keyboard focus traversal with Tab.
    await evaluate(`(() => {
      const active = document.activeElement;
      if (active && active !== document.body && typeof active.blur === "function") active.blur();
      if (document.scrollingElement) window.scrollTo(0, 0);
      return true;
    })()`);
    const initialActive = await evaluate(ACTIVE_ELEMENT_EXPR);

    const keyEvent = {
      key: "Tab",
      code: "Tab",
      windowsVirtualKeyCode: 9,
      nativeVirtualKeyCode: 9,
      modifiers: 0,
    };
    const focusOrder = [];
    let previousKey = focusKey(initialActive);
    for (let step = 1; step <= MAX_TABS; step += 1) {
      await cdp.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...keyEvent });
      await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", ...keyEvent });
      await sleep(TAB_DELAY_MS);
      const active = await evaluate(ACTIVE_ELEMENT_EXPR);
      const currentKey = focusKey(active);
      const { nodes: stepAxNodes = [] } = await cdp.send("Accessibility.getFullAXTree");
      const axFocused = stepAxNodes
        .filter((node) => !node.ignored)
        .map(summarizeAxNode)
        .filter((node) => node.focused);
      focusOrder.push({
        step,
        changedFromPrevious: currentKey !== previousKey,
        activeElement: active,
        axFocused,
      });
      previousKey = currentKey;
    }

    const stops = focusOrder.map((entry) => entry.activeElement);
    const nonRootStops = stops.filter((stop) => stop && !stop.isDocumentRoot);
    const distinctStops = [...new Set(nonRootStops.map((stop) => focusKey(stop)))];
    const buttonReachableByTab = stops.some(isButtonStop);
    const textInputReachableByTab = stops.some(isTextInputStop);
    const focusMoved = distinctStops.length >= 2;
    const focusIndicatorObserved = nonRootStops.some(
      (stop) => stop.matchesFocusVisible && stop.outline.visible,
    );
    const buttonFocusStops = focusOrder.filter((entry) => isButtonStop(entry.activeElement));
    const textInputFocusStops = focusOrder.filter((entry) => isTextInputStop(entry.activeElement));

    // 5. Checks and JSON summary.
    const buttonHasName = buttons.length >= 1 && buttons.some((node) => node.name.trim().length > 0);
    const textboxHasName =
      textboxes.length >= 1 && textboxes.some((node) => node.name.trim().length > 0);

    const checks = {
      "button-has-accessible-name": {
        hard: true,
        pass: buttonHasName,
        detail: `${buttons.length} button node(s) in AX tree; names: ${JSON.stringify(buttons.map((node) => node.name))}`,
      },
      "textbox-has-accessible-name": {
        hard: true,
        pass: textboxHasName,
        detail: `${textboxes.length} textbox node(s) in AX tree; names: ${JSON.stringify(textboxes.map((node) => node.name))}`,
      },
      "button-reachable-by-tab": {
        hard: true,
        pass: buttonReachableByTab,
        detail: buttonReachableByTab
          ? `reached at Tab step(s) ${buttonFocusStops.map((entry) => entry.step).join(", ")}`
          : `not reached within ${MAX_TABS} Tab presses`,
      },
      "text-input-reachable-by-tab": {
        hard: true,
        pass: textInputReachableByTab,
        detail: textInputReachableByTab
          ? `reached at Tab step(s) ${textInputFocusStops.map((entry) => entry.step).join(", ")}`
          : `not reached within ${MAX_TABS} Tab presses`,
      },
      "focus-moves-with-tab": {
        hard: true,
        pass: focusMoved,
        detail: `${distinctStops.length} distinct non-document focus stop(s) over ${MAX_TABS} Tab presses`,
      },
      "focus-indicator-observed": {
        hard: false,
        pass: focusIndicatorObserved,
        detail:
          "Computed :focus-visible outline on focused non-document stops; not a manual visual review.",
      },
      "canvas-has-accessible-name-or-aria": {
        hard: false,
        pass: canvasNamedInAx || canvasHasAriaOrLabel,
        detail:
          `AX canvas/image nodes: ${JSON.stringify(canvasAxNodes)}; ` +
          `DOM name attribute: ${Boolean(canvasDom.present && canvasDom.hasAccessibleNameAttribute)}; ` +
          `DOM aria/role attributes: ${JSON.stringify(canvasDom.present ? canvasDom.ariaAttributes : null)}. ` +
          "Informational only; not a hard failure in this audit.",
      },
    };

    const failedHardChecks = Object.entries(checks)
      .filter(([, check]) => check.hard && !check.pass)
      .map(([name]) => name);

    const summary = {
      audit: "web-a11y-audit",
      timestamp: new Date().toISOString(),
      url,
      cdpPort: CDP_PORT,
      browser: version?.Browser ?? null,
      userAgent: version?.["User-Agent"] ?? null,
      protocolVersion: version?.["Protocol-Version"] ?? null,
      node: process.version,
      platform: process.platform,
      timing: { settleMs: SETTLE_MS, extraReadyWaitMs: readyWaitMs },
      axTree: {
        totalNodes: nodes.length,
        ignoredNodes,
        nonIgnoredNodes: nodes.length - ignoredNodes,
        roleCounts,
        interestingRoles: [...INTERESTING_ROLES],
        interestingNodes,
      },
      canvas: {
        dom: canvasDom,
        axNodes: canvasAxNodes,
        namedInAx: canvasNamedInAx,
      },
      keyboard: {
        maxTabs: MAX_TABS,
        initialActiveElement: initialActive,
        documentHasFocusAtSomeStep: stops.some((stop) => stop.documentHasFocus),
        focusOrder,
        distinctFocusStops: distinctStops.length,
        buttonReachableByTab,
        textInputReachableByTab,
        focusMoved,
        focusIndicatorObserved,
      },
      checks,
      failedHardChecks,
      hardChecksPassed: failedHardChecks.length === 0,
      exitCode: failedHardChecks.length === 0 ? 0 : 1,
    };

    console.log(JSON.stringify(summary, null, 2));
    process.exitCode = summary.exitCode;
  } finally {
    try {
      await cdpFetch(`/json/close/${target.id}`);
    } catch {
      // Target may already be gone.
    }
    cdp.close();
  }
}

main().catch((error) => {
  console.error(
    JSON.stringify(
      { audit: "web-a11y-audit", error: error?.message ?? String(error) },
      null,
      2,
    ),
  );
  process.exitCode = 2;
});
