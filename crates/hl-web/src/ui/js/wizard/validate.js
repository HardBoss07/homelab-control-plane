// Client-side mirror of the server-side wizard validation rules from
// hl-wizard and hl-cli. Each validator throws hl.validationError(field,
// message) so notifyError highlights the offending input before the daemon
// rejects the step. Kept separate from payload collection to honor the
// single-responsibility rule and the shared asset line budget.

(function () {
  // Mirrors verify_cloudflare() in homelab-d step.rs: the credential gate
  // needs the three API keys only. CF_TUNNEL_ID is supplied by the separate
  // tunnel step, so it stays out of this required set.
  const CF_REQUIRED_KEYS = [
    "CF_API_TOKEN",
    "CF_ACCOUNT_ID",
    "CF_ZONE_ID",
  ];
  const STACK_NAME_PATTERN = /^[a-z0-9][a-z0-9_-]*$/;
  const BOOLEAN_HOOKS = ["yes", "no", "y", "n", "true", "false"];

  function validateStep(hl, step, body) {
    if (step === "source-selection") {
      validateStackName(hl, body.stack_name);
      if (!body.location)
        throw hl.validationError("location", "source location cannot be empty");
    }
    if (step === "service-selection") {
      if (!body.services.length)
        throw hl.validationError("services", "select at least one service");
      validatePort(hl, body.published_port);
    }
    if (step === "exposure-tier") {
      const subdomain = String(body.subdomain).trim();
      if (body.exposure !== "internal" && (!subdomain || /\s/.test(subdomain)))
        throw hl.validationError(
          "subdomain",
          "this exposure tier requires a non-empty subdomain without spaces",
        );
    }
    if (step === "cloudflare-credentials") validateCloudflare(hl, body.secrets);
    if (step === "scoped-secrets") validateSecrets(hl, body.secrets);
    if (step === "volume-mapping") validateVolumes(hl, body.volumes);
    if (step === "backup-hook") validateBackupHook(hl, body.hook);
  }

  function validateStackName(hl, name) {
    const trimmed = String(name).trim();
    if (!trimmed)
      throw hl.validationError("stack_name", "stack name is required");
    if (trimmed.length > 63 || !STACK_NAME_PATTERN.test(trimmed))
      throw hl.validationError(
        "stack_name",
        "stack name must start with a lowercase letter or digit and use only lowercase letters, digits, '-' or '_'",
      );
  }

  function validatePort(hl, port) {
    if (!Number.isInteger(port) || port < 1 || port > 65535)
      throw hl.validationError(
        "published_port",
        "internal container port must be a whole number between 1 and 65535",
      );
  }

  function validateCloudflare(hl, secrets) {
    for (const key of CF_REQUIRED_KEYS) {
      if (!String(secrets[key] || "").trim())
        throw hl.validationError(
          "secrets",
          "Cloudflare value " + key + " is required and cannot be empty",
        );
    }
  }

  function validateSecrets(hl, secrets) {
    for (const [key, value] of Object.entries(secrets)) {
      if (!ENV_KEY_PATTERN.test(key))
        throw hl.validationError(
          "secrets",
          "invalid environment key '" + key + "'",
        );
      if (!String(value).trim())
        throw hl.validationError(
          "secrets",
          "secret '" + key + "' cannot be empty",
        );
    }
  }

  function validateVolumes(hl, volumes) {
    for (const volume of volumes) {
      const host = String(volume.host_subpath).trim();
      if (
        !host ||
        host.startsWith("/") ||
        host.includes("\\") ||
        host.split("/").some((part) => !part || part === "..")
      )
        throw hl.validationError(
          "volumes",
          "volume host subpath '" +
            volume.host_subpath +
            "' must be a safe relative path",
        );
      if (!String(volume.container_path).startsWith("/"))
        throw hl.validationError(
          "volumes",
          "volume container path '" +
            volume.container_path +
            "' must be absolute",
        );
      if (!String(volume.container_service).trim())
        throw hl.validationError(
          "volumes",
          "volume mapping requires a container service",
        );
    }
  }

  function validateBackupHook(hl, hook) {
    const trimmed = String(hook).trim();
    if (!trimmed) return;
    if (BOOLEAN_HOOKS.includes(trimmed.toLowerCase()))
      throw hl.validationError(
        "hook",
        "'" +
          trimmed +
          "' is not a database dump command. Leave blank to skip the pre-hook, or enter a real command such as pg_dump -U app app.",
      );
  }

  window.hlWizardValidate = { validateStep: validateStep };
})();
