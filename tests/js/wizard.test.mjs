// Offline unit tests for wizard commit warnings, reset cleanup, and back errors.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const sessionPath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/wizard/session.js",
);
const formPath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/wizard/form.js",
);
const sessionSource = fs.readFileSync(sessionPath, "utf8");
const formSource = fs.readFileSync(formPath, "utf8");

function makeNode(tag = "div") {
  const classes = new Set();
  return {
    tagName: tag.toUpperCase(),
    children: [],
    listeners: {},
    className: "",
    textContent: "",
    disabled: false,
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
    replaceChildren() {
      this.children = [];
    },
    setAttribute() {},
    addEventListener(type, handler) {
      this.listeners[type] = handler;
    },
    querySelectorAll() {
      return [];
    },
  };
}

function loadWizard(api) {
  const nodes = new Map();
  const getNode = (id) => {
    if (!nodes.has(id)) nodes.set(id, makeNode());
    return nodes.get(id);
  };
  const buttons = [
    getNode("start-wizard"),
    getNode("abort-wizard"),
    getNode("commit-wizard"),
    getNode("wizard-back"),
    getNode("submit-step"),
    makeNode("button"),
    getNode("load-pending"),
  ];
  const state = {
    sessionId: null,
    flow: null,
    currentStep: null,
    details: {},
    presetName: null,
    selectedServices: [],
  };
  const output = { warnings: [], print: [], notify: [], notifyError: [] };
  const collects = [];
  let refreshResolve = null;
  let refreshStarted = false;
  let refresher = null;
  const renders = [];
  const hl = {
    api,
    withBusy(_button, action) {
      return action();
    },
    print(id, value) {
      output.print.push({ id, value });
      getNode(id).textContent =
        typeof value === "string" ? value : JSON.stringify(value, null, 2);
    },
    notify(message, ok) {
      output.notify.push({ message, ok });
    },
    notifyError(error) {
      output.notifyError.push(error);
    },
    validationError(field, message) {
      const error = new Error(message);
      error.field = field;
      return error;
    },
    registerRefresher(_view, fn) {
      refresher = fn;
    },
  };
  const document = {
    getElementById: getNode,
    querySelectorAll: () => buttons,
  };
  const context = {
    window: {
      hlWizardState: state,
      hlWizardApi: {
        render(value) {
          renders.push(value);
        },
        collect() {
          collects.push({});
          return {};
        },
      },
      hlWizardPending: {
        create() {
          return () =>
            new Promise((resolve) => {
              refreshStarted = true;
              refreshResolve = resolve;
            });
        },
      },
    },
    document,
    Promise,
    Error,
  };
  vm.runInNewContext(sessionSource, context, { filename: sessionPath });
  context.window.hlWizardSession(hl);
  getNode("flow").value = "add";
  return {
    getNode,
    buttons,
    state,
    output,
    hl,
    get refreshStarted() {
      return refreshStarted;
    },
    resolveRefresh() {
      assert.equal(typeof refreshResolve, "function");
      refreshResolve();
    },
    refresher: () => refresher,
    renders,
    collects,
  };
}

test("form copy describes vault and manifest commit only", () => {
  const nodes = new Map();
  const makeNode = () => {
    const classes = new Set();
    return {
      textContent: "",
      className: "",
      children: [],
      classList: {
        add(name) {
          classes.add(name);
        },
        remove(name) {
          classes.delete(name);
        },
        toggle(name, forced) {
          const on = forced === undefined ? !classes.has(name) : forced;
          if (on) classes.add(name);
          else classes.delete(name);
          return on;
        },
        contains(name) {
          return classes.has(name);
        },
      },
      replaceChildren() {
        this.children = [];
      },
      appendChild(child) {
        this.children.push(child);
        return child;
      },
    };
  };
  const getNode = (id) => {
    if (!nodes.has(id)) nodes.set(id, makeNode());
    return nodes.get(id);
  };
  const printed = [];
  const hl = {
    el(tag, className, text) {
      return {
        tagName: tag.toUpperCase(),
        className: className || "",
        textContent: text || "",
        classList: { add() {}, remove() {}, toggle() {} },
      };
    },
    print(id, value) {
      printed.push({ id, value });
      getNode(id).textContent =
        typeof value === "string" ? value : JSON.stringify(value);
    },
  };
  const context = {
    window: {
      hlWizardData: { FIELDS: {} },
      hlWizardFormFields: { hasCustomFields: () => false },
      hlWizardSpecial: { renderers: {}, prefillBackupHook() {} },
      hlWizardSource: { attach() {} },
    },
    document: { getElementById: getNode },
  };
  vm.runInNewContext(formSource, context, { filename: formPath });
  context.window.hlWizardForm(hl);
  context.window.hlWizardApi.render({
    complete: true,
    step: null,
    details: {},
  });

  const expected =
    "Every step is complete. Commit the session to write the vault and manifest.";
  assert.equal(printed.at(-1).id, "wizard-output");
  assert.equal(printed.at(-1).value, expected);
  assert.ok(!printed.at(-1).value.includes("apply it"));
  const fields = getNode("wizard-fields");
  assert.equal(fields.children.at(-1).textContent, expected);
});

test("commit renders warnings, preserves output, and resets debug panels", async () => {
  const warnings = ["backup hook skipped", "webhook secret not set"];
  const wizard = loadWizard(async () => ({
    session_id: "wiz-1",
    committed: true,
    warnings,
  }));
  wizard.state.sessionId = "wiz-1";
  wizard.state.currentStep = null;
  const debug = wizard.getNode("wizard-debug");
  const debugJson = wizard.getNode("wizard-debug-json");
  debugJson.textContent = '{"secret":"should-clear"}';
  debug.classList.remove("hidden");
  const outputNode = wizard.getNode("wizard-output");
  outputNode.textContent = "old output";

  const completion = wizard.getNode("commit-wizard").listeners.click();
  while (!wizard.refreshStarted) await Promise.resolve();
  const pendingButton = wizard.buttons[5];
  assert.equal(
    pendingButton.disabled,
    true,
    "pending buttons stay disabled while refresh is unsettled",
  );
  assert.equal(wizard.getNode("commit-wizard").disabled, true);

  wizard.resolveRefresh();
  await completion;
  assert.equal(pendingButton.disabled, false);

  const text = outputNode.textContent;
  assert.match(text, /Commit completed with 2 warning\(s\):/);
  for (const warning of warnings) assert.ok(text.includes(warning), warning);
  assert.match(text, /Vault and manifest committed for session wiz-1\./);
  assert.ok(!text.startsWith("{"), "commit output must not dump raw JSON");
  assert.equal(debug.classList.contains("hidden"), true);
  assert.equal(debugJson.textContent, "");
  assert.equal(wizard.state.sessionId, null);
  const last = wizard.output.notify.at(-1);
  assert.equal(last.message, "Session committed with 2 warning(s).");
  assert.equal(last.ok, false);
});

test("step back clears stale errors before sending the request", async () => {
  const banner = {
    removed: false,
    remove() {
      this.removed = true;
    },
  };
  const field = makeNode("input");
  field.classList.add("field-error");
  let clearedBeforeRequest = false;
  const wizard = loadWizard(async () => {
    clearedBeforeRequest =
      banner.removed && !field.classList.contains("field-error");
    return { session_id: "wiz-2", step: "source-selection", details: {} };
  });
  const section = wizard.getNode("view-onboarding");
  section.querySelectorAll = (selector) => {
    if (selector === ".error-banner") return [banner];
    if (selector === ".field-error") return [field];
    return [];
  };
  wizard.state.sessionId = "wiz-2";
  wizard.state.flow = "add";
  wizard.state.currentStep = "volume-mapping";
  await wizard.getNode("wizard-back").listeners.click();
  assert.equal(clearedBeforeRequest, true);
  assert.equal(wizard.renders.length, 1);
});

test("abort prints a plain-text confirmation instead of raw JSON", async () => {
  const wizard = loadWizard(async () => ({
    session_id: "wiz-3",
    discarded: true,
  }));
  wizard.state.sessionId = "wiz-3";
  const outputNode = wizard.getNode("wizard-output");

  const completion = wizard.getNode("abort-wizard").listeners.click();
  while (!wizard.refreshStarted) await Promise.resolve();
  wizard.resolveRefresh();
  await completion;

  const text = outputNode.textContent;
  assert.match(text, /Session wiz-3 discarded\./);
  assert.ok(!text.startsWith("{"), "abort output must not dump raw JSON");
  assert.ok(
    !text.includes('"discarded"'),
    "abort output must not echo JSON keys",
  );
  assert.equal(wizard.state.sessionId, null);
  const last = wizard.output.notify.at(-1);
  assert.equal(last.message, "Session discarded.");
  assert.equal(last.ok, true);
});

test("wizard-back starts disabled and load-pending is guarded", async () => {
  const wizard = loadWizard(async () => ({ pending: [] }));
  const back = wizard.getNode("wizard-back");
  const loadPending = wizard.getNode("load-pending");

  assert.equal(
    back.disabled,
    true,
    "#wizard-back starts disabled with no session",
  );

  const completion = loadPending.listeners.click();
  assert.equal(
    wizard.refreshStarted,
    true,
    "load-pending click starts the pending refresh",
  );
  assert.equal(
    loadPending.disabled,
    true,
    "#load-pending is disabled while the refresh is in flight",
  );

  wizard.resolveRefresh();
  await completion;
  assert.equal(
    loadPending.disabled,
    false,
    "#load-pending re-enables after the refresh",
  );
  assert.equal(
    back.disabled,
    true,
    "#wizard-back stays disabled without an active session",
  );
});

test("step submit returns early without collecting when currentStep is null", () => {
  const apiCalls = [];
  const wizard = loadWizard((path, options) => {
    apiCalls.push({ path, options });
    return Promise.resolve({
      session_id: "wiz-4",
      step: "source-selection",
      details: {},
    });
  });
  // A session whose flow is already complete: the daemon would accept a
  // commit, the form is hidden, and collect() has no field specs.
  wizard.state.sessionId = "wiz-4";
  wizard.state.flow = "add";
  wizard.state.currentStep = null;

  // handleStepSubmit is private, so drive it through the form submit listener.
  const form = wizard.getNode("wizard-form");
  form.listeners.submit({ preventDefault() {} });

  assert.equal(
    wizard.collects.length,
    0,
    "collect() must not run without a current step",
  );
  assert.equal(
    apiCalls.length,
    0,
    "no step request may be posted without a current step",
  );
  assert.equal(
    wizard.output.notifyError.length,
    0,
    "a complete session is not an error",
  );
});

test("isRejectedTotp keys off the invalid_totp code, not the message text", () => {
  const match = sessionSource.match(
    /function isRejectedTotp\(error\) \{[\s\S]*?\n  \}/,
  );
  assert.ok(match, "isRejectedTotp must be defined in session.js");
  const isRejectedTotp = vm.runInNewContext(`${match[0]}\nisRejectedTotp`);

  // invalid_totp returns true regardless of the message text.
  assert.equal(
    isRejectedTotp({
      status: 400,
      code: "invalid_totp",
      message: "code does not match the current time window",
    }),
    true,
  );
  assert.equal(
    isRejectedTotp({ status: 400, code: "invalid_totp", message: "" }),
    true,
  );
  assert.equal(
    isRejectedTotp({
      status: 400,
      code: "invalid_totp",
      message: "TOTP verification failed: invalid TOTP code",
    }),
    true,
  );

  // invalid_request with the old substring returns false.
  assert.equal(
    isRejectedTotp({
      status: 400,
      code: "invalid_request",
      message: "TOTP verification failed: invalid TOTP code",
    }),
    false,
  );

  // Nullish values and non-400 errors never count as a rejected TOTP.
  assert.equal(isRejectedTotp(null), false);
  assert.equal(isRejectedTotp(undefined), false);
  assert.equal(
    isRejectedTotp({
      status: 500,
      code: "invalid_totp",
      message: "server error",
    }),
    false,
  );
});

test("needs_cloudflare step result announces live credential verification", async () => {
  const wizard = loadWizard(async () => ({
    session_id: "wiz-cf",
    step: "cloudflare-setup",
    needs_cloudflare: true,
    details: {},
  }));
  wizard.state.sessionId = "wiz-cf";
  wizard.state.currentStep = "cloudflare-setup";
  wizard.getNode("wizard-form").listeners.submit({ preventDefault() {} });
  for (let index = 0; index < 8; index += 1) await Promise.resolve();
  const notice = wizard.output.notify.at(-1);
  assert.equal(
    notice.message,
    "Cloudflare credentials are required and will be verified live.",
  );
  assert.equal(notice.ok, false);
  assert.equal(wizard.renders.length, 1);
});

test("clean commit prints only the vault and manifest confirmation", async () => {
  const wizard = loadWizard(async () => ({
    session_id: "wiz-clean",
    committed: true,
    warnings: [],
  }));
  wizard.state.sessionId = "wiz-clean";
  wizard.state.currentStep = null;
  const outputNode = wizard.getNode("wizard-output");

  const completion = wizard.getNode("commit-wizard").listeners.click();
  while (!wizard.refreshStarted) await Promise.resolve();
  wizard.resolveRefresh();
  await completion;

  const text = outputNode.textContent;
  assert.equal(text, "Vault and manifest committed for session wiz-clean.");
  assert.ok(!text.includes("Commit completed with"));
  assert.ok(!text.includes("Session committed."));
  const last = wizard.output.notify.at(-1);
  assert.equal(last.message, "Session committed.");
  assert.equal(last.ok, true);
});
