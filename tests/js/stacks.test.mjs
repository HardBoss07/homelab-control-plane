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
  return {
    tagName: tag.toUpperCase(),
    className: "",
    textContent: "",
    title: "",
    value: "",
    attributes: {},
    children: [],
    listeners: {},
    classList: { add() {}, remove() {}, toggle() {} },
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
}

function loadStacks() {
  const nodes = new Map();
  const getNode = (id) => {
    if (!nodes.has(id)) nodes.set(id, makeNode("div"));
    return nodes.get(id);
  };
  const wired = {};
  const notifications = [];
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
      return true;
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
    wired,
    notifications,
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

test("silent refresh skips listing toasts", async () => {
  const panel = loadStacks();
  await panel.refreshAll();
  assert.ok(panel.notifications.length > 0);
  panel.notifications.length = 0;
  await panel.refreshAll({ silent: true });
  assert.equal(panel.notifications.length, 0);
});
