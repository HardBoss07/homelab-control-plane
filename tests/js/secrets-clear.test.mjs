// Offline unit tests for secrets panel session scrub and pre-init safety.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const secretsPath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/features/secrets.js",
);
const authPath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/auth/auth.js",
);
const source = fs.readFileSync(secretsPath, "utf8");
const authSource = fs.readFileSync(authPath, "utf8");

function makeElement(tag = "div") {
  return {
    tagName: tag.toUpperCase(),
    children: [],
    textContent: "",
    value: "",
    placeholder: "",
    dataset: {},
    classList: { toggle() {} },
    appendChild(child) {
      this.children.push(child);
      if (this.tagName === "SELECT" && this.children.length === 1) {
        this.value = child.value;
      }
      return child;
    },
    replaceChildren() {
      this.children = [];
    },
    addEventListener() {},
  };
}

function makeDocument() {
  const nodes = new Map();
  return {
    nodes,
    getElementById(id) {
      if (!nodes.has(id)) nodes.set(id, makeElement());
      return nodes.get(id);
    },
  };
}

test("clear is safe and scrubs DOM before init", () => {
  const document = makeDocument();
  const context = {
    window: {},
    document,
    ENV_KEY_PATTERN: /^[A-Za-z_][A-Za-z0-9_]*$/,
  };
  vm.runInNewContext(source, context, { filename: secretsPath });
  const list = document.getElementById("secrets-list");
  const output = document.getElementById("secrets-output");
  list.children.push(makeElement("p"));
  output.textContent = "stale secret output";
  context.window.hlSecrets.clear();
  assert.equal(typeof context.window.hlSecrets.clear, "function");
  assert.equal(list.children.length, 0);
  assert.equal(output.textContent, "");
});

test("initialized clear empties list and output directly", () => {
  const document = makeDocument();
  const context = {
    window: {},
    document,
    ENV_KEY_PATTERN: /^[A-Za-z_][A-Za-z0-9_]*$/,
  };
  vm.runInNewContext(source, context, { filename: secretsPath });
  const hl = {
    el: (tag) => makeElement(tag),
    wire() {},
    registerRefresher() {},
    notify() {},
  };
  context.window.hlSecrets(hl);
  const list = document.getElementById("secrets-list");
  const output = document.getElementById("secrets-output");
  list.children.push(makeElement("div"));
  output.textContent = "stale secret output";
  context.window.hlSecrets.clear();
  assert.equal(list.children.length, 0);
  assert.equal(output.textContent, "");
});

test("sign-out sensitive input list includes password-output", () => {
  assert.match(
    authSource,
    /"rollback-code",\s*"password-output",\s*\];/,
    "password-output must be scrubbed on sign out",
  );
});
