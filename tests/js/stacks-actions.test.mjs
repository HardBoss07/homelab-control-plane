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
