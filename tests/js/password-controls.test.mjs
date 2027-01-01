// Offline behavioral tests for inline wizard password Show/Hide and Copy
// controls.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const sourcePath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/wizard/field-controls.js",
);
const source = fs.readFileSync(sourcePath, "utf8");

function makeNode(tag = "div") {
  const classes = new Set();
  return {
    tagName: tag.toUpperCase(),
    className: "",
    textContent: "",
    type: "",
    value: "",
    dataset: {},
    attributes: {},
    children: [],
    listeners: {},
    isConnected: true,
    classList: {
      add(name) {
        classes.add(name);
      },
      remove(name) {
        classes.delete(name);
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
    addEventListener(type, handler) {
      this.listeners[type] = handler;
    },
  };
}

function loadControls(clipboard) {
  const timers = [];
  const notifications = [];
  const context = {
    window: {
      setTimeout(fn) {
        timers.push(fn);
        return timers.length;
      },
    },
    navigator: clipboard ? { clipboard } : {},
    Promise,
  };
  vm.runInNewContext(source, context, { filename: sourcePath });
  const hl = {
    el(tag, className, text) {
      const node = makeNode(tag);
      node.className = className || "";
      if (text !== undefined) node.textContent = text;
      return node;
    },
    notify(message, ok) {
      notifications.push({ message, ok });
    },
  };
  return {
    controls: context.window.hlWizardFieldControls,
    hl,
    timers,
    notifications,
  };
}

test("show/hide toggle flips password input type and button labels", () => {
  const { controls, hl } = loadControls({ writeText: async () => {} });
  const input = makeNode("input");
  input.type = "password";
  input.value = "s3cr3t";
  const row = controls.attachPasswordControls(input, hl);
  const toggle = row.children.find(
    (node) => node.dataset.role === "password-toggle",
  );
  const copy = row.children.find(
    (node) => node.dataset.role === "password-copy",
  );
  assert.ok(toggle, "toggle control must render");
  assert.ok(copy, "copy control must render");
  assert.equal(toggle.textContent, "Show");
  assert.equal(toggle.attributes["aria-label"], "Show password");
  assert.equal(copy.textContent, "Copy");
  assert.equal(copy.attributes["aria-label"], "Copy password");

  toggle.listeners.click();
  assert.equal(input.type, "text");
  assert.equal(input.value, "s3cr3t");
  assert.equal(toggle.textContent, "Hide");
  assert.equal(toggle.attributes["aria-label"], "Hide password");

  toggle.listeners.click();
  assert.equal(input.type, "password");
  assert.equal(toggle.textContent, "Show");
  assert.equal(toggle.attributes["aria-label"], "Show password");
});

test("copy writes the input value, reports success, and flashes feedback", async () => {
  const written = [];
  const { controls, hl, timers, notifications } = loadControls({
    writeText: async (value) => {
      written.push(value);
    },
  });
  const input = makeNode("input");
  input.type = "password";
  input.value = "s3cr3t";
  const row = controls.attachPasswordControls(input, hl);
  const copy = row.children.find(
    (node) => node.dataset.role === "password-copy",
  );
  copy.listeners.click();
  await Promise.resolve();
  await Promise.resolve();
  assert.deepEqual(written, ["s3cr3t"]);
  assert.equal(copy.textContent, "Copied");
  assert.equal(notifications.at(-1).message, "Copied to clipboard.");
  assert.equal(notifications.at(-1).ok, true);
  assert.equal(timers.length, 1);
  timers[0]();
  assert.equal(copy.textContent, "Copy");
});

test("copy reports denied clipboard access without throwing", async () => {
  const { controls, hl, notifications } = loadControls({
    writeText: async () => {
      throw new Error("denied");
    },
  });
  const input = makeNode("input");
  input.type = "password";
  input.value = "s3cr3t";
  const row = controls.attachPasswordControls(input, hl);
  const copy = row.children.find(
    (node) => node.dataset.role === "password-copy",
  );
  copy.listeners.click();
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(
    notifications.at(-1).message,
    "Clipboard access was denied. Select the value and copy it manually.",
  );
  assert.equal(notifications.at(-1).ok, false);
});
