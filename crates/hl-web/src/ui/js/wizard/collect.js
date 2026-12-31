// Guided wizard payload half: reads the rendered step fields, applies the
// per-step confirmation gates, and parses multi-line secret and volume
// inputs into typed payloads. Server-rule mirroring lives in
// wizard/validate.js, which runs before the payload is sent.

(function () {
  const data = window.hlWizardData;
  const VOLUME_SPEC_PARTS = 3;
  const VOLUME_SPEC_PARTS_WITH_UID = 4;
  const VOLUME_SPEC_PARTS_WITH_OWNER = 5;

  // Preset mode reads one dynamic input per secret spec. Required blanks
  // fail here with the shared validation error shape; optional blanks stay
  // out of the payload because the daemon rejects empty values; alias keys
  // mirror the CLI's insert_value expansion.
  function presetSecretValues(fields, hl) {
    const state = window.hlWizardState;
    const preset = window.hlWizardSource.presetEntry(state.presetName);
    const values = {};
    for (const spec of preset.secrets || []) {
      const node = fields.querySelector('[data-name="' + spec.env_key + '"]');
      const value = node ? node.value.trim() : "";
      if (!value) {
        if (spec.required)
          throw hl.validationError(
            spec.env_key,
            "secret '" + spec.env_key + "' cannot be empty",
          );
        continue;
      }
      values[spec.env_key] = value;
      for (const alias of spec.alias_env_keys || []) values[alias] = value;
    }
    return values;
  }

  function parseVolumeMapping(line, hl) {
    const parts = line.split(/\s+/);
    if (
      parts.length !== VOLUME_SPEC_PARTS &&
      parts.length !== VOLUME_SPEC_PARTS_WITH_UID &&
      parts.length !== VOLUME_SPEC_PARTS_WITH_OWNER
    )
      throw hl.validationError(
        "volumes",
        "each volume line needs: service container_path host_subpath [uid gid]",
      );
    const mapping = {
      container_service: parts[0],
      container_path: parts[1],
      host_subpath: parts[2],
    };
    if (parts.length >= VOLUME_SPEC_PARTS_WITH_UID) {
      const uid = /^\d+$/.test(parts[3]) ? Number(parts[3]) : NaN;
      if (!Number.isInteger(uid) || uid < 0 || uid > 4294967295)
        throw hl.validationError(
          "volumes",
          "volume uid and gid must be whole numbers from 0 to 4294967295",
        );
      mapping.uid = uid;
    }
    if (parts.length === VOLUME_SPEC_PARTS_WITH_OWNER) {
      const gid = /^\d+$/.test(parts[4]) ? Number(parts[4]) : NaN;
      if (!Number.isInteger(gid) || gid < 0 || gid > 4294967295)
        throw hl.validationError(
          "volumes",
          "volume uid and gid must be whole numbers from 0 to 4294967295",
        );
      mapping.gid = gid;
    }
    return mapping;
  }

  function parseVolumeLines(text, hl) {
    return text
      .split("\n")
      .map((line) => line.trim())
      .filter(Boolean)
      .map((line) => parseVolumeMapping(line, hl));
  }

  function parseKeyValueLines(text, hl) {
    const map = {};
    for (const line of text.split("\n")) {
      const trimmed = line.trim();
      if (!trimmed) continue;
      const index = trimmed.indexOf("=");
      if (index <= 0)
        throw hl.validationError("secrets", "each line must be KEY=value");
      map[trimmed.slice(0, index).trim()] = trimmed.slice(index + 1).trim();
    }
    return map;
  }

  function parseLines(text, name, hl) {
    if (name === "credentials_json") return text;
    if (name === "volumes") return parseVolumeLines(text, hl);
    return parseKeyValueLines(text, hl);
  }

  function collectField(spec, fields) {
    const nodes = fields.querySelectorAll('[data-name="' + spec.name + '"]');
    if (spec.type === "checks") {
      return Array.from(nodes)
        .filter((node) => node.checked)
        .map((node) => node.value);
    }
    if (spec.type === "checkbox") return nodes[0] ? nodes[0].checked : false;
    if (spec.type === "number") return Number(nodes[0] ? nodes[0].value : 0);
    return nodes[0] ? nodes[0].value.trim() : "";
  }

  function collectSpecs(fields, hl) {
    const state = window.hlWizardState;
    const body = {};
    const specs = data.FIELDS[state.currentStep] || [];
    for (const spec of specs) {
      if (spec.type === "lines") {
        const node = fields.querySelector('[data-name="' + spec.name + '"]');
        body[spec.name] = parseLines(node ? node.value : "", spec.name, hl);
      } else {
        body[spec.name] = collectField(spec, fields);
      }
    }
    return body;
  }

  function requireChecked(fields, hl, name, message) {
    const box = fields.querySelector('[data-name="' + name + '"]');
    if (!box || !box.checked) throw hl.validationError(name, message);
  }

  function applyMasterKeyGates(fields, hl) {
    // Two separate gates: the secret key and the public recipient must
    // each be confirmed saved. Both flags stay in the payload.
    const gates = [
      ["secret_saved", "master age secret key"],
      ["recipient_saved", "public recipient for vault encryption"],
    ];
    for (const [name, label] of gates) {
      requireChecked(
        fields,
        hl,
        name,
        "confirm you saved the " + label + " before continuing",
      );
    }
  }

  function applyTotpGate(fields, body, hl) {
    requireChecked(
      fields,
      hl,
      "backup_confirmed",
      "confirm you saved the TOTP seed before submitting the code",
    );
    const code = String(body.code).trim();
    if (!/^[0-9]{6}$/.test(code))
      throw hl.validationError("code", "a 6-digit TOTP code is required");
    body.code = code;
    delete body.backup_confirmed;
  }

  function applyAdminCredentialsGates(fields, body, hl) {
    // Two separate gates, mirroring the CLI confirm prompts: each
    // generated secret must be confirmed stored before continuing.
    const gates = [
      ["web_api_token_saved", "generated WEB_API_TOKEN"],
      ["webhook_secret_saved", "generated GITHUB_WEBHOOK_SECRET"],
    ];
    for (const [name, label] of gates) {
      requireChecked(
        fields,
        hl,
        name,
        "confirm you saved the " + label + " before continuing",
      );
    }
    if (!body.restic_repository) {
      delete body.restic_repository;
      delete body.restic_password;
    }
  }

  function applyStepGates(fields, body, hl) {
    const state = window.hlWizardState;
    if (state.currentStep === "master-key-backup")
      applyMasterKeyGates(fields, hl);
    if (state.currentStep === "totp-enrollment")
      applyTotpGate(fields, body, hl);
    if (state.currentStep === "admin-credentials")
      applyAdminCredentialsGates(fields, body, hl);
    if (
      state.currentStep === "access-emails" &&
      !body.emails &&
      !body.confirm_empty
    )
      throw hl.validationError(
        "confirm_empty",
        "confirm the empty email list to continue; an empty list denies every request to control.<domain> until emails are configured",
      );
  }

  window.hlWizardCollect = function (hl) {
    hl = hl || window.hlCore;
    const state = window.hlWizardState;
    const fields = document.getElementById("wizard-fields");

    function collect() {
      const step = data.STEP_TAGS[state.currentStep];
      if (!step)
        throw hl.validationError(
          "step",
          "no typed payload for step " + state.currentStep,
        );
      const body = { step: step };
      if (state.currentStep === "volume-mapping" && window.hlWizardVolumes) {
        window.hlWizardVolumes.sync(fields);
        window.hlWizardVolumes.validate(fields, hl);
      }
      Object.assign(body, collectSpecs(fields, hl));
      if (state.currentStep === "service-selection")
        state.selectedServices = body.services.slice();
      if (
        state.currentStep === "scoped-secrets" &&
        window.hlWizardSource.presetEntry(state.presetName)
      )
        body.secrets = presetSecretValues(fields, hl);
      applyStepGates(fields, body, hl);
      window.hlWizardValidate.validateStep(hl, state.currentStep, body);
      return body;
    }

    window.hlWizardApi.collect = collect;
  };
})();
