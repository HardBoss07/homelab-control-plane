// Static wizard data: step event tags and console limits. The per-step
// field specifications live in wizard-data-fields.js, which loads right
// after this file and attaches FIELDS to the shared hlWizardData object.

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
};
