// Guided wizard form half: builds fields, wires tunnel mode selection, and renders special steps.

(function () {
  const data = window.hlWizardData;
  const TOTP_CODE_LENGTH = 6;

  // Shared mutable wizard state written by wizard-session.js.
  window.hlWizardState = {
    sessionId: null,
    flow: null,
    currentStep: null,
    details: {},
  };

  window.hlWizardForm = function (hl) {
    hl = hl || window.hlCore;
    const state = window.hlWizardState;
    const form = document.getElementById("wizard-form");
    const fields = document.getElementById("wizard-fields");

    function render(value) {
      state.details = value.details || {};
      state.currentStep = value.needs_cloudflare
        ? "cloudflare-credentials"
        : value.step;
      document.getElementById("wizard-step").textContent =
        state.currentStep || "ready to commit";
      // Clear the fields before any special-case renderer runs, otherwise
      // replaceChildren() would wipe the output the renderer just appended.
      fields.replaceChildren();
      // Never dump raw secret-bearing step JSON; sanitized renderers use textContent.
      if (state.currentStep === "totp-enrollment") {
        hl.print("wizard-output", "");
        renderTotpEnrollment();
      } else if (state.currentStep === "master-key-backup") {
        hl.print("wizard-output", "");
        renderMasterKeyBackup();
      } else if (state.currentStep === "admin-credentials") {
        hl.print("wizard-output", "");
        renderAdminCredentials();
      } else {
        hl.print("wizard-output", value);
      }
      const specs = data.FIELDS[state.currentStep] || [];
      if (!specs.length && !state.currentStep) {
        fields.appendChild(
          hl.el(
            "p",
            "muted",
            "Every step is complete. Commit the session to apply it.",
          ),
        );
      }
      for (const spec of specs) fields.appendChild(field(spec));
      if (state.currentStep === "tunnel-setup") attachTunnelModeSelect();
      document
        .getElementById("submit-step")
        .classList.toggle("hidden", !state.currentStep);
      form.classList.toggle("hidden", !state.currentStep && specs.length > 0);
    }

    // Reuse mode turns the tunnel id field into a selector of active
    // tunnels fetched from the daemon; create and manual keep the text field.
    function attachTunnelModeSelect() {
      const modeSelect = fields.querySelector('[data-name="mode"]');
      if (!modeSelect) return;
      let request = 0;
      modeSelect.addEventListener("change", async () => {
        const idNode = fields.querySelector('[data-name="tunnel_id"]');
        if (!idNode) return;
        const current = ++request;
        if (modeSelect.value === "reuse") {
          try {
            const value = await hl.api(
              "/api/wizard/" + encodeURIComponent(state.sessionId) + "/tunnels",
            );
            if (
              current !== request ||
              modeSelect.value !== "reuse" ||
              !fields.contains(idNode)
            )
              return;
            const select = hl.el("select");
            select.dataset.name = "tunnel_id";
            const tunnels = value.tunnels || [];
            if (!tunnels.length) {
              const empty = hl.el("option", "", "No active tunnels are available");
              empty.value = "";
              empty.disabled = true;
              empty.selected = true;
              select.appendChild(empty);
            }
            for (const tunnel of tunnels) {
              const option = hl.el("option", "", tunnel.name + " (" + tunnel.id + ")");
              option.value = tunnel.id;
              select.appendChild(option);
            }
            idNode.replaceWith(select);
          } catch (error) {
            if (current === request && fields.contains(idNode))
              hl.notifyError(error);
          }
        } else if (idNode.tagName === "SELECT") {
          const input = hl.el("input");
          input.type = "text";
          input.dataset.name = "tunnel_id";
          idNode.replaceWith(input);
        }
      });
    }

    function renderTotpEnrollment() {
      fields.appendChild(
        hl.el(
          "p",
          "muted",
          "Scan this QR code or enter the otpauth URI in your authenticator app, save the seed, then confirm.",
        ),
      );
      if (state.details.qr_ascii)
        fields.appendChild(hl.el("pre", "", state.details.qr_ascii));
      if (state.details.otpauth_uri)
        fields.appendChild(hl.el("pre", "", state.details.otpauth_uri));
    }

    function renderMasterKeyBackup() {
      fields.appendChild(
        hl.el(
          "p",
          "muted",
          "Back up both values below before confirming. Scan the QR codes or copy the text into a password manager or an offline safe.",
        ),
      );
      if (state.details.secret_key) {
        fields.appendChild(
          hl.el("p", "", "Master age secret key (shown once, store it now):"),
        );
        fields.appendChild(hl.el("pre", "", state.details.secret_key));
      }
      if (state.details.qr_ascii)
        fields.appendChild(hl.el("pre", "", state.details.qr_ascii));
      if (state.details.recipient_string) {
        fields.appendChild(
          hl.el("p", "", "Master age public recipient:"),
        );
        fields.appendChild(hl.el("pre", "", state.details.recipient_string));
      }
      if (state.details.recipient_qr_ascii)
        fields.appendChild(hl.el("pre", "", state.details.recipient_qr_ascii));
    }

    function renderAdminCredentials() {
      fields.appendChild(
        hl.el(
          "p",
          "muted",
          "The daemon generated both admin secrets for this session. Copy each one into your password manager; the same values stay available until you commit or abort and are never written to the journal or logs.",
        ),
      );
      if (state.details.web_api_token) {
        fields.appendChild(
          hl.el("p", "", "WEB_API_TOKEN (generated for this session):"),
        );
        fields.appendChild(hl.el("pre", "", state.details.web_api_token));
      }
      if (state.details.github_webhook_secret) {
        fields.appendChild(
          hl.el("p", "", "GITHUB_WEBHOOK_SECRET (generated for this session):"),
        );
        fields.appendChild(
          hl.el("pre", "", state.details.github_webhook_secret),
        );
      }
      const prep = state.details.restic_host_prep || {};
      if (prep.note) fields.appendChild(hl.el("p", "muted", prep.note));
      if (prep.managed_root && prep.dropin_path)
        fields.appendChild(
          hl.el(
            "p",
            "muted",
            "A repository outside " +
              prep.managed_root +
              " needs a systemd write-access drop-in (" +
              prep.dropin_path +
              ") and a systemd reload.",
          ),
        );
    }

    function field(spec) {
      const wrapper = hl.el("div", "field");
      wrapper.appendChild(hl.el("label", "", spec.label));
      if (spec.type === "lines") {
        const area = hl.el("textarea");
        area.dataset.name = spec.name;
        area.rows = data.TEXTAREA_ROWS;
        area.maxLength = data.MAX_LINES * data.MAX_LINE_LENGTH;
        wrapper.appendChild(area);
      } else if (spec.type === "select") {
        const select = hl.el("select");
        select.dataset.name = spec.name;
        for (const option of spec.options) {
          const node = hl.el("option", "", option);
          node.value = option;
          select.appendChild(node);
        }
        wrapper.appendChild(select);
      } else if (spec.type === "checks") {
        const group = hl.el("div", "checks");
        const services =
          (state.details.discovered && state.details.discovered.services) || [];
        for (const service of services) {
          const label = hl.el("label");
          const box = hl.el("input");
          box.type = "checkbox";
          box.dataset.name = spec.name;
          box.value = service.name;
          label.appendChild(box);
          label.appendChild(document.createTextNode(service.name));
          group.appendChild(label);
        }
        wrapper.appendChild(group);
      } else if (spec.type === "checkbox") {
        const box = hl.el("input");
        box.type = "checkbox";
        box.dataset.name = spec.name;
        wrapper.appendChild(box);
      } else {
        const input = hl.el("input");
        input.type =
          spec.type === "password"
            ? "password"
            : spec.type === "number"
              ? "number"
              : "text";
        input.dataset.name = spec.name;
        if (spec.class) input.classList.add(spec.class);
        if (spec.inputMode) input.inputMode = spec.inputMode;
        if (spec.class === "totp") input.maxLength = TOTP_CODE_LENGTH;
        if (spec.value) input.value = spec.value;
        wrapper.appendChild(input);
      }
      return wrapper;
    }

    // Expose the render entry point to the session module.
    window.hlWizardApi = { render: render };
  };
})();
