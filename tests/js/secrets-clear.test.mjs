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

test("sign-out sensitive input list includes password-output", async () => {
  const nodes = new Map();
  const makeDomNode = (id) => {
    const classes = new Set();
    return {
      id,
      value: "",
      textContent: "",
      className: "",
      listeners: {},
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
      },
      addEventListener(type, handler) {
        this.listeners[type] = handler;
      },
    };
  };
  const getNode = (id) => {
    if (!nodes.has(id)) nodes.set(id, makeDomNode(id));
    return nodes.get(id);
  };
  for (const id of [
    "secret-set-value",
    "secret-set-key",
    "secret-set-code",
    "secret-rotate-key",
    "secret-rotate-code",
    "backup-totp",
    "status-totp",
    "restore-code",
    "rollback-code",
    "password-output",
  ]) {
    getNode(id).value = "secret-" + id;
  }
  const nonSensitiveIds = [
    "log-container",
    "log-pattern",
    "journal-pattern",
    "journal-since",
    "journal-until",
    "flow",
  ];
  for (const id of nonSensitiveIds) getNode(id).value = "keep-" + id;
  getNode("unlisted-note").value = "keep-me";

  const apiCalls = [];
  let invalidated = false;
  let streamsStopped = 0;
  let secretsCleared = false;
  let scrubCleared = false;
  let activityReset = false;
  const notifications = [];
  const context = {
    window: {
      location: { protocol: "https:" },
      hlLogsPanel: {
        stopStream() {
          streamsStopped += 1;
        },
        stopAuto() {
          streamsStopped += 1;
        },
      },
      hlApplyStream: {
        stop() {
          streamsStopped += 1;
        },
      },
      hlSecrets: {
        clear() {
          secretsCleared = true;
        },
      },
      hlAuthScrub: {
        clear() {
          scrubCleared = true;
        },
      },
      hlAuthActivity() {
        return {
          reset() {
            activityReset = true;
          },
          start() {},
          stop() {},
          updateExpiry() {},
        };
      },
      hlCore: {
        api(path, options) {
          apiCalls.push({ path, options });
          if (path === "/api/auth/logout")
            return Promise.resolve({ revoked: true });
          return Promise.resolve({ authenticated: false });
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
        invalidateRequests() {
          invalidated = true;
        },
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
  vm.runInNewContext(authSource, context, { filename: authPath });

  const signOut = getNode("auth-signout").listeners.click();
  assert.equal(typeof signOut, "object");
  await signOut;
  for (const id of [
    "secret-set-value",
    "secret-set-key",
    "secret-set-code",
    "secret-rotate-key",
    "secret-rotate-code",
    "backup-totp",
    "status-totp",
    "restore-code",
    "rollback-code",
    "password-output",
  ]) {
    assert.equal(getNode(id).value, "", id + " must be scrubbed on sign out");
  }
  for (const id of nonSensitiveIds) {
    assert.equal(
      getNode(id).value,
      "keep-" + id,
      id + " must retain its value on sign out",
    );
  }
  assert.equal(getNode("unlisted-note").value, "keep-me");
  assert.equal(invalidated, true);
  assert.equal(streamsStopped, 3);
  assert.equal(activityReset, true);
  assert.equal(secretsCleared, true);
  assert.equal(scrubCleared, true);
  assert.ok(
    apiCalls.some(
      (call) =>
        call.path === "/api/auth/logout" && call.options.method === "POST",
    ),
  );
  assert.equal(
    notifications.at(-1).message,
    "Signed out. The server-side session was revoked.",
  );
});
