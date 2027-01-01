// Offline unit tests for stack lifecycle action icon buttons.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const sourcePath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/features/stacks-actions.js",
);
const source = fs.readFileSync(sourcePath, "utf8");

function makeElement(tag) {
  return {
    tagName: tag.toUpperCase(),
    attributes: {},
    children: [],
    listeners: {},
    className: "",
    type: "",
    title: "",
    setAttribute(name, value) {
      this.attributes[name] = String(value);
    },
    appendChild(child) {
      this.children.push(child);
      return child;
    },
    addEventListener(type, handler) {
      this.listeners[type] = handler;
    },
  };
}

function loadFactory() {
  const context = {
    window: {},
    document: { createElement: (tag) => makeElement(tag) },
    encodeURIComponent,
  };
  vm.runInNewContext(source, context, { filename: sourcePath });
  return context.window.hlStacksActions;
}

test("action button appends the masked icon graphic span", () => {
  const factory = loadFactory();
  const hl = {
    api: async () => ({}),
    confirmDialog: async () => null,
    notify() {},
    withBusy: async () => {},
  };
  const actions = factory(hl, () => {});
  const button = actions.actionButton("nextcloud", "start");
  assert.equal(button.tagName, "BUTTON");
  assert.equal(button.children.length, 1);
  const graphic = button.children[0];
  assert.equal(graphic.tagName, "SPAN");
  assert.equal(graphic.className, "stack-icon stack-icon-start");
  assert.equal(graphic.attributes["aria-hidden"], "true");
  assert.equal(button.attributes["aria-label"], "start nextcloud");
  assert.equal(button.title, "start nextcloud");
});

test("restart title explains that rotated secrets require Start or Apply", () => {
  const factory = loadFactory();
  const hl = {
    api: async () => ({}),
    confirmDialog: async () => null,
    notify() {},
    withBusy: async () => {},
  };
  const actions = factory(hl, () => {});
  const button = actions.actionButton("nextcloud", "restart");
  assert.equal(button.attributes["aria-label"], "restart nextcloud");
  assert.match(button.title, /does not reload rotated secrets/i);
  assert.match(button.title, /env_file/);
  assert.match(button.title, /Start \(up\) or Apply/);
});

test("successful lifecycle action refreshes rows silently", async () => {
  const factory = loadFactory();
  const calls = [];
  const notifications = [];
  const refreshes = [];
  const hl = {
    api: async (path) => {
      calls.push(path);
      return { stack: "nextcloud", action: "started" };
    },
    confirmDialog: async () => null,
    notify(message, ok) {
      notifications.push({ message, ok });
    },
    withBusy: async (button, work) => work(),
  };
  const actions = factory(hl, (options) => {
    refreshes.push(options);
  });
  const button = actions.actionButton("nextcloud", "start");
  await button.listeners.click();
  assert.deepEqual(calls, ["/api/stacks/nextcloud/start"]);
  assert.equal(refreshes.length, 1);
  assert.equal(refreshes[0].silent, true);
  assert.equal(notifications.length, 1);
  assert.equal(notifications[0].message, "Stack nextcloud started.");
  assert.doesNotMatch(notifications[0].message, /stack\(s\) listed/);
});

test("remove confirmation explains retained data, runtime, and vault keys", async () => {
  const factory = loadFactory();
  let options = null;
  const hl = {
    api: async () => ({}),
    confirmDialog: async (captured) => {
      options = captured;
      return null;
    },
    notify() {},
    withBusy: async (button, work) => work(),
  };
  const actions = factory(hl, () => {});
  const button = actions.removeButton("nextcloud");
  await button.listeners.click();
  assert.ok(options);
  assert.match(options.message, /removes its scoped \.env file/);
  assert.match(options.message, /data\/<stack>/);
  assert.match(options.message, /runtime\/stacks\/<stack>/);
  assert.match(options.message, /vault secret keys are retained/);
});
