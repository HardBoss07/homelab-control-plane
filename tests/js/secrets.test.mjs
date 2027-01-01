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
      if (this.tagName === "SELECT" && this.children.length === 1) {
        this.value = child.value;
      }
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
  let refresher = null;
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
    registerRefresher(name, handler) {
      if (name === "secrets") refresher = handler;
    },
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
    nodes,
    notifiedErrors,
    notifications,
    confirmation: () => lastConfirmation,
    refreshAll: () => refresher(),
  };
}

function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function nextTick() {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

for (const secretsFirst of [true, false]) {
  test(
    "rotate key helper populates when secrets resolve " +
      (secretsFirst ? "first" : "last"),
    async () => {
      const secretsCall = deferred();
      const stacksCall = deferred();
      const panel = loadSecrets((url) =>
        url === "/api/secrets" ? secretsCall.promise : stacksCall.promise,
      );
      panel.nodes.get("secret-rotate-scope").value = "stack";
      const stackSelect = panel.nodes.get("secret-rotate-stack");
      stackSelect.tagName = "SELECT";
      stackSelect.value = "";
      const refreshing = panel.refreshAll();
      const secretsBody = {
        admin: ["CF_API_TOKEN"],
        stacks: [{ stack: "web_app", keys: ["APP_KEY"] }],
      };
      const stacksBody = { stacks: [{ name: "web_app" }] };
      if (secretsFirst) {
        secretsCall.resolve(secretsBody);
        await nextTick();
        stacksCall.resolve(stacksBody);
      } else {
        stacksCall.resolve(stacksBody);
        await nextTick();
        secretsCall.resolve(secretsBody);
      }
      await refreshing;
      const helper = panel.nodes.get("secret-rotate-key-helper");
      const values = helper.children.map((child) => child.value);
      assert.deepEqual(values, ["", "APP_KEY"]);
    },
  );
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
  assert.match(
    shown.remediation,
    /user-supplied external value is not supported/i,
  );
  assert.equal(shown.field, "key");
});

test("whitespace-only secret values are rejected before the API call", async () => {
  let called = false;
  const panel = loadSecrets(async () => {
    called = true;
    return {};
  });
  panel.nodes.get("secret-set-value").value = "   ";
  await panel.wired["do-secret-set"]();
  assert.equal(called, false);
  assert.equal(panel.notifiedErrors.length, 1);
  assert.match(panel.notifiedErrors[0].message, /enter the secret value/);
});

test("admin rotate placeholder uses a generic example key name", async () => {
  const panel = loadSecrets(async () => ({}));
  const rotateScope = panel.nodes.get("secret-rotate-scope");
  rotateScope.value = "admin";
  rotateScope.listeners["change"]();
  const keyInput = panel.nodes.get("secret-rotate-key");
  assert.equal(keyInput.placeholder, "SECRET_KEY_NAME");
  assert.doesNotMatch(keyInput.placeholder, /NEXTCLOUD/i);
  assert.doesNotMatch(source, /NEXTCLOUD_ADMIN_PASSWORD/);
});
