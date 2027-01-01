// Field builders shared by the guided wizard form.
(function () {
  const data = window.hlWizardData;

  // Deterministic control ids: one wizard field per spec name, plus a
  // service suffix for check groups, so labels can link via htmlFor.
  function fieldId(name) {
    return "wizard-field-" + name;
  }

  function hasCustomFields(step, presetName) {
    return (
      (step === "scoped-secrets" &&
        window.hlWizardSource.presetEntry(presetName)) ||
      step === "volume-mapping"
    );
  }

  // Mirrors hl_wizard's all_ports(): the smallest discovered container
  // port, deduplicated across services, used to prefill the port field.
  function firstDiscoveredPort(state) {
    const services =
      (state.details.discovered && state.details.discovered.services) || [];
    const ports = [];
    for (const service of services) {
      for (const port of service.ports || []) ports.push(port);
    }
    return ports.length ? String(Math.min(...new Set(ports))) : "";
  }

  // Links the label to the control it describes; controlId is optional so
  // group builders that render their own legend can skip it.
  function appendLabel(wrapper, spec, hl, controlId) {
    const label = hl.el("label", "", spec.label);
    if (controlId) label.htmlFor = controlId;
    wrapper.appendChild(label);
    if (!spec.required) return;
    // The marker is decoration: aria-hidden keeps screen readers from
    // reading the asterisk, the control carries required itself.
    const marker = hl.el("span", "req", "*");
    marker.setAttribute("aria-hidden", "true");
    label.appendChild(marker);
  }

  function linesField(spec, hl) {
    const area = hl.el("textarea");
    area.id = fieldId(spec.name);
    area.dataset.name = spec.name;
    area.rows = data.TEXTAREA_ROWS;
    area.maxLength = data.MAX_LINES * data.MAX_LINE_LENGTH;
    if (spec.placeholder) area.placeholder = spec.placeholder;
    if (spec.required) area.required = true;
    return area;
  }

  function selectField(spec, hl) {
    const select = hl.el("select");
    select.id = fieldId(spec.name);
    select.dataset.name = spec.name;
    for (const option of spec.options) {
      const [value, text] = Array.isArray(option) ? option : [option, option];
      const node = hl.el("option", "", text);
      node.value = value;
      select.appendChild(node);
    }
    if (spec.required) select.required = true;
    return select;
  }

  // Check groups render as a fieldset with a legend label so assistive
  // tech gets the group name and the required state of the whole set.
  function checksField(spec, state, hl) {
    const group = hl.el("fieldset", "checks");
    const legend = hl.el("legend", "", spec.label);
    if (spec.required) {
      group.setAttribute("aria-required", "true");
      // The marker is decoration: aria-hidden keeps screen readers from
      // reading the asterisk, the group carries aria-required itself.
      const marker = hl.el("span", "req", "*");
      marker.setAttribute("aria-hidden", "true");
      legend.appendChild(marker);
    }
    group.appendChild(legend);
    const services =
      (state.details.discovered && state.details.discovered.services) || [];
    // A selected preset pre-checks every service it declares, so the
    // forgejo stack checkbox starts checked when its preset is chosen.
    const preset = window.hlWizardSource.presetEntry(state.presetName);
    const presetServices = (preset && preset.services) || [];
    const selected =
      state.selectedServices && state.selectedServices.length
        ? state.selectedServices
        : presetServices;
    for (const service of services) {
      const row = hl.el("label");
      const box = hl.el("input");
      box.type = "checkbox";
      box.id = fieldId(spec.name + "-" + service.name);
      box.dataset.name = spec.name;
      box.value = service.name;
      if (selected.includes(service.name)) box.checked = true;
      row.htmlFor = box.id;
      row.appendChild(box);
      row.appendChild(document.createTextNode(service.name));
      group.appendChild(row);
    }
    return group;
  }

  window.hlWizardFormFields = {
    fieldId: fieldId,
    hasCustomFields: hasCustomFields,
    firstDiscoveredPort: firstDiscoveredPort,
    appendLabel: appendLabel,
    linesField: linesField,
    selectField: selectField,
    checksField: checksField,
  };
})();
