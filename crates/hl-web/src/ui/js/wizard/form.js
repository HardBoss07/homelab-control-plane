// Guided wizard form: builds fields, wires tunnel mode, and delegates step rendering.
(function () {
  const data = window.hlWizardData;
  const helpers = window.hlWizardFormFields;
  const TOTP_CODE_LENGTH = 6;
  // Shared mutable wizard state written by wizard/session.js.
  window.hlWizardState = {
    sessionId: null,
    flow: null,
    currentStep: null,
    details: {},
    presetName: null,
    selectedServices: [],
  };

  function isSecretStep(step) {
    return (
      step === "totp-enrollment" ||
      step === "master-key-backup" ||
      step === "admin-credentials"
    );
  }

  function textInput(spec, state, hl) {
    const input = hl.el("input");
    input.type =
      spec.type === "password"
        ? "password"
        : spec.type === "number"
          ? "number"
          : "text";
    input.id = helpers.fieldId(spec.name);
    input.dataset.name = spec.name;
    if (input.type === "password") input.autocomplete = "new-password";
    if (spec.class) input.classList.add(spec.class);
    if (spec.inputMode) input.inputMode = spec.inputMode;
    if (spec.placeholder) input.placeholder = spec.placeholder;
    if (spec.required) input.required = true;
    if (spec.class === "totp") input.maxLength = TOTP_CODE_LENGTH;
    if (spec.type === "number" && spec.prefill === "first-port") {
      const discovered = helpers.firstDiscoveredPort(state);
      // Port bounds mirror validate.js: whole numbers between 1 and 65535.
      input.setAttribute("min", "1");
      input.setAttribute("max", "65535");
      if (discovered) input.value = discovered;
      // Presets lock the port, mirroring hl-cli add, but only when a port
      // was actually discovered. A preset with no discovered ports keeps
      // the required field editable so the operator can still enter a value.
      input.readOnly = Boolean(state.presetName) && Boolean(discovered);
    } else if (spec.value) {
      input.value = String(spec.value);
    }
    return input;
  }

  function passwordRow(input, hl) {
    const row = hl.el("div", "password-input-row");
    const controls = window.hlWizardFieldControls.attachPasswordControls(
      input,
      hl,
    );
    row.appendChild(input);
    row.appendChild(controls);
    return row;
  }

  function field(spec, state, hl) {
    const wrapper = hl.el("div", "field");
    if (spec.type === "checks") {
      // The group renders its own legend label for the whole set.
      wrapper.appendChild(helpers.checksField(spec, state, hl));
    } else {
      const controlId = helpers.fieldId(spec.name);
      helpers.appendLabel(wrapper, spec, hl, controlId);
      if (spec.type === "lines") {
        wrapper.appendChild(helpers.linesField(spec, hl));
      } else if (spec.type === "select") {
        wrapper.appendChild(helpers.selectField(spec, hl));
      } else if (spec.type === "checkbox") {
        const box = hl.el("input");
        box.type = "checkbox";
        box.id = controlId;
        box.dataset.name = spec.name;
        wrapper.appendChild(box);
      } else {
        const input = textInput(spec, state, hl);
        if (input.type === "password") {
          wrapper.appendChild(passwordRow(input, hl));
        } else {
          wrapper.appendChild(input);
        }
      }
    }
    if (spec.hint) wrapper.appendChild(hl.el("div", "hint", spec.hint));
    return wrapper;
  }

  window.hlWizardForm = function (hl) {
    hl = hl || window.hlCore;
    const state = window.hlWizardState;
    const form = document.getElementById("wizard-form");
    const fields = document.getElementById("wizard-fields");

    function renderOutput(value, renderer, debug, debugJson) {
      if (isSecretStep(state.currentStep)) {
        // Secret steps keep raw output, JSON, and debug empty; renderers use textContent.
        hl.print("wizard-output", "");
        debugJson.textContent = "";
        debug.classList.add("hidden");
      } else {
        hl.print(
          "wizard-output",
          value.complete
            ? "Every step is complete. Commit the session to write the vault and manifest."
            : "Current step: " +
                (state.currentStep || "ready") +
                ". Fill the fields below, then submit the step.",
        );
        // Keep the raw step payload only inside the collapsed debug panel.
        debugJson.textContent = JSON.stringify(value, null, 2);
        debug.classList.remove("hidden");
      }
      if (renderer) renderer(fields, state.details);
    }

    function render(value) {
      state.details = value.details || {};
      state.currentStep = value.needs_cloudflare
        ? "cloudflare-credentials"
        : value.step;
      document.getElementById("wizard-step").textContent =
        state.currentStep || "ready to commit";
      // Clear fields before a special renderer appends output, or it is wiped.
      fields.replaceChildren();
      const renderer = window.hlWizardSpecial.renderers[state.currentStep];
      const debug = document.getElementById("wizard-debug");
      const debugJson = document.getElementById("wizard-debug-json");
      renderOutput(value, renderer, debug, debugJson);
      let specs = data.FIELDS[state.currentStep] || [];
      // Special renderers own their controls, so the raw spec stays hidden.
      if (helpers.hasCustomFields(state.currentStep, state.presetName)) specs = [];
      if (!specs.length && !state.currentStep)
        fields.appendChild(
          hl.el(
            "p",
            "muted",
            "Every step is complete. Commit the session to write the vault and manifest.",
          ),
        );
      for (const spec of specs) fields.appendChild(field(spec, state, hl));
      if (state.currentStep === "backup-hook")
        window.hlWizardSpecial.prefillBackupHook(fields);
      if (state.currentStep === "tunnel-setup") attachTunnelModeSelect();
      if (state.currentStep === "source-selection")
        window.hlWizardSource.attach(hl, fields);
      document
        .getElementById("submit-step")
        .classList.toggle("hidden", !state.currentStep);
      form.classList.toggle("hidden", !state.currentStep);
    }

    function tunnelOptions(select, tunnels, hl) {
      if (!tunnels.length) {
        const empty = hl.el("option", "", "No active tunnels are available");
        empty.value = "";
        empty.disabled = true;
        empty.selected = true;
        select.appendChild(empty);
      }
      for (const tunnel of tunnels) {
        const option = hl.el(
          "option",
          "",
          tunnel.name + " (" + tunnel.id + ")",
        );
        option.value = tunnel.id;
        select.appendChild(option);
      }
    }

    // Reuse mode turns the tunnel id field into a selector of active
    // tunnels fetched from the daemon; create and manual keep the text field.
    // Every mode keeps all four tunnel fields in the DOM so collect() still
    // submits the backend-expected keys; visibility toggles hide the ones
    // that do not apply to the selected mode.
    function attachTunnelModeSelect() {
      const modeSelect = fields.querySelector('[data-name="mode"]');
      if (!modeSelect) return;
      let request = 0;
      let lastMode = modeSelect.value;

      // Hide or show a field row by its .field wrapper so the label hides
      // with its control. The node stays in the DOM either way.
      function toggleField(name, visible) {
        const control = fields.querySelector('[data-name="' + name + '"]');
        if (!control) return;
        const wrapper = control.closest(".field") || control;
        wrapper.classList.toggle("hidden", !visible);
      }

      // Swap the tunnel id control between a select and a text input while
      // carrying over the identity attributes: id, aria-label, and
      // dataset.name. A bare rebuild would drop the label association.
      function swapTunnelId(tag) {
        const idNode = fields.querySelector('[data-name="tunnel_id"]');
        if (!idNode) return null;
        const fresh = hl.el(tag);
        if (tag === "input") fresh.type = "text";
        fresh.id = idNode.id || helpers.fieldId("tunnel_id");
        fresh.dataset.name = idNode.dataset.name || "tunnel_id";
        const aria = idNode.getAttribute("aria-label");
        if (aria) fresh.setAttribute("aria-label", aria);
        idNode.replaceWith(fresh);
        return fresh;
      }

      function applyVisibility(mode) {
        toggleField("tunnel_name", mode === "create");
        toggleField("tunnel_id", mode !== "create");
        toggleField("credentials_json", mode !== "create");
      }

      // The mode select defaults to its first option (create), so apply the
      // matching visibility right away instead of waiting for a change.
      applyVisibility(modeSelect.value);

      modeSelect.addEventListener("change", async () => {
        const current = ++request;
        if (modeSelect.value === "reuse") {
          try {
            const value = await hl.api(
              "/api/wizard/" + encodeURIComponent(state.sessionId) + "/tunnels",
            );
            if (
              current !== request ||
              modeSelect.value !== "reuse" ||
              !fields.contains(modeSelect)
            )
              return;
            const select = swapTunnelId("select");
            if (!select) return;
            tunnelOptions(select, value.tunnels || [], hl);
            lastMode = "reuse";
            applyVisibility("reuse");
          } catch (error) {
            // The fetch failed, so no select exists. Revert the mode select
            // to the last mode whose fields are still on screen instead of
            // leaving it stuck on reuse with a stale text input.
            if (current === request && fields.contains(modeSelect)) {
              modeSelect.value = lastMode;
              hl.notifyError(error);
            }
          }
        } else {
          if (
            fields
              .querySelector('[data-name="tunnel_id"]')
              ?.tagName === "SELECT"
          )
            swapTunnelId("input");
          lastMode = modeSelect.value;
          applyVisibility(modeSelect.value);
        }
      });
    }

    // Expose the render entry point to the session module.
    window.hlWizardApi = { render: render };
  };
})();
