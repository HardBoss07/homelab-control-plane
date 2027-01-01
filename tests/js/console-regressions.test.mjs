// Behavioral regression tests for core console boot, confirmation dialogs,
// route details, and restore/rollback confirmation guards.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const uiDir = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js",
);
const read = (relative) => fs.readFileSync(path.join(uiDir, relative), "utf8");

function makeNode(tag = "div") {
  const classes = new Set();
  const node = {
    tagName: tag.toUpperCase(),
    className: "",
    textContent: "",
    title: "",
    value: "",
    type: "",
    checked: false,
    disabled: false,
    dataset: {},
    attributes: {},
    children: [],
    listeners: {},
    parent: null,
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
    getAttribute(name) {
      return this.attributes[name] ?? null;
    },
    appendChild(child) {
      child.parent = this;
      this.children.push(child);
      return child;
    },
    replaceChildren(...children) {
      for (const child of this.children) child.parent = null;
      this.children = children;
      for (const child of children) child.parent = this;
    },
    remove() {
      this.removed = true;
      if (this.parent) {
        this.parent.children = this.parent.children.filter(
          (child) => child !== this,
        );
        this.parent = null;
      }
    },
    addEventListener(type, handler) {
      this.listeners[type] = handler;
    },
    focus() {
      this.focused = true;
    },
    querySelectorAll() {
      return [];
    },
    querySelector() {
      return null;
    },
  };
  return node;
}

function descendants(node, found = []) {
  for (const child of node.children || []) {
    found.push(child);
    descendants(child, found);
  }
  return found;
}

function buttonByText(root, text) {
  return descendants(root).find(
    (node) => node.tagName === "BUTTON" && node.textContent === text,
  );
}

function loadDomCore() {
  const status = makeNode();
  const toasts = makeNode();
  const body = makeNode("body");
  const timers = [];
  const core = {
    el(tag, className, text) {
      const node = makeNode(tag);
      if (className) node.className = className;
      if (text !== undefined) node.textContent = text;
      return node;
    },
    isAuthenticated: () => true,
  };
  const schedule = (fn) => {
    timers.push(fn);
    return timers.length;
  };
  const context = {
    window: {
      hlCore: core,
      setTimeout: schedule,
      clearTimeout() {},
    },
    document: {
      body,
      getElementById: (id) =>
        id === "status" ? status : id === "toasts" ? toasts : null,
      querySelector: () => null,
      querySelectorAll: () => [],
    },
    setTimeout: schedule,
    clearTimeout() {},
  };
  vm.runInNewContext(read("core/dom.js"), context, { filename: "dom.js" });
  return { core, body, status, toasts, timers };
}

test("app boot reports a missing console core on the status line", () => {
  const status = makeNode();
  const context = {
    window: {},
    document: {
      getElementById: (id) => (id === "status" ? status : null),
    },
  };
  vm.runInNewContext(read("core/app.js"), context, { filename: "app.js" });
  assert.equal(status.textContent, "Console core failed to load.");
  assert.equal(status.className, "error");
});

test("confirm dialog clears field errors on input and before confirm", async () => {
  const { core, body } = loadDomCore();
  const confirmed = core.confirmDialog({
    title: "Roll back stack web_app",
    fields: [
      {
        name: "confirm",
        label: "Type the stack name exactly",
        require: "web_app",
      },
    ],
  });
  const overlay = body.children.at(-1);
  const input = descendants(overlay).find((node) => node.tagName === "INPUT");
  const confirmButton = buttonByText(overlay, "Confirm");
  assert.ok(input);
  assert.ok(confirmButton);

  input.value = "wrong";
  confirmButton.listeners.click();
  assert.equal(input.classList.contains("field-error"), true);
  assert.equal(overlay.removed, false, "mismatch must not close the dialog");

  input.listeners.input();
  assert.equal(input.classList.contains("field-error"), false);

  input.value = "web_app";
  confirmButton.listeners.click();
  const values = await confirmed;
  assert.equal(values.confirm, "web_app");
  assert.deepEqual(Object.keys(values), ["confirm"]);
  assert.equal(overlay.removed, true);
  assert.equal(body.children.length, 0);
});

test("routes panel renders collapsed raw compiled Traefik details", async () => {
  const output = makeNode("div");
  const nodes = new Map([["routes-output", output]]);
  const wired = {};
  const hl = {
    el(tag, className, text) {
      const node = makeNode(tag);
      if (className) node.className = className;
      if (text !== undefined) node.textContent = text;
      return node;
    },
    wire(name, handler) {
      wired[name] = handler;
    },
    registerRefresher() {},
    isAuthenticated: () => true,
    beginRequest: () => 1,
    isCurrentRequest: () => true,
    notify() {},
    notifyError(error) {
      throw error;
    },
    api: async () => ({
      node: "node-1 (example.com)",
      routers: {
        web: {
          rule: "Host(`app.example.com`)",
          entryPoints: ["websecure"],
          service: "web",
          middlewares: ["auth"],
          tls: true,
        },
      },
      services: {
        web: { loadBalancer: { servers: [{ url: "http://web:80" }] } },
      },
    }),
  };
  const context = {
    window: { hlCore: hl },
    document: {
      getElementById: (id) => nodes.get(id) || null,
      createElement: (tag) => makeNode(tag),
    },
  };
  vm.runInNewContext(read("features/routes.js"), context, {
    filename: "routes.js",
  });
  context.window.hlRoutes(hl);
  await wired["load-routes"]();
  const details = output.children.find(
    (node) => node.tagName === "DETAILS" && node.className === "raw-details",
  );
  assert.ok(details, "raw config details must be rendered");
  const summary = details.children.find((node) => node.tagName === "SUMMARY");
  const pre = details.children.find((node) => node.tagName === "PRE");
  assert.equal(summary.textContent, "Raw compiled Traefik config");
  assert.match(pre.textContent, /Host\(`app\.example\.com`\)/);
});

test("restore and rollback require confirmation before API calls", async () => {
  for (const panel of ["restore", "rollback"]) {
    const nodes = new Map();
    const getNode = (id) => {
      if (!nodes.has(id)) nodes.set(id, makeNode());
      return nodes.get(id);
    };
    let confirmOptions = null;
    let pending = null;
    const notifications = [];
    const apiCalls = [];
    const hl = {
      withBusy(_button, action) {
        pending = action();
        return pending;
      },
      requireSelectedStack: () => "web_app",
      confirmDialog: async (options) => {
        confirmOptions = options;
        return null;
      },
      notify(message, ok) {
        notifications.push({ message, ok });
      },
      api: async (...args) => {
        apiCalls.push(args);
        return {};
      },
      registerRefresher() {},
    };
    const context = {
      window: { hlCore: hl },
      document: {
        getElementById: (id) => getNode(id),
        createElement: (tag) => makeNode(tag),
      },
    };
    const file = `features/${panel}.js`;
    vm.runInNewContext(read(file), context, { filename: file });
    context.window[panel === "restore" ? "hlRestore" : "hlRollback"](hl);
    const button = getNode(panel === "restore" ? "do-restore" : "do-rollback");
    button.listeners.click();
    assert.ok(pending, `${panel} action must run`);
    await pending;
    assert.ok(confirmOptions, `${panel} must open a confirmation dialog`);
    assert.match(confirmOptions.title, /web_app/);
    assert.equal(confirmOptions.fields[0].require, "web_app");
    assert.equal(apiCalls.length, 0, `${panel} must not call API on cancel`);
    assert.equal(
      notifications.at(-1).message,
      panel === "restore" ? "Restore cancelled." : "Rollback cancelled.",
    );
  }
});

test("wizard collect parses volume spec parts and rejects short lines", () => {
  let lineValue = "web_app /var/www/html var-www-html 33 33";
  const fields = makeNode();
  fields.querySelector = (selector) =>
    selector === '[data-name="volumes"]' ? { value: lineValue } : null;
  fields.querySelectorAll = () => [];
  const volumeCalls = [];
  const context = {
    window: {
      hlWizardApi: {},
      hlWizardState: {},
      hlWizardVolumes: {
        sync(container) {
          volumeCalls.push(["sync", container]);
        },
        validate(container, hl) {
          volumeCalls.push(["validate", container, hl]);
        },
      },
    },
    document: { getElementById: () => fields },
  };
  for (const file of [
    "wizard/data.js",
    "wizard/data-fields.js",
    "wizard/validate.js",
    "wizard/collect.js",
  ]) {
    vm.runInNewContext(read(file), context, { filename: file });
  }
  context.window.hlWizardState.currentStep = "volume-mapping";
  const hl = {
    validationError(field, message) {
      const error = new Error(message);
      error.field = field;
      return error;
    },
  };
  context.window.hlWizardCollect(hl);
  const body = context.window.hlWizardApi.collect();
  assert.deepEqual(
    volumeCalls.map((call) => call[0]),
    ["sync", "validate"],
  );
  assert.equal(volumeCalls[0][1], fields);
  assert.equal(volumeCalls[1][1], fields);
  assert.equal(volumeCalls[1][2], hl);
  assert.equal(body.step, "volumes-selected");
  assert.equal(body.volumes.length, 1);
  assert.equal(body.volumes[0].container_service, "web_app");
  assert.equal(body.volumes[0].container_path, "/var/www/html");
  assert.equal(body.volumes[0].host_subpath, "var-www-html");
  assert.equal(body.volumes[0].uid, 33);
  assert.equal(body.volumes[0].gid, 33);

  lineValue = "web_app /var/www/html";
  assert.throws(
    () => context.window.hlWizardApi.collect(),
    /each volume line needs: service container_path host_subpath \[uid gid\]/,
  );
});

test("status cards render without shadowing the card builder", () => {
  const readNode = (node) =>
    node.textContent +
    (node.children || []).map((child) => readNode(child)).join(" ");
  const hl = {
    el(tag, className, text) {
      const node = makeNode(tag);
      node.className = className || "";
      if (text !== undefined) node.textContent = text;
      return node;
    },
    statusDot: () => makeNode("span"),
    formatTime: () => "2026-01-01 00:00",
    relativeTime: () => "1m ago",
    displayOr: (value, fallback) =>
      value === null || value === undefined ? fallback : String(value),
    healthStackText: () => "running 2/2",
    healthStackState: () => "ok",
    driftLabel: () => "in sync",
    driftState: () => "ok",
    rollbackAvailable: (entry) => Boolean(entry && entry.available),
  };
  const context = {
    window: {},
    document: { createTextNode: (text) => ({ textContent: text }) },
  };
  vm.runInNewContext(read("features/status-cards.js"), context, {
    filename: "status-cards.js",
  });
  const box = makeNode();
  context.window.hlStatusCards().render(
    box,
    {
      last_reconcile: 1767225600,
      last_backup: null,
      last_verify: null,
      verified_snapshots: 2,
      backup_interval_secs: 3600,
      warnings: ["backup stale"],
      drift: { status: "in_sync" },
      health: { available: true, stacks: [] },
      rollback: { web_app: { available: true } },
    },
    { reboot_required: false, pending_updates: 1, security_updates: 0 },
    hl,
  );
  assert.equal(box.children.length, 4);
  const text = readNode(box);
  assert.match(text, /Maintenance/);
  assert.match(text, /Runtime/);
  assert.match(text, /Host OS updates/);
  assert.match(text, /Warnings/);
  assert.match(text, /backup stale/);
});

test("admin credentials collect omits blank restic pair and does not gate on password", () => {
  const nodes = {
    web_api_token_saved: { checked: true, value: "on" },
    webhook_secret_saved: { checked: true, value: "on" },
    restic_repository: { checked: false, value: "" },
    restic_password: { checked: false, value: "" },
  };
  const fields = {
    querySelector: (selector) => {
      const match = /^\[data-name="([^"]+)"\]$/.exec(selector);
      return match ? nodes[match[1]] || null : null;
    },
    querySelectorAll: (selector) => {
      const match = /^\[data-name="([^"]+)"\]$/.exec(selector);
      if (!match) return [];
      return nodes[match[1]] ? [nodes[match[1]]] : [];
    },
  };
  const context = {
    window: {
      hlWizardApi: {},
      hlWizardState: {},
      hlWizardVolumes: { sync() {}, validate() {} },
    },
    document: { getElementById: () => fields },
  };
  for (const file of [
    "wizard/data.js",
    "wizard/data-fields.js",
    "wizard/validate.js",
    "wizard/collect.js",
  ]) {
    vm.runInNewContext(read(file), context, { filename: file });
  }
  const hl = {
    validationError(field, message) {
      const error = new Error(message);
      error.field = field;
      return error;
    },
  };
  context.window.hlWizardCollect(hl);
  context.window.hlWizardState.currentStep = "admin-credentials";

  const emptyRepo = context.window.hlWizardApi.collect();
  assert.equal(emptyRepo.step, "admin-credentials");
  assert.equal("restic_repository" in emptyRepo, false);
  assert.equal("restic_password" in emptyRepo, false);

  nodes.restic_repository.value = "s3:https://backup.example/homelab";
  nodes.restic_password.value = "";
  const repoWithoutPassword = context.window.hlWizardApi.collect();
  assert.equal(
    repoWithoutPassword.restic_repository,
    "s3:https://backup.example/homelab",
  );
  assert.equal(repoWithoutPassword.restic_password, "");
});

test("journal query sends severity level except when all is selected", async () => {
  const nodes = new Map();
  const getNode = (id) => {
    if (!nodes.has(id)) nodes.set(id, makeNode());
    return nodes.get(id);
  };
  const urls = [];
  const hl = {
    withBusy(_button, action) {
      return action();
    },
    api: async (url) => {
      urls.push(url);
      return { events: [] };
    },
    notify() {},
    wireQuickRanges() {},
    registerRefresher() {},
    datetimeLocalToUnix: () => null,
    formatTime: () => "ts",
  };
  const context = {
    window: { hlCore: hl },
    document: { getElementById: getNode },
    URLSearchParams,
  };
  vm.runInNewContext(read("features/journal.js"), context, {
    filename: "journal.js",
  });
  context.window.hlJournal(hl);
  const click = getNode("load-journal").listeners.click;

  getNode("journal-level").value = "warn";
  await click();
  assert.match(urls.at(-1), /[?&]level=warn(&|$)/);

  getNode("journal-level").value = "all";
  await click();
  assert.equal(urls.at(-1).includes("level="), false);
});

test("health stack text reports exited container code and verdict", () => {
  const context = { window: {} };
  vm.runInNewContext(read("core/helpers.js"), context, {
    filename: "helpers.js",
  });
  const hl = {};
  context.window.hlHelpers(hl);
  const text = hl.healthStackText({
    stack: "app",
    containers: [
      { name: "ok", status: "exited", exit_code: 0 },
      { name: "bad", status: "exited", exit_code: 2 },
      { name: "unknown", status: "exited" },
      { name: "run", status: "running" },
    ],
  });
  assert.match(text, /ok: exited \(0\) OK/);
  assert.match(text, /bad: exited \(2\) FAILED/);
  assert.match(text, /unknown: exited \(unknown\) FAILED/);
  assert.match(text, /run: running /);
});

test("auth activity pings the session on user input and expires on deadline", async () => {
  const listeners = {};
  const timers = [];
  const apiCalls = [];
  let expiry = Math.floor(Date.now() / 1000) + 60;
  let shown = null;
  let expired = 0;
  const deps = {
    isAuthenticated: () => true,
    getExpiresAt: () => expiry,
    setExpiresAt: (value) => {
      expiry = value;
    },
    showExpiry: (value) => {
      shown = value;
    },
    expired: () => {
      expired += 1;
    },
    api: async (path) => {
      apiCalls.push(path);
      return { authenticated: true, expires_at: expiry + 300 };
    },
  };
  const context = {
    window: {
      addEventListener(type, handler) {
        listeners[type] = handler;
      },
      setTimeout(fn) {
        timers.push(fn);
        return timers.length;
      },
      clearTimeout() {},
    },
    Date,
    Promise,
  };
  vm.runInNewContext(read("auth/activity.js"), context, {
    filename: "activity.js",
  });
  const activity = context.window.hlAuthActivity(deps);
  activity.updateExpiry(expiry);
  const before = expiry;
  listeners.pointerdown();
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(apiCalls.at(-1), "/api/auth/session");
  assert.equal(expiry, before + 300);
  assert.equal(shown, before + 300);
  assert.ok(timers.length > 0);

  expiry = Math.floor(Date.now() / 1000) - 1;
  timers.at(-1)();
  assert.equal(expired, 1);
});

test("auth restore wires activity, scrub, expiry updates, and idle expiry notice", async () => {
  const nodes = new Map();
  const getNode = (id) => {
    if (!nodes.has(id)) nodes.set(id, makeNode(id));
    return nodes.get(id);
  };
  const notifications = [];
  let capturedDeps = null;
  let resets = 0;
  let stops = 0;
  let scrubs = 0;
  let updated = null;
  const core = {
    api: async (path) => {
      if (path === "/api/auth/session")
        return { authenticated: true, expires_at: 2000000000 };
      return {};
    },
    notify(message, ok) {
      notifications.push({ message, ok });
    },
    validationError(field, message) {
      return Object.assign(new Error(message), { field });
    },
    withBusy(_button, action) {
      return action();
    },
    show() {},
  };
  const context = {
    window: {
      location: { protocol: "https:" },
      hlCore: core,
      hlSecrets: { clear() {} },
      hlAuthScrub: {
        clear() {
          scrubs += 1;
        },
      },
      hlAuthActivity(deps) {
        capturedDeps = deps;
        return {
          reset() {
            resets += 1;
          },
          start() {},
          stop() {
            stops += 1;
          },
          updateExpiry(value) {
            updated = value;
          },
        };
      },
    },
    document: {
      getElementById: getNode,
      querySelector: () => null,
    },
    Date,
    Promise,
    Error,
  };
  vm.runInNewContext(read("auth/auth.js"), context, {
    filename: "auth.js",
  });
  await new Promise((resolve) => setImmediate(resolve));
  assert.ok(capturedDeps, "auth must construct the activity controller");
  assert.equal(typeof core.isAuthenticated, "function");
  assert.equal(typeof core.updateSessionExpiry, "function");
  core.updateSessionExpiry(123456);
  assert.equal(updated, 123456);

  capturedDeps.expired();
  assert.ok(resets >= 1);
  assert.ok(stops >= 1);
  assert.ok(scrubs >= 1);
  const notice = notifications.at(-1);
  assert.equal(
    notice.message,
    "Session expired after 30 minutes of inactivity. Sign in again.",
  );
  assert.equal(notice.ok, false);
});

test("toast renders once and hides its container after expiry", () => {
  const { core, status, toasts, timers } = loadDomCore();
  core.notify("Saved.", true);
  assert.equal(toasts.children.length, 1);
  assert.equal(toasts.classList.contains("hidden"), false);
  const toast = toasts.children[0];
  assert.equal(toast.className, "toast toast-ok");
  assert.equal(toast.textContent, "Saved.");
  assert.equal(status.textContent, "", "notify must not mirror into status");

  core.notify("Failed.", false);
  assert.equal(toasts.children.length, 1, "toasts never stack");
  assert.equal(toast.className, "toast toast-error");
  assert.equal(toast.textContent, "Failed.");
  assert.equal(timers.length, 2);

  timers.at(-1)();
  assert.equal(toast.removed, true);
  assert.equal(toasts.children.length, 0);
  assert.equal(toasts.classList.contains("hidden"), true);
});
