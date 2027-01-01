// Offline unit tests for guided wizard form field helpers and visibility.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";

const formPath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/wizard/form.js",
);
const source = fs.readFileSync(formPath, "utf8");
const fieldsPath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/wizard/form-fields.js",
);
const fieldsSource = fs.readFileSync(fieldsPath, "utf8");

function makeNode(tag = "div") {
  return {
    tagName: tag.toUpperCase(),
    children: [],
    dataset: {},
    attributes: {},
    appendChild(child) {
      this.children.push(child);
      return child;
    },
    setAttribute(name, value) {
      this.attributes[name] = value;
    },
  };
}

function loadFields(presetServices) {
  const context = {
    window: {
      hlWizardData: { TEXTAREA_ROWS: 4, MAX_LINES: 10, MAX_LINE_LENGTH: 100 },
      hlWizardSource: {
        presetEntry: () => ({ services: presetServices }),
      },
    },
    document: { createTextNode: (text) => ({ text }) },
  };
  vm.runInNewContext(fieldsSource, context, { filename: fieldsPath });
  const hl = {
    el: (tag, _cls, text) => Object.assign(makeNode(tag), { text }),
  };
  return { fields: context.window.hlWizardFormFields, hl };
}

test("form visibility toggles on currentStep presence only", () => {
  const { context, state, form } = mountWizardForm();
  const render = context.window.hlWizardApi.render;

  render({
    step: "service-selection",
    details: { discovered: { services: [] } },
  });
  assert.equal(state.currentStep, "service-selection");
  assert.equal(form.classList.contains("hidden"), false);

  render({ step: null, details: {} });
  assert.equal(state.currentStep, null);
  assert.equal(form.classList.contains("hidden"), true);

  render({ step: "step-without-specs", details: {} });
  assert.equal(state.currentStep, "step-without-specs");
  assert.equal(
    form.classList.contains("hidden"),
    false,
    "a non-null currentStep with no field specs must still show the form",
  );
});

test("service checkboxes restore selectedServices before preset defaults", () => {
  const { fields, hl } = loadFields(["preset_only"]);
  const state = {
    presetName: "demo",
    selectedServices: ["manual_only"],
    details: {
      discovered: {
        services: [{ name: "preset_only" }, { name: "manual_only" }],
      },
    },
  };
  const group = fields.checksField({ name: "services" }, state, hl);
  // children[0] is the group legend; the checkbox rows follow it.
  const rows = group.children.slice(1);
  const boxes = rows.map((row) => row.children[0]);
  assert.equal(boxes[0].checked, undefined);
  assert.equal(boxes[1].checked, true);

  state.selectedServices = [];
  const presetGroup = fields.checksField({ name: "services" }, state, hl);
  const presetRows = presetGroup.children.slice(1);
  const presetBoxes = presetRows.map((row) => row.children[0]);
  assert.equal(presetBoxes[0].checked, true);
  assert.equal(presetBoxes[1].checked, undefined);
});

test("password inputs set autocomplete new-password", () => {
  const { context, fields } = mountWizardForm();
  context.window.hlWizardApi.render({
    step: "admin-credentials",
    details: {},
  });
  const password = fields.querySelector('[data-name="restic_password"]');
  assert.equal(password.type, "password");
  assert.equal(password.autocomplete, "new-password");
  assert.equal(password.id, "wizard-field-restic_password");
  const text = fields.querySelector('[data-name="restic_repository"]');
  assert.equal(text.type, "text");
  assert.equal(text.autocomplete, undefined);
});

test("field labels link to their control via htmlFor and deterministic id", () => {
  const { fields, hl } = loadFields([]);
  const wrapper = hl.el("div", "field");
  const spec = { name: "domain", label: "Root domain", required: true };
  const area = fields.linesField(spec, hl);
  fields.appendLabel(wrapper, spec, hl, area.id);
  const label = wrapper.children[0];
  assert.equal(area.id, "wizard-field-domain");
  assert.equal(label.htmlFor, area.id);
  assert.equal(label.htmlFor, "wizard-field-domain");

  const selectWrapper = hl.el("div", "field");
  const selectSpec = {
    name: "exposure",
    label: "Exposure tier",
    options: ["public", "internal"],
  };
  const select = fields.selectField(selectSpec, hl);
  fields.appendLabel(selectWrapper, selectSpec, hl, select.id);
  assert.equal(select.id, "wizard-field-exposure");
  assert.equal(selectWrapper.children[0].htmlFor, select.id);

  // form.js wires the same deterministic ids into its own rendered controls.
  const mounted = mountWizardForm();
  mounted.context.window.hlWizardApi.render({
    step: "admin-credentials",
    details: {},
  });
  const checkbox = mounted.fields.querySelector(
    '[data-name="web_api_token_saved"]',
  );
  assert.equal(checkbox.tagName, "INPUT");
  assert.equal(checkbox.id, "wizard-field-web_api_token_saved");
  assert.equal(
    checkbox.parent.children[0].htmlFor,
    "wizard-field-web_api_token_saved",
  );
  const repository = mounted.fields.querySelector(
    '[data-name="restic_repository"]',
  );
  assert.equal(repository.id, "wizard-field-restic_repository");
  assert.equal(
    repository.parent.children[0].htmlFor,
    "wizard-field-restic_repository",
  );
  const password = mounted.fields.querySelector(
    '[data-name="restic_password"]',
  );
  assert.equal(password.id, "wizard-field-restic_password");
  assert.equal(
    password.parent.parent.children[0].htmlFor,
    "wizard-field-restic_password",
  );
});

test("service check group renders a fieldset with legend and aria-required", () => {
  const { fields, hl } = loadFields([]);
  const state = {
    presetName: null,
    selectedServices: [],
    details: {
      discovered: {
        services: [{ name: "forgejo" }],
      },
    },
  };
  const spec = {
    name: "services",
    label: "Services to deploy",
    required: true,
  };
  const group = fields.checksField(spec, state, hl);
  assert.equal(group.tagName, "FIELDSET");
  const legend = group.children[0];
  assert.equal(legend.tagName, "LEGEND");
  assert.equal(legend.text, "Services to deploy");
  assert.equal(group.attributes["aria-required"], "true");

  const row = group.children[1];
  const box = row.children[0];
  assert.equal(box.id, "wizard-field-services-forgejo");
  assert.equal(row.htmlFor, box.id);

  const optional = fields.checksField({ name: "services" }, state, hl);
  assert.equal(optional.attributes["aria-required"], undefined);
});

// Behavioral coverage for the published_port field: run the real wizard
// modules in a vm against a minimal fake DOM, render service-selection,
// and inspect the port control for bounds and preset lock behavior.
const dataPath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/wizard/data.js",
);
const dataFieldsPath = path.resolve(
  import.meta.dirname,
  "../../crates/hl-web/src/ui/js/wizard/data-fields.js",
);
const dataSource = fs.readFileSync(dataPath, "utf8");
const dataFieldsSource = fs.readFileSync(dataFieldsPath, "utf8");

function makeFormNode(tag, className = "", text = "") {
  const classes = new Set(className.split(" ").filter(Boolean));
  const node = {
    tagName: tag.toUpperCase(),
    className,
    textContent: text,
    children: [],
    parent: null,
    dataset: {},
    attributes: {},
    value: "",
    readOnly: false,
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
    querySelector(selector) {
      const attr = /^\[data-name="([^"]+)"\]$/.exec(selector);
      if (!attr) throw new Error("unsupported selector: " + selector);
      for (const child of node.children) {
        if (child.dataset.name === attr[1]) return child;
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
  return node;
}

function mountWizardForm(options = {}) {
  const byId = {};
  const form = makeFormNode("div", "wizard-form");
  const fields = makeFormNode("div", "wizard-fields");
  form.appendChild(fields);
  Object.assign(byId, {
    "wizard-form": form,
    "wizard-fields": fields,
    "submit-step": makeFormNode("button"),
    "wizard-step": makeFormNode("div"),
    "wizard-debug": makeFormNode("div", "debug hidden"),
    "wizard-debug-json": makeFormNode("pre"),
  });
  const hl = {
    el(tag, className, text) {
      return makeFormNode(tag, className || "", text || "");
    },
    print() {},
  };
  const context = {
    window: {
      hlWizardSpecial: options.hlWizardSpecial || {
        renderers: {},
        prefillBackupHook() {},
      },
      hlWizardSource: options.hlWizardSource || {
        presetEntry: () => null,
        attach() {},
      },
      hlWizardFieldControls: options.hlWizardFieldControls || {
        attachPasswordControls: () => makeFormNode("div", "password-controls"),
      },
    },
    document: {
      getElementById(id) {
        return byId[id] || null;
      },
      createTextNode: (text) => makeFormNode("#text", "", text),
    },
  };
  for (const sourceText of [
    dataSource,
    dataFieldsSource,
    fieldsSource,
    source,
  ]) {
    vm.runInNewContext(sourceText, context, { filename: "wizard.js" });
  }
  const state = context.window.hlWizardState;
  context.window.hlWizardForm(hl);
  return { context, state, form, fields, byId };
}

function renderServiceSelection({ presetName, discovered }) {
  const { context, state, fields } = mountWizardForm();
  state.presetName = presetName;
  context.window.hlWizardApi.render({
    step: "service-selection",
    details: { discovered },
  });
  return fields.querySelector('[data-name="published_port"]');
}

const PORT_STATE = {
  presetName: "demo",
  discovered: { services: [{ name: "forgejo", ports: [3000] }] },
};

test("published_port input carries min 1 and max 65535 bounds", () => {
  const input = renderServiceSelection(PORT_STATE);
  assert.equal(input.type, "number");
  assert.equal(input.required, true);
  assert.equal(input.getAttribute("min"), "1");
  assert.equal(input.getAttribute("max"), "65535");
});

test("preset with a discovered port prefills and locks the port field", () => {
  const input = renderServiceSelection(PORT_STATE);
  assert.equal(input.value, "3000");
  assert.equal(input.readOnly, true);
});

test("preset with no discovered ports stays editable", () => {
  const input = renderServiceSelection({
    presetName: "demo",
    discovered: { services: [{ name: "forgejo" }] },
  });
  assert.equal(input.value, "");
  assert.equal(input.readOnly, false);
  assert.equal(input.getAttribute("min"), "1");
  assert.equal(input.getAttribute("max"), "65535");
});

test("non-preset stacks keep the port field editable", () => {
  const input = renderServiceSelection({
    presetName: null,
    discovered: { services: [{ name: "forgejo", ports: [3000] }] },
  });
  assert.equal(input.value, "3000");
  assert.equal(input.readOnly, false);
});

test("backup-hook render invokes prefill after building the hook field", () => {
  let sawHookField = false;
  const { context, fields } = mountWizardForm({
    hlWizardSpecial: {
      renderers: {},
      prefillBackupHook(container) {
        const input = container.querySelector('[data-name="hook"]');
        sawHookField = Boolean(input);
        if (input) input.value = "pg_dump -U app app";
      },
    },
  });
  context.window.hlWizardApi.render({ step: "backup-hook", details: {} });
  assert.equal(sawHookField, true);
  assert.equal(
    fields.querySelector('[data-name="hook"]').value,
    "pg_dump -U app app",
  );
});

test("form attaches password controls to rendered password fields", () => {
  const attached = [];
  const { context, fields } = mountWizardForm({
    hlWizardFieldControls: {
      attachPasswordControls(input, hl) {
        attached.push({ input, hl });
        const controls = makeFormNode("div", "password-controls");
        controls.appendChild(makeFormNode("button", "", "Show"));
        return controls;
      },
    },
  });
  context.window.hlWizardApi.render({
    step: "admin-credentials",
    details: {},
  });
  const password = fields.querySelector('[data-name="restic_password"]');
  assert.equal(attached.length, 1);
  assert.equal(attached[0].input, password);
  assert.equal(attached[0].input.type, "password");
  const row = fields.querySelector('[data-name="restic_password"]').parent;
  assert.equal(row.className, "password-input-row");
  assert.equal(row.children[1].className, "password-controls");
});
