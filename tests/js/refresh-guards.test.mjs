// Behavioral tests for stale-request guards and post-sign-out response drops.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const uiDir = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js",
);
const domSource = fs.readFileSync(path.join(uiDir, "core/dom.js"), "utf8");
const helpersSource = fs.readFileSync(
  path.join(uiDir, "core/helpers.js"),
  "utf8",
);
const statusSource = fs.readFileSync(
  path.join(uiDir, "features/status.js"),
  "utf8",
);

function makeNode(tag = "div") {
  const classes = new Set();
  return {
    tagName: tag.toUpperCase(),
    textContent: "",
    className: "",
    value: "",
    title: "",
    placeholder: "",
    dataset: {},
    attributes: {},
    children: [],
    listeners: {},
    disabled: false,
    checked: false,
    selected: false,
    removed: false,
    classList: {
      add(name) {
        classes.add(name);
      },
      remove(name) {
        classes.delete(name);
      },
      toggle(name, force) {
        const on = force === undefined ? !classes.has(name) : force;
        if (on) classes.add(name);
        else classes.delete(name);
        return on;
      },
      contains(name) {
        return classes.has(name);
      },
    },
    setAttribute(name, value) {
      this.attributes[name] = String(value);
    },
    appendChild(child) {
      this.children.push(child);
      return child;
    },
    replaceChildren(...children) {
      this.children = children;
    },
    remove() {
      this.removed = true;
    },
    addEventListener(type, handler) {
      this.listeners[type] = handler;
    },
    querySelectorAll() {
      return [];
    },
  };
}

function loadDomCore() {
  let authenticated = true;
  const nodes = new Map();
  const getNode = (id) => {
    if (!nodes.has(id)) nodes.set(id, makeNode());
    return nodes.get(id);
  };
  const context = {
    window: {
      hlCore: {
        el: (tag) => makeNode(tag),
      },
    },
    document: {
      getElementById: getNode,
      querySelector: () => null,
      querySelectorAll: () => [],
    },
    setTimeout: () => 1,
    clearTimeout() {},
  };
  context.window.hlCore.isAuthenticated = () => authenticated;
  vm.runInNewContext(domSource, context, { filename: "dom.js" });
  return {
    core: context.window.hlCore,
    setAuthenticated(value) {
      authenticated = value;
    },
  };
}

test("request tokens drop stale responses and reject unauthenticated checks", () => {
  const { core, setAuthenticated } = loadDomCore();
  const first = core.beginRequest("status");
  assert.equal(core.isCurrentRequest("status", first), true);

  const second = core.beginRequest("status");
  assert.equal(core.isCurrentRequest("status", first), false);
  assert.equal(core.isCurrentRequest("status", second), true);

  core.invalidateRequests();
  assert.equal(core.isCurrentRequest("status", second), false);

  const third = core.beginRequest("status");
  setAuthenticated(false);
  assert.equal(core.isCurrentRequest("status", third), false);
  setAuthenticated(true);
  assert.equal(core.isCurrentRequest("status", third), true);

  let refresherCalls = 0;
  core.registerRefresher("status", () => {
    refresherCalls += 1;
  });
  setAuthenticated(false);
  core.show("status");
  assert.equal(refresherCalls, 0);
  setAuthenticated(true);
  core.show("status");
  assert.equal(refresherCalls, 1);
});

test("stackSelect drops stale dropdown writes", async () => {
  const select = makeNode("select");
  const nodes = new Map([["journal-stack", select]]);
  const context = {
    window: {},
    document: {
      getElementById: (id) => nodes.get(id) || null,
      createElement: (tag) => makeNode(tag),
    },
  };
  vm.runInNewContext(helpersSource, context, { filename: "helpers.js" });
  let current = false;
  const hl = {
    api: async () => ({ stacks: [{ name: "web_app" }] }),
    isCurrentRequest: () => current,
  };
  context.window.hlHelpers(hl);

  await hl.stackSelect("journal-stack", true, 1);
  assert.equal(select.children.length, 0, "stale response must not write");
  current = true;
  await hl.stackSelect("journal-stack", true, 2);
  assert.equal(select.children.length, 2);
  assert.equal(select.children[0].textContent, "All stacks");
  assert.equal(select.children[1].value, "web_app");
});

test("status refresher drops stale, signed-out, and invalidated responses", async () => {
  const { core, setAuthenticated } = loadDomCore();
  const renders = [];
  const notifications = [];
  const refreshers = {};
  const nodes = new Map();
  const getNode = (id) => {
    if (!nodes.has(id)) nodes.set(id, makeNode());
    return nodes.get(id);
  };
  core.wire = () => {};
  core.withBusy = (_button, action) => action();
  core.notify = (message, ok) => notifications.push({ message, ok });
  core.notifyError = (error) => notifications.push({ error, ok: false });
  const pending = [];
  const apiCalls = [];
  core.api = (url) => {
    apiCalls.push(url);
    return new Promise((resolve) => pending.push({ url, resolve }));
  };
  const originalRegister = core.registerRefresher;
  core.registerRefresher = (view, fn) => {
    refreshers[view] = fn;
    originalRegister(view, fn);
  };
  const context = {
    window: {
      hlCore: core,
      hlStatusCards: () => ({
        render(_box, maintenance, osUpdates) {
          renders.push({ maintenance, osUpdates });
        },
      }),
    },
    document: {
      getElementById: getNode,
      querySelector: () => null,
      querySelectorAll: () => [],
    },
    Promise,
  };
  vm.runInNewContext(statusSource, context, { filename: "status.js" });
  context.window.hlStatus(core);
  const refresh = refreshers.status;

  setAuthenticated(false);
  await refresh();
  assert.equal(apiCalls.length, 0, "signed-out refresh must not call API");

  setAuthenticated(true);
  const first = refresh();
  const second = refresh();
  assert.deepEqual(apiCalls, [
    "/api/status",
    "/api/os-updates",
    "/api/status",
    "/api/os-updates",
  ]);
  pending[0].resolve({ warnings: [] });
  pending[1].resolve({});
  await first;
  assert.equal(renders.length, 0, "stale first response must not render");
  assert.equal(notifications.length, 0);
  pending[2].resolve({ warnings: ["disk"] });
  pending[3].resolve({});
  await second;
  assert.equal(renders.length, 1);
  assert.equal(notifications.length, 1);
  assert.equal(notifications[0].message, "Status refreshed with 1 warning(s).");

  const third = refresh();
  core.invalidateRequests();
  pending[4].resolve({ warnings: [] });
  pending[5].resolve({});
  await third;
  assert.equal(renders.length, 1, "post-sign-out response must not render");
  assert.equal(notifications.length, 1);
});

const flush = () => new Promise((resolve) => setImmediate(resolve));

function makeHarness(extraWindow = {}) {
  const { core, setAuthenticated } = loadDomCore();
  const nodes = new Map();
  const getNode = (id) => {
    if (!nodes.has(id)) nodes.set(id, makeNode());
    return nodes.get(id);
  };
  const apiCalls = [];
  const pending = [];
  core.api = (url, options) => {
    apiCalls.push({ url, options });
    return new Promise((resolve, reject) => {
      pending.push({ url, options, resolve, reject, taken: false });
    });
  };
  const notifications = [];
  core.notify = (message, ok) => {
    notifications.push({ message, ok });
  };
  core.notifyError = (error) => {
    notifications.push({ error, ok: false });
  };
  core.wire = () => {};
  core.el = (tag, className, text) => {
    const node = makeNode(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  };
  core.displayText = (value) =>
    value === null || value === undefined || value === "" ? "-" : String(value);
  core.table = () => makeNode("table");
  core.statusDot = () => makeNode("span");
  core.validationError = (field, message) =>
    Object.assign(new Error(message), { field });
  core.print = () => {};
  const refreshers = {};
  core.registerRefresher = (view, fn) => {
    refreshers[view] = fn;
  };
  const context = {
    window: { hlCore: core, ...extraWindow },
    document: {
      getElementById: getNode,
      createElement: (tag) => makeNode(tag),
      createTextNode: (text) => ({ textContent: text }),
      querySelector: () => null,
      querySelectorAll: () => [],
      body: makeNode("body"),
    },
    URLSearchParams,
    Promise,
    Error,
    Date,
  };
  return {
    core,
    setAuthenticated,
    context,
    getNode,
    apiCalls,
    pending,
    notifications,
    refreshers,
  };
}

function loadModule(harness, file) {
  vm.runInNewContext(helpersSource, harness.context, {
    filename: "helpers.js",
  });
  harness.context.window.hlHelpers(harness.core);
  const source = fs.readFileSync(path.join(uiDir, file), "utf8");
  vm.runInNewContext(source, harness.context, { filename: file });
}

function nextPending(harness, url) {
  const entry = harness.pending.find((item) => item.url === url && !item.taken);
  assert.ok(entry, "expected pending request for " + url);
  entry.taken = true;
  return entry;
}

test("stack inventory and preset refreshers gate auth and drop stale responses", async () => {
  const h = makeHarness({
    hlStacksActions: () => ({
      actionButton: () => makeNode("button"),
      updateButton: () => makeNode("button"),
      removeButton: () => makeNode("button"),
    }),
  });
  loadModule(h, "features/stacks.js");
  h.context.window.hlStacks(h.core);
  const refresh = h.refreshers.stacks;
  const table = h.getNode("stacks-table");
  const presets = h.getNode("presets-table");

  h.setAuthenticated(false);
  await refresh();
  assert.equal(h.apiCalls.length, 0, "signed-out refresh must not call API");

  h.setAuthenticated(true);
  const first = refresh();
  const second = refresh();
  assert.deepEqual(
    h.pending.map((item) => item.url),
    ["/api/stacks", "/api/presets", "/api/stacks", "/api/presets"],
  );
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "stale" }] });
  nextPending(h, "/api/presets").resolve({ presets: [{ name: "stale" }] });
  await first;
  assert.equal(table.children.length, 0, "stale stacks must not write");
  assert.equal(presets.children.length, 0, "stale presets must not write");
  assert.equal(h.notifications.length, 0);
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "web_app" }] });
  nextPending(h, "/api/presets").resolve({ presets: [{ name: "nextcloud" }] });
  await second;
  assert.ok(table.children.length > 0, "current stacks must render");
  assert.ok(presets.children.length > 0, "current presets must render");

  const failed = refresh();
  const current = refresh();
  nextPending(h, "/api/stacks").reject(new Error("stale stacks"));
  nextPending(h, "/api/presets").reject(new Error("stale presets"));
  await failed;
  assert.equal(h.notifications.length, 0, "stale errors must not emit banners");
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "web_app" }] });
  nextPending(h, "/api/presets").resolve({ presets: [] });
  await current;
  assert.equal(h.notifications.length, 0, "silent refresh emits no toasts");

  table.replaceChildren();
  presets.replaceChildren();
  const invalidated = refresh();
  h.core.invalidateRequests();
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "late" }] });
  nextPending(h, "/api/presets").resolve({ presets: [{ name: "late" }] });
  await invalidated;
  assert.equal(table.children.length, 0, "invalidated stacks must not write");
  assert.equal(
    presets.children.length,
    0,
    "invalidated presets must not write",
  );
  assert.equal(h.notifications.length, 0);
});

test("routes refresher gates auth and drops stale, failed, and invalidated responses", async () => {
  const h = makeHarness();
  loadModule(h, "features/routes.js");
  h.context.window.hlRoutes(h.core);
  const refresh = h.refreshers.routes;
  const output = h.getNode("routes-output");

  h.setAuthenticated(false);
  await refresh();
  assert.equal(h.apiCalls.length, 0, "signed-out refresh must not call API");

  h.setAuthenticated(true);
  const first = refresh();
  const second = refresh();
  nextPending(h, "/api/routes").resolve({
    node: "node-1",
    routers: {},
    services: {},
  });
  await first;
  assert.equal(output.children.length, 0, "stale routes must not write");
  assert.equal(h.notifications.length, 0);
  nextPending(h, "/api/routes").resolve({
    node: "node-1",
    routers: {},
    services: {},
  });
  await second;
  assert.ok(output.children.length > 0, "current routes must render");
  assert.equal(h.notifications.length, 1);

  const failed = refresh();
  const current = refresh();
  const beforeFailure = h.notifications.length;
  nextPending(h, "/api/routes").reject(new Error("stale routes"));
  await failed;
  assert.equal(
    h.notifications.length,
    beforeFailure,
    "stale routes failure must not emit a banner",
  );
  nextPending(h, "/api/routes").resolve({
    node: "node-1",
    routers: {},
    services: {},
  });
  await current;
  assert.equal(h.notifications.length, beforeFailure + 1);

  output.replaceChildren();
  const invalidated = refresh();
  h.core.invalidateRequests();
  nextPending(h, "/api/routes").resolve({
    node: "node-1",
    routers: {},
    services: {},
  });
  await invalidated;
  assert.equal(output.children.length, 0, "invalidated routes must not write");
  assert.equal(h.notifications.length, beforeFailure + 1);
});

test("doctor refresher gates auth and drops stale and invalidated responses", async () => {
  const h = makeHarness();
  loadModule(h, "features/panels.js");
  h.context.window.hlPanels(h.core);
  const refresh = h.refreshers.doctor;
  const table = h.getNode("doctor-table");
  const health = h.getNode("doctor-health");

  h.setAuthenticated(false);
  await refresh();
  assert.equal(h.apiCalls.length, 0, "signed-out refresh must not call API");

  h.setAuthenticated(true);
  const first = refresh();
  const second = refresh();
  nextPending(h, "/api/doctor").resolve({ checks: [], healthy: true });
  await first;
  assert.equal(table.children.length, 0, "stale doctor must not write");
  assert.equal(health.children.length, 0, "stale doctor health must not write");
  assert.equal(h.notifications.length, 0);
  nextPending(h, "/api/doctor").resolve({ checks: [], healthy: true });
  await second;
  assert.ok(table.children.length > 0, "current doctor must render");
  assert.ok(health.children.length > 0, "current doctor health must render");
  assert.equal(h.notifications.length, 1);

  const failed = refresh();
  const current = refresh();
  const beforeFailure = h.notifications.length;
  nextPending(h, "/api/doctor").reject(new Error("stale doctor"));
  await failed;
  assert.equal(h.notifications.length, beforeFailure);
  nextPending(h, "/api/doctor").resolve({ checks: [], healthy: false });
  await current;
  assert.equal(h.notifications.length, beforeFailure + 1);

  table.replaceChildren();
  health.replaceChildren();
  const invalidated = refresh();
  h.core.invalidateRequests();
  nextPending(h, "/api/doctor").resolve({ checks: [], healthy: true });
  await invalidated;
  assert.equal(table.children.length, 0, "invalidated doctor must not write");
  assert.equal(
    health.children.length,
    0,
    "invalidated doctor health must not write",
  );
  assert.equal(h.notifications.length, beforeFailure + 1);
});

test("plan and apply-stack refreshers gate auth and drop stale responses", async () => {
  const h = makeHarness();
  loadModule(h, "features/panels.js");
  h.context.window.hlPanels(h.core);
  const refresh = h.refreshers.plan;
  const select = h.getNode("apply-stack");
  const table = h.getNode("plan-table");
  const summary = h.getNode("plan-summary");
  const planValue = { stacks: [], changed: false, ingress: null, dns: null };

  h.setAuthenticated(false);
  await refresh();
  assert.equal(h.apiCalls.length, 0, "signed-out refresh must not call API");

  h.setAuthenticated(true);
  const first = refresh();
  const second = refresh();
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "stale" }] });
  await first;
  assert.equal(select.children.length, 0, "stale apply-stack must not write");
  assert.equal(table.children.length, 0, "stale plan must not write");
  assert.equal(summary.textContent, "");
  assert.equal(h.notifications.length, 0);
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "web_app" }] });
  await flush();
  assert.equal(select.children.length, 2, "current apply-stack options render");
  nextPending(h, "/api/plan").resolve(planValue);
  await second;
  assert.ok(table.children.length > 0, "current plan must render");
  assert.match(summary.textContent, /Everything is up to date/);
  assert.equal(h.notifications.length, 1);

  const failed = refresh();
  const current = refresh();
  nextPending(h, "/api/stacks").reject(new Error("stale stack list"));
  await failed;
  assert.equal(
    h.notifications.length,
    1,
    "stale apply-stack error must not emit a banner",
  );
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "web_app" }] });
  await flush();
  nextPending(h, "/api/plan").resolve(planValue);
  await current;
  assert.equal(h.notifications.length, 2);

  const stalePlan = refresh();
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "web_app" }] });
  await flush();
  const stalePlanRequest = nextPending(h, "/api/plan");
  const currentPlan = refresh();
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "web_app" }] });
  await flush();
  const currentPlanRequest = nextPending(h, "/api/plan");
  table.replaceChildren();
  summary.textContent = "";
  const beforeStalePlan = h.notifications.length;
  stalePlanRequest.resolve({
    stacks: [],
    changed: true,
    ingress: null,
    dns: null,
  });
  await stalePlan;
  assert.equal(table.children.length, 0, "stale plan must not write");
  assert.equal(summary.textContent, "");
  assert.equal(h.notifications.length, beforeStalePlan);
  currentPlanRequest.resolve(planValue);
  await currentPlan;
  assert.ok(table.children.length > 0, "current plan must render");
  assert.equal(h.notifications.length, beforeStalePlan + 1);

  select.replaceChildren();
  const invalidatedStacks = refresh();
  h.core.invalidateRequests();
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "late" }] });
  await invalidatedStacks;
  assert.equal(
    select.children.length,
    0,
    "invalidated apply-stack must not write",
  );
  assert.equal(h.notifications.length, beforeStalePlan + 1);

  const invalidatedPlan = refresh();
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "web_app" }] });
  await flush();
  const invalidatedPlanRequest = nextPending(h, "/api/plan");
  table.replaceChildren();
  summary.textContent = "";
  const beforeInvalidatedPlan = h.notifications.length;
  h.core.invalidateRequests();
  invalidatedPlanRequest.resolve({
    stacks: [],
    changed: true,
    ingress: null,
    dns: null,
  });
  await invalidatedPlan;
  assert.equal(table.children.length, 0, "invalidated plan must not write");
  assert.equal(summary.textContent, "");
  assert.equal(h.notifications.length, beforeInvalidatedPlan);
});

test("secrets and stack-name refreshers gate auth and drop stale responses", async () => {
  const h = makeHarness();
  loadModule(h, "features/secrets.js");
  h.context.window.hlSecrets(h.core);
  const refresh = h.refreshers.secrets;
  const list = h.getNode("secrets-list");
  const setStack = h.getNode("secret-set-stack");
  const rotateStack = h.getNode("secret-rotate-stack");

  h.setAuthenticated(false);
  await refresh();
  assert.equal(h.apiCalls.length, 0, "signed-out refresh must not call API");

  h.setAuthenticated(true);
  const first = refresh();
  const second = refresh();
  nextPending(h, "/api/secrets").resolve({ admin: ["STALE"], stacks: [] });
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "stale" }] });
  await first;
  assert.equal(list.children.length, 0, "stale secrets must not write");
  assert.equal(setStack.children.length, 0, "stale stack names must not write");
  assert.equal(rotateStack.children.length, 0);
  assert.equal(h.notifications.length, 0);
  nextPending(h, "/api/secrets").resolve({ admin: ["API_TOKEN"], stacks: [] });
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "web_app" }] });
  await second;
  assert.ok(list.children.length > 0, "current secrets must render");
  assert.equal(setStack.children.length, 1, "current stack names must render");
  assert.equal(rotateStack.children.length, 1);
  assert.equal(h.notifications.length, 1);

  const failed = refresh();
  const current = refresh();
  nextPending(h, "/api/secrets").reject(new Error("stale secrets"));
  nextPending(h, "/api/stacks").reject(new Error("stale stacks"));
  await failed;
  assert.equal(h.notifications.length, 1, "stale errors must not emit banners");
  nextPending(h, "/api/secrets").resolve({ admin: [], stacks: [] });
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "web_app" }] });
  await current;
  assert.equal(h.notifications.length, 2);

  list.replaceChildren();
  setStack.replaceChildren();
  rotateStack.replaceChildren();
  const invalidated = refresh();
  h.core.invalidateRequests();
  nextPending(h, "/api/secrets").resolve({ admin: ["LATE"], stacks: [] });
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "late" }] });
  await invalidated;
  assert.equal(list.children.length, 0, "invalidated secrets must not write");
  assert.equal(
    setStack.children.length,
    0,
    "invalidated stack names must not write",
  );
  assert.equal(rotateStack.children.length, 0);
  assert.equal(h.notifications.length, 2);
});

test("journal-stack refresher gates auth and drops stale and invalidated responses", async () => {
  const h = makeHarness();
  loadModule(h, "features/journal.js");
  h.context.window.hlJournal(h.core);
  const refresh = h.refreshers.journal;
  const select = h.getNode("journal-stack");

  h.setAuthenticated(false);
  refresh();
  await flush();
  assert.equal(h.apiCalls.length, 0, "signed-out refresh must not call API");

  h.setAuthenticated(true);
  refresh();
  refresh();
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "stale" }] });
  await flush();
  assert.equal(select.children.length, 0, "stale journal stack must not write");
  assert.equal(h.notifications.length, 0);
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "web_app" }] });
  await flush();
  assert.equal(
    select.children.length,
    2,
    "current journal stack options render",
  );
  assert.equal(select.children[1].value, "web_app");

  refresh();
  refresh();
  nextPending(h, "/api/stacks").reject(new Error("stale journal stack"));
  await flush();
  assert.equal(h.notifications.length, 0, "stale error must not emit a banner");
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "web_app" }] });
  await flush();
  assert.equal(h.notifications.length, 0);

  select.replaceChildren();
  refresh();
  h.core.invalidateRequests();
  nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "late" }] });
  await flush();
  assert.equal(
    select.children.length,
    0,
    "invalidated journal stack must not write",
  );
  assert.equal(h.notifications.length, 0);
});

test("restore and rollback stack refreshers gate auth and drop stale responses", async () => {
  for (const spec of [
    {
      kind: "restore",
      module: "features/restore.js",
      init: "hlRestore",
      selectId: "restore-stack",
    },
    {
      kind: "rollback",
      module: "features/rollback.js",
      init: "hlRollback",
      selectId: "rollback-stack",
    },
  ]) {
    const h = makeHarness();
    loadModule(h, spec.module);
    h.context.window[spec.init](h.core);
    const refresh = h.refreshers[spec.kind];
    const select = h.getNode(spec.selectId);

    h.setAuthenticated(false);
    refresh();
    await flush();
    assert.equal(
      h.apiCalls.length,
      0,
      "signed-out " + spec.kind + " refresh must not call API",
    );

    h.setAuthenticated(true);
    refresh();
    refresh();
    nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "stale" }] });
    await flush();
    assert.equal(
      select.children.length,
      0,
      "stale " + spec.kind + " stack must not write",
    );
    assert.equal(h.notifications.length, 0);
    nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "web_app" }] });
    await flush();
    assert.equal(select.children.length, 2);

    refresh();
    refresh();
    nextPending(h, "/api/stacks").reject(new Error("stale stack list"));
    await flush();
    assert.equal(
      h.notifications.length,
      0,
      "stale " + spec.kind + " error must not emit a banner",
    );
    nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "web_app" }] });
    await flush();

    select.replaceChildren();
    refresh();
    h.core.invalidateRequests();
    nextPending(h, "/api/stacks").resolve({ stacks: [{ name: "late" }] });
    await flush();
    assert.equal(
      select.children.length,
      0,
      "invalidated " + spec.kind + " stack must not write",
    );
    assert.equal(h.notifications.length, 0);
  }
});

test("wizard-pending refresher gates auth and drops stale and invalidated responses", async () => {
  const h = makeHarness();
  loadModule(h, "wizard/pending.js");
  const refresh = h.context.window.hlWizardPending.create(
    h.core,
    { sessionId: null },
    () => {},
    (_button, action) => action(),
  );
  const box = h.getNode("wizard-pending");

  h.setAuthenticated(false);
  await refresh();
  assert.equal(h.apiCalls.length, 0, "signed-out refresh must not call API");

  h.setAuthenticated(true);
  const first = refresh();
  const second = refresh();
  nextPending(h, "/api/wizard/pending").resolve({
    pending: [{ id: "stale", next_step: "source", created_at: 1 }],
  });
  await first;
  assert.equal(box.children.length, 0, "stale pending must not write");
  assert.equal(h.notifications.length, 0);
  nextPending(h, "/api/wizard/pending").resolve({ pending: [] });
  await second;
  assert.equal(box.children.length, 1, "current pending must render");
  assert.equal(h.notifications.length, 0);

  const failed = refresh();
  const current = refresh();
  nextPending(h, "/api/wizard/pending").reject(new Error("stale pending"));
  await failed;
  assert.equal(h.notifications.length, 0, "stale error must not emit a banner");
  nextPending(h, "/api/wizard/pending").resolve({ pending: [] });
  await current;
  assert.equal(h.notifications.length, 0);

  box.replaceChildren();
  const invalidated = refresh();
  h.core.invalidateRequests();
  nextPending(h, "/api/wizard/pending").resolve({ pending: [] });
  await invalidated;
  assert.equal(box.children.length, 0, "invalidated pending must not write");
  assert.equal(h.notifications.length, 0);
});
