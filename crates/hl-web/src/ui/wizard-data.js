// Static wizard data: step event tags and per-step field specifications.
// Shared by the wizard panel so form definitions live in one place.

window.hlWizardData = {
  TEXTAREA_ROWS: 4,
  MAX_LINES: 200,
  MAX_LINE_LENGTH: 200,
  STEP_TAGS: {
    "host-prerequisites": "host-prerequisites",
    "master-key-backup": "master-key-backup",
    "node-identity": "node-identity",
    "root-domain": "root-domain",
    "tailscale-ip": "tailscale-ip",
    "cloudflare-setup": "cloudflare-credentials",
    "tunnel-setup": "tunnel-setup",
    "totp-enrollment": "totp-enrollment",
    "admin-credentials": "admin-credentials",
    "access-emails": "access-emails",
    "source-selection": "source-selected",
    "service-selection": "services-selected",
    "exposure-tier": "exposure-selected",
    "cloudflare-credentials": "cloudflare-credentials",
    "scoped-secrets": "secrets-provided",
    "volume-mapping": "volumes-selected",
    "backup-hook": "backup-hook-selected",
    "deployment-options": "deployment-selected",
  },
  FIELDS: {
    "host-prerequisites": [
      {
        name: "verified",
        label:
          "I verified Docker, the homelab user, /srv/homelab, and proxy-net",
        type: "checkbox",
      },
    ],
    "master-key-backup": [
      {
        name: "confirmed",
        label: "I saved the master age encryption key in a safe place",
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
      { name: "tunnel_id", label: "Cloudflare Tunnel ID" },
      {
        name: "credentials_json",
        label: "Tunnel credentials JSON",
        type: "lines",
      },
    ],
    "totp-enrollment": [
      {
        name: "code",
        label: "Current 6-digit code from your authenticator app",
        class: "totp",
        inputMode: "numeric",
      },
    ],
    "admin-credentials": [
      {
        name: "secrets",
        label: "Admin secrets (KEY=value per line)",
        type: "lines",
      },
      { name: "restic_repository", label: "Restic repository (optional)" },
    ],
    "access-emails": [
      {
        name: "emails",
        label: "Operator emails allowed on the admin console (comma-separated)",
      },
    ],
    "source-selection": [
      { name: "stack_name", label: "Stack name" },
      {
        name: "source_type",
        label: "Source type",
        type: "select",
        options: ["preset", "git", "image"],
      },
      { name: "location", label: "Preset name, image, or Git URL" },
      {
        name: "build_mode",
        label: "Build mode",
        type: "select",
        options: ["ghcr", "local", "image"],
      },
    ],
    "service-selection": [
      { name: "services", label: "Services to expose", type: "checks" },
      {
        name: "published_port",
        label: "Published port",
        type: "number",
        value: "80",
      },
    ],
    "exposure-tier": [
      {
        name: "exposure",
        label: "Exposure",
        type: "select",
        options: ["public", "zero-trust", "tailscale", "internal"],
      },
      { name: "subdomain", label: "Subdomain (blank for internal)" },
    ],
    "cloudflare-credentials": [
      {
        name: "secrets",
        label:
          "CF_API_TOKEN, CF_ACCOUNT_ID, CF_ZONE_ID, CF_TUNNEL_ID (KEY=value per line)",
        type: "lines",
      },
    ],
    "scoped-secrets": [
      {
        name: "secrets",
        label: "Stack secrets (KEY=value per line)",
        type: "lines",
      },
    ],
    "volume-mapping": [
      {
        name: "volumes",
        label: "Volumes (service container_path host_subpath per line)",
        type: "lines",
      },
    ],
    "backup-hook": [
      { name: "hook", label: "Database dump command (optional)" },
    ],
    "deployment-options": [
      { name: "auto_deploy", label: "Deploy on push", type: "checkbox" },
      { name: "branch", label: "Branch (optional)" },
    ],
  },
};
