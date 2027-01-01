// Offline unit tests for stack inventory table markup, status badges, and
// silent lifecycle refreshes.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const actionsPath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/features/stacks-actions.js",
);
const stacksPath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/features/stacks.js",
);
const actionsSource = fs.readFileSync(actionsPath, "utf8");
const stacksSource = fs.readFileSync(stacksPath, "utf8");

function makeNode(tag) {
  const node = {
    tagName: tag.toUpperCase(),
    className: "",
    textContent: "",
    title: "",
    value: "",
    attributes: {},
    children: [],
    listeners: {},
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
    addEventListener(type, handler) {
      this.listeners[type] = handler;
    },
    closest() {
      return null;
    },
  };
  // Functional classList backed by className, so class additions made by the
  // feature code (truncate, wrap-anywhere, field-error) stay observable.
  node.classList = {
    add(name) {
      const parts = node.className ? node.className.split(" ") : [];
      if (!parts.includes(name)) {
        parts.push(name);
        node.className = parts.join(" ");
      }
    },
    remove(name) {
      const parts = node.className ? node.className.split(" ") : [];
      node.className = parts.filter((part) => part !== name).join(" ");
    },
    toggle(name) {
      const parts = node.className ? node.className.split(" ") : [];
      const index = parts.indexOf(name);
      if (index === -1) {
        parts.push(name);
        node.className = parts.join(" ");
      } else {
        parts.splice(index, 1);
        node.className = parts.join(" ");
      }
    },
    contains(name) {
      return (node.className ? node.className.split(" ") : []).includes(name);
    },
  };
  return node;
}

function loadStacks({ authenticated = true } = {}) {
  const nodes = new Map();
  const getNode = (id) => {
    if (!nodes.has(id)) nodes.set(id, makeNode("div"));
    return nodes.get(id);
  };
  const wired = {};
  const notifications = [];
  const apiCalls = [];
  let refresher = null;
  const hl = {
    el(tag, className, text) {
      const node = makeNode(tag);
      if (className) node.className = className;
      if (text !== undefined) node.textContent = text;
      return node;
    },
    displayText(value) {
      return value === null || value === undefined ? "-" : String(value);
    },
    wire(name, handler) {
      wired[name] = handler;
    },
    registerRefresher(name, handler) {
      if (name === "stacks") refresher = handler;
    },
    isAuthenticated() {
      return authenticated;
    },
    beginRequest() {
      return 1;
    },
    isCurrentRequest() {
      return true;
    },
    notify(message, ok) {
      notifications.push({ message, ok });
    },
    notifyError(error) {
      throw error;
    },
    api: async (url) => {
      apiCalls.push(url);
      if (url === "/api/stacks") {
        return {
          stacks: [
            {
              name: "web_app",
              source_type: "git",
              image: "ghcr.io/owner/web-app:latest",
              build_mode: "ghcr",
              auto_deploy: true,
              secret_keys: [],
              route_count: 1,
              volume_count: 0,
              update_mode: "manual",
              status: "running",
            },
          ],
        };
      }
      if (url === "/api/presets") {
        return {
          presets: [
            {
              name: "web",
              image:
                "ghcr.io/owner/very-long-image-name@sha256:" +
                "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
              services: ["web", "db"],
              secrets: [{ env_key: "DB_URL", required: true }],
              backup_hook: null,
            },
          ],
        };
      }
      if (url === "/api/presets/password") {
        return { password: "example-password", length: 16 };
      }
      return { presets: [] };
    },
    withBusy: async (button, work) => work(),
    confirmDialog: async () => null,
  };
  const context = {
    window: {},
    document: {
      getElementById: getNode,
      createElement: (tag) => makeNode(tag),
    },
    encodeURIComponent,
  };
  vm.runInNewContext(actionsSource, context, { filename: actionsPath });
  vm.runInNewContext(stacksSource, context, { filename: stacksPath });
  context.window.hlStacks(hl);
  return {
    nodes,
    getNode,
    wired,
    notifications,
    apiCalls,
    refreshAll: (options) => refresher(options),
  };
}

test("stack rows place stack-actions on an inner div and show status badge", async () => {
  const panel = loadStacks();
  await panel.wired["load-stacks"]();
  const table = panel.nodes.get("stacks-table").children[0];
  const row = table.children[1].children[0];
  const cells = row.children;
  const actionCell = cells[cells.length - 1];
  assert.equal(actionCell.tagName, "TD");
  assert.notEqual(actionCell.className, "stack-actions");
  assert.equal(actionCell.children[0].tagName, "DIV");
  assert.equal(actionCell.children[0].className, "stack-actions");
  assert.equal(actionCell.children[0].children.length, 5);
  const statusCell = cells[cells.length - 2];
  assert.equal(statusCell.children[0].textContent, "running");
  assert.match(statusCell.children[0].className, /badge-ok/);
  const headers = table.children[0].children[0].children;
  assert.equal(headers.length, cells.length);
});

test("tab refresh is silent while manual refresh still toasts", async () => {
  const panel = loadStacks();
  // Switching to the stacks tab uses the registered refresher, which must
  // stay silent: no "N stack(s) listed." / "N preset(s) listed." toasts.
  await panel.refreshAll();
  assert.equal(panel.notifications.length, 0);
  // The Refresh stacks button path stays non-silent and confirms the listing.
  await panel.wired["load-stacks"]();
  assert.equal(panel.notifications.length, 1);
  assert.match(panel.notifications[0].message, /stack\(s\) listed/);
});

test("image cells carry the wrap-anywhere class, not a column index", async () => {
  const panel = loadStacks();
  await panel.wired["load-stacks"]();
  const table = panel.nodes.get("stacks-table").children[0];
  const row = table.children[1].children[0];
  // STACK_COLUMNS order: name(0), source(1), image(2).
  const imageCell = row.children[2];
  assert.equal(imageCell.tagName, "TD");
  assert.ok(imageCell.classList.contains("wrap-anywhere"));
  // The secrets column still clips via truncate, unchanged.
  const secretsCell = row.children[5];
  assert.ok(secretsCell.classList.contains("truncate"));
});

test("preset image column (column 2) carries wrap-anywhere for long tokens", async () => {
  const panel = loadStacks();
  await panel.wired["load-presets"]();
  const table = panel.nodes.get("presets-table").children[0];
  const headers = table.children[0].children[0].children;
  assert.equal(headers[1].textContent, "image");
  const row = table.children[1].children[0];
  // PRESET_COLUMNS order: name(0), image(1), services(2), secrets(3), backup hook(4).
  const imageCell = row.children[1];
  assert.equal(imageCell.tagName, "TD");
  assert.match(imageCell.textContent, /@sha256:/);
  assert.ok(imageCell.classList.contains("wrap-anywhere"));
});

test("generatePassword is guarded on authentication", async () => {
  const panel = loadStacks({ authenticated: false });
  await panel.wired["generate-password"]();
  // No API call and no output while the session is not authenticated.
  assert.equal(panel.apiCalls.length, 0);
  assert.equal(panel.nodes.get("password-output").textContent, "");
  // An authenticated session still generates and reports the password.
  const authed = loadStacks({ authenticated: true });
  await authed.wired["generate-password"]();
  assert.ok(authed.apiCalls.includes("/api/presets/password"));
  assert.equal(
    authed.nodes.get("password-output").textContent,
    "example-password",
  );
});

test("password generator clears field-error after valid length", async () => {
  const panel = loadStacks();
  const input = panel.getNode("password-length");
  input.value = "999";
  await panel.wired["generate-password"]();
  assert.equal(input.classList.contains("field-error"), true);
  assert.ok(
    !panel.apiCalls.some((url) => url === "/api/presets/password"),
    "invalid length must not call the API",
  );

  input.value = "24";
  await panel.wired["generate-password"]();
  assert.equal(input.classList.contains("field-error"), false);
  assert.equal(panel.apiCalls.at(-1), "/api/presets/password");
  assert.equal(
    panel.getNode("password-output").textContent,
    "example-password",
  );
});
