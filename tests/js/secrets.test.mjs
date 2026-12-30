// Offline unit tests for the secrets panel write-once confirmation and
// HTTP 409 key_exists feedback.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const sourcePath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/features/secrets.js",
);
const source = fs.readFileSync(sourcePath, "utf8");

function makeElement(tag) {
  return {
    tagName: tag.toUpperCase(),
    attributes: {},
    children: [],
    listeners: {},
    className: "",
    textContent: "",
    value: "",
    placeholder: "",
    classList: { toggle() {} },
    setAttribute(name, value) {
      this.attributes[name] = String(value);
    },
    appendChild(child) {
      this.children.push(child);
      return child;
    },
    replaceChildren() {
      this.children = [];
    },
    addEventListener(type, handler) {
      this.listeners[type] = handler;
    },
    closest() {
      return null;
    },
  };
}

function loadSecrets(api) {
  const nodes = new Map();
  const getNode = (id) => {
    if (!nodes.has(id)) nodes.set(id, makeElement("div"));
    return nodes.get(id);
  };
  const wired = {};
  let lastConfirmation = null;
  const notifiedErrors = [];
  const notifications = [];

  const hl = {
    el(tag, className, text) {
      const node = makeElement(tag);
      if (className) node.className = className;
      if (text !== undefined) node.textContent = text;
      return node;
    },
    wire(name, handler) {
      wired[name] = handler;
    },
    registerRefresher() {},
    validationError(field, message) {
      const error = new Error(message);
      error.field = field;
      return error;
    },
    requireTotp(value) {
      return String(value).trim();
    },
    notify(message, ok) {
      notifications.push({ message, ok });
    },
    notifyError(error) {
      notifiedErrors.push(error);
    },
    print() {},
    confirmDialog(options) {
      lastConfirmation = options;
      return Promise.resolve({ confirm: options.fields[0].require });
    },
    api,
    isAuthenticated() {
      return true;
    },
    beginRequest() {
      return 1;
    },
    isCurrentRequest() {
      return true;
    },
  };

  const context = {
    window: {},
    document: {
      getElementById: getNode,
    },
    ENV_KEY_PATTERN: /^[A-Za-z_][A-Za-z0-9_]*$/,
    Promise,
  };
  vm.runInNewContext(source, context, { filename: sourcePath });
  context.window.hlSecrets(hl);
  getNode("secret-set-scope").value = "stack";
  getNode("secret-set-stack").value = "web_app";
  getNode("secret-set-key").value = "MY_KEY";
  getNode("secret-set-value").value = "secret";
  getNode("secret-rotate-scope").value = "admin";
  return {
    wired,
    notifiedErrors,
    notifications,
    confirmation: () => lastConfirmation,
  };
}

test("set confirmation describes write-once storage, not overwrite", async () => {
  const panel = loadSecrets(async () => ({}));
  await panel.wired["do-secret-set"]();
  const confirmation = panel.confirmation();
  assert.equal(confirmation.title, "Store secret MY_KEY on stack web_app");
  assert.match(confirmation.message, /stores a new secret key/i);
  assert.match(confirmation.message, /HTTP 409/);
  assert.match(confirmation.message, /not overwritten/);
  assert.doesNotMatch(confirmation.message, /replaces the stored value/i);
  assert.doesNotMatch(confirmation.title, /overwrite/i);
});

test("409 key_exists surfaces actionable write-once guidance", async () => {
  const conflict = new Error(
    "secret key 'MY_KEY' already exists; rotate it instead of overwriting",
  );
  conflict.status = 409;
  conflict.code = "key_exists";
  const panel = loadSecrets(async () => {
    throw conflict;
  });
  await panel.wired["do-secret-set"]();
  assert.equal(panel.notifiedErrors.length, 1);
  const shown = panel.notifiedErrors[0];
  assert.equal(shown.title, "Secret key already exists");
  assert.match(shown.message, /not overwritten/i);
  assert.match(shown.detail, /Use Rotate/);
  assert.match(shown.remediation, /user-supplied external value is not supported/i);
  assert.equal(shown.field, "key");
});
