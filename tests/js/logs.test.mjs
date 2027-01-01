// Offline unit tests for the log stream error parser and snapshot line format.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const logsPath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/features/logs.js",
);
const panelPath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/features/logs-panel.js",
);
const logsSource = fs.readFileSync(logsPath, "utf8");
const panelSource = fs.readFileSync(panelPath, "utf8");

function makeNode(tag = "div") {
  const classes = new Set();
  return {
    tagName: tag.toUpperCase(),
    attributes: {},
    children: [],
    dataset: {},
    listeners: {},
    className: "",
    textContent: "",
    value: "",
    checked: false,
    disabled: false,
    scrollTop: 0,
    scrollHeight: 0,
    classList: {
      add(name) {
        classes.add(name);
      },
      remove(name) {
        classes.delete(name);
      },
      toggle(name, force) {
        if (force === undefined ? !classes.has(name) : force) classes.add(name);
        else classes.delete(name);
      },
      contains(name) {
        return classes.has(name);
      },
    },
    appendChild(child) {
      this.children.push(child);
      return child;
    },
    replaceChildren(...children) {
      this.children = children;
    },
    insertAdjacentElement() {},
    addEventListener(type, handler) {
      this.listeners[type] = handler;
    },
    querySelectorAll() {
      return [];
    },
    setAttribute(name, value) {
      this.attributes[name] = String(value);
    },
  };
}

function loadLogs(fetchImpl, parseErrorBody) {
  const nodes = new Map();
  const getNode = (id) => {
    if (!nodes.has(id)) nodes.set(id, makeNode());
    return nodes.get(id);
  };
  const notifiedErrors = [];
  const notifications = [];
  const panel = {
    output: makeNode("pre"),
    serviceSelect: makeNode("select"),
    query: () => "stack=web_app&level=INFO",
    pauseAuto() {},
    resumeAuto() {},
  };
  panel.serviceSelect.value = "web_app";
  const hl = {
    statusDot() {
      return makeNode("span");
    },
    setBusy() {},
    notify(message, ok) {
      notifications.push({ message, ok });
    },
    notifyError(error) {
      notifiedErrors.push(error);
    },
    parseErrorBody,
  };
  const context = {
    window: {
      hlLogsPanel: { init: () => panel },
    },
    document: {
      getElementById: getNode,
      createTextNode: (text) => ({ text }),
    },
    fetch: fetchImpl,
    AbortController,
    Error,
    Promise,
  };
  vm.runInNewContext(logsSource, context, { filename: logsPath });
  context.window.hlLogs(hl);
  return {
    click: () => getNode("stream-logs").listeners.click(),
    panel,
    notifiedErrors,
    notifications,
  };
}

test("non-2xx stream responses parse the six-key JSON schema", async () => {
  const calls = [];
  const body = JSON.stringify({
    error: "unknown log level 'bogus'",
    code: "invalid_request",
    field: "level",
    title: "Invalid request",
    detail: "The level query value is not recognized.",
    remediation: "Choose trace, debug, info, warn, or error.",
  });
  const response = {
    type: "basic",
    ok: false,
    status: 400,
    statusText: "Bad Request",
    text: async () => body,
  };
  const logs = loadLogs(
    async () => response,
    (res, text, status) => {
      calls.push({ res, text, status });
      return null;
    },
  );
  await logs.click();
  assert.equal(logs.notifiedErrors.length, 1);
  const error = logs.notifiedErrors[0];
  assert.equal(error.message, "unknown log level 'bogus'");
  assert.equal(error.code, "invalid_request");
  assert.equal(error.field, "level");
  assert.equal(error.title, "Invalid request");
  assert.equal(error.detail, "The level query value is not recognized.");
  assert.equal(error.remediation, "Choose trace, debug, info, warn, or error.");
  assert.equal(error.status, 400);
});

test("non-2xx stream responses fall back to hl.parseErrorBody", async () => {
  const response = {
    type: "basic",
    ok: false,
    status: 502,
    statusText: "Bad Gateway",
    text: async () => "<html>bad gateway</html>",
  };
  let parsed = 0;
  const logs = loadLogs(
    async () => response,
    (res, text, status) => {
      parsed += 1;
      assert.equal(res, response);
      assert.equal(text, "<html>bad gateway</html>");
      assert.equal(status, 502);
      return "Upstream returned HTTP 502 HTML error page.";
    },
  );
  await logs.click();
  assert.equal(parsed, 1);
  assert.equal(logs.notifiedErrors.length, 1);
  const error = logs.notifiedErrors[0];
  assert.equal(error.message, "Upstream returned HTTP 502 HTML error page.");
  assert.equal(error.status, 502);
  assert.equal(error.title, null);
});

test("stream failure falls back to status text when body parsing yields nothing", async () => {
  const response = {
    type: "basic",
    ok: false,
    status: 503,
    statusText: "Service Unavailable",
    text: async () => "not json",
  };
  const logs = loadLogs(
    async () => response,
    () => null,
  );
  await logs.click();
  assert.equal(logs.notifiedErrors.length, 1);
  const error = logs.notifiedErrors[0];
  assert.equal(error.message, "503 Service Unavailable");
  assert.equal(error.code, null);
  assert.equal(error.field, null);
  assert.equal(error.title, null);
  assert.equal(error.detail, null);
  assert.equal(error.remediation, null);
  assert.equal(error.status, 503);
});

test("snapshot line formatting includes container when present", async () => {
  const nodes = new Map();
  const getNode = (id) => {
    if (!nodes.has(id)) nodes.set(id, makeNode());
    return nodes.get(id);
  };
  for (const [id, value] of [
    ["log-level", "INFO"],
    ["log-lines", "200"],
    ["log-mode", "substring"],
    ["log-interval", "15"],
  ]) {
    getNode(id).value = value;
  }
  let refresher = null;
  let pending = null;
  const apiOptions = [];
  const hl = {
    wireQuickRanges() {},
    registerRefresher(view, fn) {
      assert.equal(view, "logs");
      refresher = fn;
    },
    isAuthenticated: () => true,
    datetimeLocalToIso: () => null,
    withBusy(_button, action) {
      pending = action();
      return pending;
    },
    api: async (_url, options) => {
      apiOptions.push(options);
      return {
        lines: [
          {
            timestamp: "2026-01-01T00:00:00Z",
            stack: "web_app",
            container: "web_app-web-1",
            severity: "INFO",
            message: "hello",
          },
          {
            timestamp: "2026-01-01T00:00:01Z",
            stack: "web_app",
            container: "",
            severity: "WARN",
            message: "no container",
          },
        ],
        stacks: ["web_app"],
        truncated: false,
      };
    },
    notify() {},
  };
  const context = {
    window: {
      hlCore: hl,
      hlLogsPanelAuto: () => ({
        start() {},
        stop() {},
        pause() {},
        resume() {},
      }),
    },
    document: {
      getElementById: getNode,
      createElement: (tag) => makeNode(tag),
    },
    URLSearchParams,
    navigator: {},
    Promise,
    Error,
  };
  vm.runInNewContext(panelSource, context, { filename: panelPath });
  context.window.hlLogsPanel.init(hl, () => false);
  assert.equal(typeof refresher, "function");
  refresher();
  await pending;
  assert.equal(
    getNode("logs-output").textContent,
    "2026-01-01T00:00:00Z web_app web_app-web-1 INFO hello\n" +
      "2026-01-01T00:00:01Z web_app WARN no container",
  );
  assert.equal(apiOptions.at(-1).passive, true);
});

// F-37: loadSnapshot() is private, so the refresher hook (which returns
// loadSnapshot(true)) is the public seam for asserting the promise flows out.
test("loadSnapshot returns the hl.withBusy promise", async () => {
  const nodes = new Map();
  const getNode = (id) => {
    if (!nodes.has(id)) nodes.set(id, makeNode());
    return nodes.get(id);
  };
  let refresher = null;
  let busyButton = null;
  const busyPromise = Promise.resolve();
  const hl = {
    wireQuickRanges() {},
    registerRefresher(view, fn) {
      assert.equal(view, "logs");
      refresher = fn;
    },
    isAuthenticated: () => true,
    datetimeLocalToIso: () => null,
    withBusy(button, _action) {
      busyButton = button;
      return busyPromise;
    },
    api: async () => ({ lines: [], stacks: [], truncated: false }),
    notify() {},
  };
  const context = {
    window: {
      hlCore: hl,
      hlLogsPanelAuto: () => ({
        start() {},
        stop() {},
        pause() {},
        resume() {},
      }),
    },
    document: {
      getElementById: getNode,
      createElement: (tag) => makeNode(tag),
    },
    URLSearchParams,
    navigator: {},
    Promise,
    Error,
  };
  vm.runInNewContext(panelSource, context, { filename: panelPath });
  context.window.hlLogsPanel.init(hl, () => false);
  assert.equal(typeof refresher, "function");
  const result = refresher();
  assert.ok(result instanceof Promise);
  assert.equal(result, busyPromise);
  assert.equal(busyButton, getNode("load-logs"));
  await result;
});

test("completed log stream releases its controller before the next stream", async () => {
  const signals = [];
  const doneResponse = () => ({
    type: "basic",
    ok: true,
    status: 200,
    body: {
      getReader() {
        return {
          async read() {
            return { done: true };
          },
          async cancel() {},
        };
      },
    },
  });
  const logs = loadLogs(
    async (_url, options) => {
      signals.push(options.signal);
      return doneResponse();
    },
    () => null,
  );
  await logs.click();
  assert.equal(signals.length, 1);
  await logs.click();
  assert.equal(signals.length, 2);
  assert.equal(
    signals[0].aborted,
    false,
    "the completed stream controller must not be treated as active",
  );
});
