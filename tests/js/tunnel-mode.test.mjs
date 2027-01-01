// Behavioral tests for the tunnel-setup mode select in wizard form.js.
// Runs the real data.js, data-fields.js, form-fields.js, and form.js in a
// vm against a minimal fake DOM, then drives mode changes and asserts the
// DOM stays consistent: all four backend-expected data-name fields remain
// present in every mode, visibility toggles hide only inapplicable rows,
// a failed reuse fetch reverts the mode select, and swapping the tunnel id
// control preserves id, aria-label, and dataset.name.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const uiDir = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js",
);
const sources = {
  data: fs.readFileSync(path.join(uiDir, "wizard/data.js"), "utf8"),
  fields: fs.readFileSync(path.join(uiDir, "wizard/data-fields.js"), "utf8"),
  formFields: fs.readFileSync(
    path.join(uiDir, "wizard/form-fields.js"),
    "utf8",
  ),
  form: fs.readFileSync(path.join(uiDir, "wizard/form.js"), "utf8"),
};

function matches(node, selector) {
  if (selector === ".field") return node.classes.has("field");
  const attr = /^\[data-name="([^"]+)"\]$/.exec(selector);
  if (attr) return node.dataset.name === attr[1];
  throw new Error("unsupported selector: " + selector);
}

function makeNode(tag, className = "", text = "") {
  const classes = new Set(className.split(" ").filter(Boolean));
  const node = {
    tagName: tag.toUpperCase(),
    className,
    textContent: text,
    children: [],
    parent: null,
    dataset: {},
    attributes: {},
    classes,
    listeners: {},
    appendChild(child) {
      child.parent = node;
      node.children.push(child);
      return child;
    },
    replaceChildren() {
      node.children.length = 0;
    },
    setAttribute(name, value) {
      node.attributes[name] = String(value);
    },
    getAttribute(name) {
      return node.attributes[name];
    },
    addEventListener(type, fn) {
      (node.listeners[type] || (node.listeners[type] = [])).push(fn);
    },
    // Dispatch returns the handler results so async change handlers can be
    // awaited by the test.
    dispatch(type) {
      return Promise.all((node.listeners[type] || []).map((fn) => fn()));
    },
    replaceWith(next) {
      const parent = node.parent;
      const at = parent.children.indexOf(node);
      parent.children[at] = next;
      next.parent = parent;
    },
    closest(selector) {
      let cur = node;
      while (cur) {
        if (matches(cur, selector)) return cur;
        cur = cur.parent;
      }
      return null;
    },
    contains(other) {
      if (node === other) return true;
      return node.children.some((child) => subtreeContains(child, other));
    },
    querySelector(selector) {
      for (const child of node.children) {
        if (matches(child, selector)) return child;
        const found = child.querySelector(selector);
        if (found) return found;
      }
      return null;
    },
  };
  node.classList = {
    add(name) {
      classes.add(name);
      node.className = [...classes].join(" ");
    },
    remove(name) {
      classes.delete(name);
      node.className = [...classes].join(" ");
    },
    toggle(name, force) {
      const on = force === undefined ? !classes.has(name) : force;
      if (on) classes.add(name);
      else classes.delete(name);
      node.className = [...classes].join(" ");
      return on;
    },
    contains(name) {
      return classes.has(name);
    },
  };
  // A select with no explicitly chosen option presents its first option,
  // mirroring browser behavior; plain nodes keep a plain value property.
  if (node.tagName === "SELECT") {
    let stored = "";
    Object.defineProperty(node, "value", {
      get() {
        if (stored) return stored;
        const first = node.children.find((c) => c.tagName === "OPTION");
        return first ? first.value : "";
      },
      set(v) {
        stored = String(v);
      },
    });
  } else {
    node.value = "";
  }
  return node;
}

function subtreeContains(node, other) {
  if (node === other) return true;
  return node.children.some((child) => subtreeContains(child, other));
}

function loadWizard() {
  const byId = {};
  const doc = {
    getElementById(id) {
      return byId[id] || null;
    },
  };
  const form = makeNode("div", "wizard-form");
  const fields = makeNode("div", "wizard-fields");
  form.appendChild(fields);
  const submitButton = makeNode("button");
  const stepHeading = makeNode("div");
  const debug = makeNode("div", "debug hidden");
  const debugJson = makeNode("pre");
  Object.assign(byId, {
    "wizard-form": form,
    "wizard-fields": fields,
    "submit-step": submitButton,
    "wizard-step": stepHeading,
    "wizard-debug": debug,
    "wizard-debug-json": debugJson,
  });

  const errors = [];
  const hl = {
    el(tag, className, text) {
      return makeNode(tag, className || "", text || "");
    },
    print() {},
    notifyError(error) {
      errors.push(error);
    },
    api(url) {
      return hl.apiImpl(url);
    },
    apiImpl: () => Promise.resolve({ tunnels: [] }),
  };

  const context = {
    window: {
      hlWizardSpecial: { renderers: {}, prefillBackupHook() {} },
      hlWizardSource: { presetEntry: () => null, attach() {} },
      hlWizardFieldControls: {
        attachPasswordControls: () => makeNode("div", "password-controls"),
      },
    },
    document: doc,
  };
  for (const name of ["data", "fields", "formFields", "form"]) {
    vm.runInNewContext(sources[name], context, { filename: name + ".js" });
  }
  const state = context.window.hlWizardState;
  state.sessionId = "sess-1";
  context.window.hlWizardForm(hl);
  const api = context.window.hlWizardApi;
  api.render({ step: "tunnel-setup", details: {} });

  const modeSelect = fields.querySelector('[data-name="mode"]');
  return {
    fields,
    hl,
    errors,
    modeSelect,
    control(name) {
      return fields.querySelector('[data-name="' + name + '"]');
    },
    wrapper(name) {
      const control = fields.querySelector('[data-name="' + name + '"]');
      return control.closest(".field");
    },
    hidden(name) {
      return this.wrapper(name).classList.contains("hidden");
    },
  };
}

test("tunnel-setup render keeps all four fields in the DOM with create-mode visibility", () => {
  const w = loadWizard();
  assert.equal(w.modeSelect.tagName, "SELECT");
  assert.ok(w.control("tunnel_name"), "tunnel_name field missing");
  assert.ok(w.control("tunnel_id"), "tunnel_id field missing");
  assert.ok(w.control("credentials_json"), "credentials_json field missing");
  assert.equal(w.hidden("tunnel_name"), false, "create mode shows the name");
  assert.equal(w.hidden("tunnel_id"), true, "create mode hides the id");
  assert.equal(
    w.hidden("credentials_json"),
    true,
    "create mode hides credentials",
  );
});

test("reuse mode swaps tunnel_id to a select and preserves its attributes", () => {
  const w = loadWizard();
  const input = w.control("tunnel_id");
  input.setAttribute("aria-label", "Cloudflare Tunnel ID");
  w.hl.apiImpl = () =>
    Promise.resolve({
      tunnels: [{ name: "edge", id: "abc123" }],
    });
  w.modeSelect.value = "reuse";
  return w.modeSelect.dispatch("change").then(() => {
    const select = w.control("tunnel_id");
    assert.equal(select.tagName, "SELECT", "reuse mode must swap in a select");
    assert.equal(select.id, input.id, "swap must preserve the control id");
    assert.equal(
      select.dataset.name,
      "tunnel_id",
      "swap must preserve dataset.name",
    );
    assert.equal(select.getAttribute("aria-label"), "Cloudflare Tunnel ID");
    const option = select.children.find((c) => c.value === "abc123");
    assert.ok(option, "fetched tunnel option missing");
    assert.equal(
      w.hidden("tunnel_name"),
      true,
      "reuse hides the create-only name",
    );
    assert.equal(w.hidden("tunnel_id"), false);
    assert.equal(w.hidden("credentials_json"), false);
    assert.equal(w.errors.length, 0);
  });
});

test("manual mode swaps the select back to a text input and keeps attributes", () => {
  const w = loadWizard();
  w.hl.apiImpl = () =>
    Promise.resolve({ tunnels: [{ name: "edge", id: "abc123" }] });
  w.modeSelect.value = "reuse";
  return w.modeSelect
    .dispatch("change")
    .then(() => {
      const select = w.control("tunnel_id");
      select.setAttribute("aria-label", "Cloudflare Tunnel ID");
      w.modeSelect.value = "manual";
      return w.modeSelect.dispatch("change");
    })
    .then(() => {
      const input = w.control("tunnel_id");
      assert.equal(
        input.tagName,
        "INPUT",
        "manual mode must swap back to an input",
      );
      assert.equal(input.type, "text");
      assert.equal(
        input.id,
        "wizard-field-tunnel_id",
        "swap must preserve the control id",
      );
      assert.equal(input.dataset.name, "tunnel_id");
      assert.equal(input.getAttribute("aria-label"), "Cloudflare Tunnel ID");
      assert.equal(w.hidden("tunnel_name"), true);
      assert.equal(w.hidden("tunnel_id"), false);
      assert.equal(w.hidden("credentials_json"), false);
    });
});

test("failed reuse fetch reverts the mode select and keeps the input field", () => {
  const w = loadWizard();
  const boom = new Error("tunnel fetch failed");
  w.hl.apiImpl = () => Promise.reject(boom);
  const before = w.control("tunnel_id");
  w.modeSelect.value = "reuse";
  return w.modeSelect.dispatch("change").then(() => {
    assert.equal(
      w.modeSelect.value,
      "create",
      "failed fetch must revert the mode",
    );
    assert.equal(
      w.control("tunnel_id"),
      before,
      "failed fetch must not swap the node",
    );
    assert.equal(before.tagName, "INPUT");
    assert.equal(
      w.hidden("tunnel_name"),
      false,
      "visibility must stay on the reverted mode",
    );
    assert.equal(w.hidden("credentials_json"), true);
    assert.equal(w.errors.length, 1);
    assert.equal(w.errors[0], boom);
  });
});

test("a stale reuse response does not swap the field after a newer change", () => {
  const w = loadWizard();
  let resolveFirst;
  const firstReady = new Promise((resolve) => {
    resolveFirst = resolve;
  });
  const calls = [];
  w.hl.apiImpl = () => {
    calls.push(1);
    return firstReady;
  };
  w.modeSelect.value = "reuse";
  const pending = w.modeSelect.dispatch("change");
  // Switch to manual before the pending fetch resolves.
  w.modeSelect.value = "manual";
  return w.modeSelect
    .dispatch("change")
    .then(() => {
      assert.equal(w.control("tunnel_id").tagName, "INPUT");
      resolveFirst({ tunnels: [{ name: "edge", id: "abc123" }] });
      return pending;
    })
    .then(() => {
      assert.equal(
        w.control("tunnel_id").tagName,
        "INPUT",
        "stale response must be ignored",
      );
      assert.equal(w.hidden("tunnel_id"), false);
      assert.equal(w.hidden("credentials_json"), false);
    });
});
