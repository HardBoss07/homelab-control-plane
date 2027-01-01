// Per-step field specifications for the guided wizard: labels, required
// markers, placeholders, defaults, and hints that mirror the hl-cli
// wizard wording and the server-side rules in hl-wizard. Attaches
// FIELDS to window.hlWizardData, which wizard/data.js creates first.

window.hlWizardData.FIELDS = {
  "host-prerequisites": [
    {
      name: "verified",
      label: "I verified Docker, the homelab user, /srv/homelab, and proxy-net",
      type: "checkbox",
    },
  ],
  "master-key-backup": [
    {
      name: "secret_saved",
      label: "I saved the master age secret key in a safe place",
      type: "checkbox",
    },
    {
      name: "recipient_saved",
      label: "I saved the public recipient for vault encryption",
      type: "checkbox",
    },
  ],
  "node-identity": [{ name: "name", label: "Node name" }],
  "root-domain": [{ name: "domain", label: "Root domain" }],
  "tailscale-ip": [{ name: "ip", label: "Tailscale IP (100.64.0.0/10)" }],
  "cloudflare-setup": [
    {
      name: "secrets",
      label:
        "Cloudflare credentials (KEY=value per line: CF_API_TOKEN, CF_ACCOUNT_ID, CF_ZONE_ID)",
      type: "lines",
    },
  ],
  "tunnel-setup": [
    {
      name: "mode",
      label: "Tunnel setup mode",
      type: "select",
      options: ["create", "reuse", "manual"],
    },
    {
      name: "tunnel_name",
      label: "New tunnel name (create mode only; blank uses the node name)",
    },
    {
      name: "tunnel_id",
      label: "Cloudflare Tunnel ID (reuse or manual mode)",
    },
    {
      name: "credentials_json",
      label:
        "Tunnel credentials JSON with AccountTag, TunnelSecret, TunnelID (reuse or manual mode)",
      type: "lines",
    },
  ],
  "totp-enrollment": [
    {
      name: "backup_confirmed",
      label: "I have scanned and saved the TOTP seed in my authenticator app",
      type: "checkbox",
    },
    {
      name: "code",
      label: "Current 6-digit code from your authenticator app",
      class: "totp",
      inputMode: "numeric",
    },
  ],
  "admin-credentials": [
    {
      name: "web_api_token_saved",
      label: "I saved the generated WEB_API_TOKEN to my password manager",
      type: "checkbox",
    },
    {
      name: "webhook_secret_saved",
      label:
        "I saved the generated GITHUB_WEBHOOK_SECRET to my password manager",
      type: "checkbox",
    },
    {
      name: "restic_repository",
      label:
        "Restic repository (optional; absolute local path or s3:, b2:, rest:, sftp:, rclone:, gs:, or azure: URI)",
    },
    {
      name: "restic_password",
      label: "Restic repository password (required when a repository is set)",
      type: "password",
    },
  ],
  "access-emails": [
    {
      name: "emails",
      label: "Operator emails allowed on the admin console (comma-separated)",
    },
    {
      name: "confirm_empty",
      label:
        "I understand an empty list fails closed: Cloudflare Access creates no policy and denies every request to control.<domain> until emails are configured",
      type: "checkbox",
    },
  ],
  "source-selection": [
    {
      name: "stack_name",
      label: "Stack name",
      required: true,
      placeholder: "nextcloud",
      hint: "Stack directory and Compose project name. 1-63 characters, starting with a lowercase letter or digit; only lowercase letters, digits, '-', and '_'.",
    },
    {
      name: "source_type",
      label: "Source type",
      required: true,
      type: "select",
      options: [
        ["preset", "Vendored preset"],
        ["git", "Git repository"],
        ["image", "Container image"],
      ],
    },
    // The location control and its label are specialized per source type
    // by wizard/source.js; this is the initial text-field shape.
    {
      name: "location",
      label: "Location",
      type: "source-location",
      required: true,
      placeholder: "https://github.com/owner/repo.git",
      hint: "A preset name, a Git URL, or an image reference, matching the source type.",
    },
    {
      name: "build_mode",
      label: "Build mode",
      required: true,
      type: "select",
      options: ["ghcr", "local", "image"],
      hint: "Preset and image sources are locked to the image build mode.",
    },
  ],
  "service-selection": [
    {
      name: "services",
      label: "Services to deploy",
      type: "checks",
      required: true,
      hint: "At least one service. Traefik routes to the selected service over proxy-net; no host port is published.",
    },
    {
      name: "published_port",
      label: "Internal container port (Traefik backend target)",
      type: "number",
      required: true,
      prefill: "first-port",
      value: "8080",
      hint: "The port the app listens on inside the container. Traefik proxies to http://<service>:<port>; this never opens a host port.",
    },
  ],
  "exposure-tier": [
    {
      name: "exposure",
      label: "Exposure tier",
      type: "select",
      options: [
        ["public", "Public (Cloudflare Tunnel)"],
        ["zero-trust", "Zero Trust (Cloudflare Access)"],
        ["tailscale", "Tailscale mesh only"],
        ["internal", "Internal (no route)"],
      ],
      hint: "Public and zero-trust tiers need Cloudflare credentials; the wizard pauses to collect them when the vault has none.",
    },
    {
      name: "subdomain",
      label: "Subdomain",
      placeholder: "media",
      hint: "Left label of the route hostname, for example media.<root-domain>. Required for every tier except internal; no spaces.",
    },
  ],
  "cloudflare-credentials": [
    {
      name: "secrets",
      label: "Cloudflare credentials (KEY=value per line)",
      type: "lines",
      placeholder: "CF_API_TOKEN=...\nCF_ACCOUNT_ID=...\nCF_ZONE_ID=...",
      hint: "Keys: CF_API_TOKEN, CF_ACCOUNT_ID, and CF_ZONE_ID. Verified live against the Cloudflare API when you submit. CF_TUNNEL_ID is not required here; the tunnel step supplies it.",
    },
  ],
  "scoped-secrets": [
    {
      name: "secrets",
      label: "Stack secrets",
      required: true,
      type: "lines",
      placeholder: "APP_API_KEY=replace-me\nAPP_DB_USER=app",
      hint: "One KEY=value pair per line. Keys must match [A-Za-z_][A-Za-z0-9_]* and values must not be empty. Stored in the age vault, never in the manifest.",
    },
  ],
  "volume-mapping": [
    {
      name: "volumes",
      label: "Volume mappings",
      type: "lines",
      placeholder:
        "nextcloud /var/www/html var-www-html 33 33\nnextcloud_db /var/lib/mysql var-lib-mysql 999 999",
      hint: "Use the row editor below to add mappings with service, container path, host subpath, and optional uid/gid. The subpath is relative inside /srv/homelab/data/<stack>/ and must avoid '..', backslashes, and empty segments. Ownership hints: 33 = www-data (web), 999 = mysql (database), 1000 = regular user.",
    },
  ],
  "backup-hook": [
    {
      name: "hook",
      label: "Database dump pre-hook",
      placeholder: "pg_dump -U app app",
      hint: "Runs before every backup; blank skips it. Boolean-looking answers (yes, no, y, n, true, false) are rejected. When the chosen preset recommends a hook, it is filled automatically; use the button above to restore it after editing.",
    },
  ],
  "deployment-options": [
    {
      name: "auto_deploy",
      label: "Deploy automatically on webhook pushes",
      type: "checkbox",
      hint: "When off, pushes only register; use Start on the stack row or run Apply from the Apply panel after review.",
    },
    {
      name: "branch",
      label: "Branch to track",
      placeholder: "main",
      hint: "Git sources only; blank uses the default branch.",
    },
  ],
};
