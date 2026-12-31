// Guided wizard special-case renderers: the TOTP enrollment, master key
// backup, and admin credentials steps display generated secrets as
// sanitized text blocks instead of raw step JSON. The backup-hook step
// offers the selected preset's recommended hook as a one-click fill. The
// scoped-secrets step renders one labeled input per preset secret spec.

(function () {
  function para(fields, text) {
    fields.appendChild(window.hlCore.el("p", "muted", text));
  }

  function note(fields, text) {
    fields.appendChild(window.hlCore.el("p", "", text));
  }

  function pre(fields, text) {
    fields.appendChild(window.hlCore.el("pre", "", text));
  }

  function labeledBlock(fields, label, text) {
    note(fields, label);
    pre(fields, text);
  }

  function renderTotpEnrollment(fields, details) {
    para(
      fields,
      "Scan this QR code or enter the otpauth URI in your authenticator app, save the seed, then confirm.",
    );
    if (details.qr_ascii) pre(fields, details.qr_ascii);
    if (details.otpauth_uri) pre(fields, details.otpauth_uri);
  }

  function renderMasterKeyBackup(fields, details) {
    para(
      fields,
      "Back up both values below before confirming. Scan the QR codes or copy the text into a password manager or an offline safe.",
    );
    if (details.secret_key) {
      labeledBlock(
        fields,
        "Master age secret key (shown once, store it now):",
        details.secret_key,
      );
    }
    if (details.qr_ascii) pre(fields, details.qr_ascii);
    if (details.recipient_string) {
      labeledBlock(
        fields,
        "Master age public recipient:",
        details.recipient_string,
      );
    }
    if (details.recipient_qr_ascii) pre(fields, details.recipient_qr_ascii);
  }

  function renderAdminCredentials(fields, details) {
    para(
      fields,
      "The daemon generated both admin secrets for this session. Copy each one into your password manager; the same values stay available until you commit or abort and are never written to the journal or logs.",
    );
    if (details.web_api_token) {
      labeledBlock(
        fields,
        "WEB_API_TOKEN (generated for this session):",
        details.web_api_token,
      );
    }
    if (details.github_webhook_secret) {
      labeledBlock(
        fields,
        "GITHUB_WEBHOOK_SECRET (generated for this session):",
        details.github_webhook_secret,
      );
    }
    const prep = details.restic_host_prep || {};
    if (prep.note) para(fields, prep.note);
    if (prep.managed_root && prep.dropin_path)
      para(
        fields,
        "A repository outside " +
          prep.managed_root +
          " needs a systemd write-access drop-in (" +
          prep.dropin_path +
          ") and a systemd reload.",
      );
  }

  // When the source is a preset with a recommended hook, show it and offer
  // a button that fills the single hook text field. Blank stays the skip
  // path and free text stays the custom-command path, mirroring the CLI's
  // "Use preset hook / Skip (none) / Custom command" choice.
  function presetHook() {
    const preset = window.hlWizardSource.presetEntry(
      window.hlWizardState.presetName,
    );
    return preset && preset.backup_hook ? preset : null;
  }

  function prefillBackupHook(fields) {
    const preset = presetHook();
    if (!preset) return;
    const input = fields.querySelector('[data-name="hook"]');
    if (input && !input.value.trim()) input.value = preset.backup_hook;
  }

  function renderBackupHook(fields) {
    const preset = presetHook();
    if (!preset) return;
    const hook = preset.backup_hook;
    para(fields, "Preset " + preset.name + " recommends this pre-hook:");
    pre(fields, hook);
    const fillButton = window.hlCore.el("button", "", "Use preset hook");
    fillButton.type = "button";
    fillButton.addEventListener("click", () => {
      const input = fields.querySelector('[data-name="hook"]');
      if (input) input.value = hook;
    });
    fields.appendChild(fillButton);
  }

  function generateButton(input, hl) {
    const button = hl.el("button", "secondary", "Generate");
    button.type = "button";
    button.addEventListener("click", () => {
      input.value = window.hlWizardPassword.generate();
    });
    return button;
  }

  function secretInput(spec) {
    const input = window.hlCore.el("input");
    input.id = "wizard-secret-" + spec.env_key;
    input.type = spec.masked === false ? "text" : "password";
    input.autocomplete = spec.masked === false ? "off" : "new-password";
    input.dataset.name = spec.env_key;
    if (spec.required) {
      input.required = true;
      input.setAttribute("aria-required", "true");
    }
    if (spec.default_value) input.value = spec.default_value;
    return input;
  }

  function renderSecretField(spec, hl) {
    const wrapper = hl.el("div", "field");
    const label = hl.el("label", "", spec.label);
    const input = secretInput(spec);
    label.htmlFor = input.id;
    wrapper.appendChild(label);
    if (spec.required) {
      const marker = hl.el("span", "req", "*");
      marker.setAttribute("aria-hidden", "true");
      label.appendChild(marker);
    }
    if (input.type === "password") {
      const row = hl.el("div", "password-input-row");
      const controls = window.hlWizardFieldControls.attachPasswordControls(
        input,
        hl,
      );
      row.appendChild(input);
      if (spec.generatable) controls.appendChild(generateButton(input, hl));
      row.appendChild(controls);
      wrapper.appendChild(row);
    } else if (spec.generatable) {
      const row = hl.el("div", "password-input-row");
      row.appendChild(input);
      row.appendChild(generateButton(input, hl));
      wrapper.appendChild(row);
    } else {
      wrapper.appendChild(input);
    }
    if (spec.description)
      wrapper.appendChild(hl.el("div", "hint", spec.description));
    return wrapper;
  }

  // Preset sources replace the raw scoped-secrets textarea with one labeled
  // input per preset secret spec: masked secrets, visible settings, required
  // markers, editable defaults, and inline Generate buttons backed by the
  // client-side password helper. Non-preset sources keep the textarea spec.
  function renderScopedSecrets(fields) {
    // Stale banners from earlier steps live in the section rather than the
    // fields container, so they survive re-renders until cleared here.
    window.hlWizardApi.clearStepErrors();
    const preset = window.hlWizardSource.presetEntry(
      window.hlWizardState.presetName,
    );
    if (!preset) return;
    const hl = window.hlCore;
    for (const spec of preset.secrets || []) {
      fields.appendChild(renderSecretField(spec, hl));
    }
  }

  function renderVolumeMapping(fields) {
    const spec = (window.hlWizardData.FIELDS["volume-mapping"] || [])[0] || {};
    window.hlWizardVolumes.render(fields, spec);
  }

  window.hlWizardSpecial = {
    prefillBackupHook: prefillBackupHook,
    renderers: {
      "totp-enrollment": renderTotpEnrollment,
      "master-key-backup": renderMasterKeyBackup,
      "admin-credentials": renderAdminCredentials,
      "backup-hook": renderBackupHook,
      "scoped-secrets": renderScopedSecrets,
      "volume-mapping": renderVolumeMapping,
    },
  };
})();
