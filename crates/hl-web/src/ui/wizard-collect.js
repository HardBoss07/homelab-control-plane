// Guided wizard payload half: reads the rendered step fields, applies the
// per-step confirmation gates, and parses multi-line secret and volume
// inputs into typed payloads. Server-rule mirroring lives in
// wizard-validate.js, which runs before the payload is sent.

(function () {
  const data = window.hlWizardData;
  const VOLUME_SPEC_PARTS = 3;
  const VOLUME_SPEC_PARTS_WITH_OWNER = 5;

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
      const body = { step };
      if (
        state.currentStep === "volume-mapping" &&
        window.hlWizardVolumes
      )
        window.hlWizardVolumes.sync(fields);
      const specs = data.FIELDS[state.currentStep] || [];
      for (const spec of specs) {
        const nodes = fields.querySelectorAll(
          '[data-name="' + spec.name + '"]',
        );
        if (spec.type === "checks") {
          body[spec.name] = Array.from(nodes)
            .filter((node) => node.checked)
            .map((node) => node.value);
        } else if (spec.type === "checkbox") {
          body[spec.name] = nodes[0] ? nodes[0].checked : false;
        } else if (spec.type === "number") {
          body[spec.name] = Number(nodes[0] ? nodes[0].value : 0);
        } else if (spec.type === "lines") {
          body[spec.name] = parseLines(
            nodes[0] ? nodes[0].value : "",
            spec.name,
          );
        } else {
          body[spec.name] = nodes[0] ? nodes[0].value.trim() : "";
        }
      }
      if (state.currentStep === "service-selection")
        state.selectedServices = body.services.slice();
      if (
        state.currentStep === "scoped-secrets" &&
        window.hlWizardSource.presetEntry(state.presetName)
      )
        body.secrets = presetSecretValues(hl);
      if (state.currentStep === "master-key-backup") {
        // Two separate gates: the secret key and the public recipient must
        // each be confirmed saved. Both flags stay in the payload.
        const gates = [
          ["secret_saved", "master age secret key"],
          ["recipient_saved", "public recipient for vault encryption"],
        ];
        for (const [name, label] of gates) {
          const box = fields.querySelector('[data-name="' + name + '"]');
          if (!box || !box.checked)
            throw hl.validationError(
              name,
              "confirm you saved the " + label + " before continuing",
            );
        }
      }
      if (state.currentStep === "totp-enrollment") {
        const confirmed = fields.querySelector(
          '[data-name="backup_confirmed"]',
        );
        if (!confirmed || !confirmed.checked)
          throw hl.validationError(
            "backup_confirmed",
            "confirm you saved the TOTP seed before submitting the code",
          );
        const code = String(body.code).trim();
        if (!/^[0-9]{6}$/.test(code))
          throw hl.validationError("code", "a 6-digit TOTP code is required");
        body.code = code;
        delete body.backup_confirmed;
      }
      if (state.currentStep === "admin-credentials") {
        // Two separate gates, mirroring the CLI confirm prompts: each
        // generated secret must be confirmed stored before continuing.
        const gates = [
          ["web_api_token_saved", "generated WEB_API_TOKEN"],
          ["webhook_secret_saved", "generated GITHUB_WEBHOOK_SECRET"],
        ];
        for (const [name, label] of gates) {
          const box = fields.querySelector('[data-name="' + name + '"]');
          if (!box || !box.checked)
            throw hl.validationError(
              name,
              "confirm you saved the " + label + " before continuing",
            );
        }
        if (!body.restic_repository) {
          delete body.restic_repository;
          delete body.restic_password;
        }
      }
      if (
        state.currentStep === "access-emails" &&
        !body.emails &&
        !body.confirm_empty
      )
        throw hl.validationError(
          "confirm_empty",
          "confirm the empty email list to continue; an empty list denies every request to control.<domain> until emails are configured",
        );
      window.hlWizardValidate.validateStep(hl, state.currentStep, body);
      return body;
    }

    // Preset mode reads one dynamic input per secret spec. Required blanks
    // fail here with the shared validation error shape; optional blanks stay
    // out of the payload because the daemon rejects empty values; alias keys
    // mirror the CLI's insert_value expansion.
    function presetSecretValues(hl) {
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

    function parseLines(text, name) {
      if (name === "credentials_json") return text;
      if (name === "volumes") {
        return text
          .split("\n")
          .map((line) => line.trim())
          .filter(Boolean)
          .map((line) => {
            const parts = line.split(/\s+/);
            if (
              parts.length !== VOLUME_SPEC_PARTS &&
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
            if (parts.length === VOLUME_SPEC_PARTS_WITH_OWNER) {
              const uid = Number(parts[3]);
              const gid = Number(parts[4]);
              if (
                !Number.isInteger(uid) ||
                !Number.isInteger(gid) ||
                uid < 0 ||
                gid < 0 ||
                uid > 4294967295 ||
                gid > 4294967295
              )
                throw hl.validationError(
                  "volumes",
                  "volume uid and gid must be whole numbers from 0 to 4294967295",
                );
              mapping.uid = uid;
              mapping.gid = gid;
            }
            return mapping;
          });
      }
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

    window.hlWizardApi.collect = collect;
  };
})();
