(function () {
  const MAX_LINES = 200;
  const MAX_LINE_LENGTH = 200;
  const DEFAULT_PUBLISHED_PORT = "80";
  const TEXTAREA_ROWS = 4;
  const VOLUME_SPEC_PARTS = 3;
  const STEP_TAGS = {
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
    "deployment-options": "deployment-selected"
  };
  const FIELDS = {
    "host-prerequisites": [
      { name: "verified", label: "I verified Docker, the homelab user, /srv/homelab, and proxy-net", type: "checkbox" }
    ],
    "master-key-backup": [
      { name: "confirmed", label: "I saved the master age encryption key in a safe place", type: "checkbox" }
    ],
    "node-identity": [{ name: "name", label: "Node name" }],
    "root-domain": [{ name: "domain", label: "Root domain" }],
    "tailscale-ip": [{ name: "ip", label: "Tailscale IP (100.64.0.0/10)" }],
    "cloudflare-setup": [
      { name: "secrets", label: "Cloudflare credentials (KEY=value per line: CF_API_TOKEN, CF_ACCOUNT_ID, CF_ZONE_ID)", type: "lines" }
    ],
    "tunnel-setup": [
      { name: "tunnel_id", label: "Cloudflare Tunnel ID" },
      { name: "credentials_json", label: "Tunnel credentials JSON", type: "lines" }
    ],
    "totp-enrollment": [
      { name: "code", label: "Current 6-digit code from your authenticator app" }
    ],
    "admin-credentials": [
      { name: "secrets", label: "Admin secrets (KEY=value per line)", type: "lines" },
      { name: "restic_repository", label: "Restic repository (optional)" }
    ],
    "access-emails": [
      { name: "emails", label: "Operator emails allowed on the admin console (comma-separated)" }
    ],
    "source-selection": [
      { name: "stack_name", label: "Stack name" },
      { name: "source_type", label: "Source type", type: "select", options: ["preset", "git", "image"] },
      { name: "location", label: "Preset name, image, or Git URL" },
      { name: "build_mode", label: "Build mode", type: "select", options: ["ghcr", "local", "image"] }
    ],
    "service-selection": [
      { name: "services", label: "Services to expose", type: "checks" },
      { name: "published_port", label: "Published port", type: "number", value: DEFAULT_PUBLISHED_PORT }
    ],
    "exposure-tier": [
      { name: "exposure", label: "Exposure", type: "select", options: ["public", "zero-trust", "tailscale", "internal"] },
      { name: "subdomain", label: "Subdomain (blank for internal)" }
    ],
    "cloudflare-credentials": [
      { name: "secrets", label: "CF_API_TOKEN, CF_ACCOUNT_ID, CF_ZONE_ID, CF_TUNNEL_ID (KEY=value per line)", type: "lines" }
    ],
    "scoped-secrets": [{ name: "secrets", label: "Stack secrets (KEY=value per line)", type: "lines" }],
    "volume-mapping": [{ name: "volumes", label: "Volumes (service container_path host_subpath per line)", type: "lines" }],
    "backup-hook": [{ name: "hook", label: "Database dump command (optional)" }],
    "deployment-options": [
      { name: "auto_deploy", label: "Deploy on push", type: "checkbox" },
      { name: "branch", label: "Branch (optional)" }
    ]
  };

  window.hlWizard = function (hl) {
    let sessionId = null;
    let flow = null;
    let currentStep = null;
    let details = {};
    const form = document.getElementById("wizard-form");
    const fields = document.getElementById("wizard-fields");
    const output = document.getElementById("wizard-output");

    document.getElementById("start-wizard").addEventListener("click", async () => {
      try {
        flow = document.getElementById("flow").value;
        const data = await hl.api("/api/wizard", { method: "POST", body: JSON.stringify({ flow }) });
        sessionId = data.session_id;
        document.getElementById("wizard-id").textContent = sessionId;
        render(data);
        hl.setStatus("Wizard session started.", true);
      } catch (error) { hl.setStatus(error.message, false); }
    });

    document.getElementById("abort-wizard").addEventListener("click", async () => {
      try {
        if (!sessionId) throw new Error("start a wizard session first");
        const data = await hl.api("/api/wizard/" + encodeURIComponent(sessionId) + "/abort", { method: "POST" });
        hl.print("wizard-output", data);
        reset();
        hl.setStatus("Session discarded.", true);
      } catch (error) { hl.setStatus(error.message, false); }
    });

    document.getElementById("commit-wizard").addEventListener("click", async () => {
      try {
        if (!sessionId) throw new Error("start a wizard session first");
        const data = await hl.api("/api/wizard/" + encodeURIComponent(sessionId) + "/commit", { method: "POST" });
        hl.print("wizard-output", data);
        reset();
        hl.setStatus("Session committed.", true);
      } catch (error) { hl.setStatus(error.message, false); }
    });

    document.getElementById("wizard-back").addEventListener("click", async () => {
      try {
        if (!sessionId) throw new Error("start a wizard session first");
        const data = await hl.api("/api/wizard/" + flow + "/step", {
          method: "POST",
          body: JSON.stringify({ session_id: sessionId, step: "back" })
        });
        render(data);
      } catch (error) { hl.setStatus(error.message, false); }
    });

    form.addEventListener("submit", async (event) => {
      event.preventDefault();
      try {
        if (!sessionId) throw new Error("start a wizard session first");
        const body = Object.assign({ session_id: sessionId }, collect());
        const data = await hl.api("/api/wizard/" + flow + "/step", {
          method: "POST",
          body: JSON.stringify(body)
        });
        if (data.needs_cloudflare) hl.setStatus("Cloudflare credentials are required and will be verified live.", false);
        else hl.setStatus("Step accepted.", true);
        render(data);
      } catch (error) { hl.setStatus(error.message, false); }
    });

    function reset() {
      sessionId = null;
      flow = null;
      currentStep = null;
      details = {};
      form.classList.add("hidden");
      document.getElementById("wizard-id").textContent = "none";
      document.getElementById("wizard-step").textContent = "none";
    }

    function render(data) {
      details = data.details || {};
      currentStep = data.needs_cloudflare ? "cloudflare-credentials" : data.step;
      document.getElementById("wizard-step").textContent = currentStep || "ready to commit";
      hl.print("wizard-output", data);
      fields.replaceChildren();
      const specs = FIELDS[currentStep] || [];
      if (currentStep === "totp-enrollment" && details.otpauth_uri) {
        fields.appendChild(el("p", "muted", "Add this account to your authenticator, then submit."));
        fields.appendChild(el("pre", "", details.otpauth_uri));
      } else if (!specs.length && !currentStep) {
        fields.appendChild(el("p", "muted", "Every step is complete. Commit the session to apply it."));
      }
      for (const spec of specs) fields.appendChild(field(spec));
      form.classList.toggle("hidden", !currentStep && !specs.length ? false : !currentStep);
    }

    function field(spec) {
      const wrapper = el("div", "field");
      wrapper.appendChild(el("label", "", spec.label));
      if (spec.type === "lines") {
        const area = el("textarea");
        area.dataset.name = spec.name;
        area.rows = TEXTAREA_ROWS;
        area.maxLength = MAX_LINES * MAX_LINE_LENGTH;
        wrapper.appendChild(area);
      } else if (spec.type === "select") {
        const select = el("select");
        select.dataset.name = spec.name;
        for (const option of spec.options) {
          const node = el("option", "", option);
          node.value = option;
          select.appendChild(node);
        }
        wrapper.appendChild(select);
      } else if (spec.type === "checks") {
        const group = el("div", "checks");
        const services = (details.discovered && details.discovered.services) || [];
        for (const service of services) {
          const label = el("label");
          const box = el("input");
          box.type = "checkbox";
          box.dataset.name = spec.name;
          box.value = service.name;
          label.appendChild(box);
          label.appendChild(document.createTextNode(service.name));
          group.appendChild(label);
        }
        wrapper.appendChild(group);
      } else if (spec.type === "checkbox") {
        const box = el("input");
        box.type = "checkbox";
        box.dataset.name = spec.name;
        wrapper.appendChild(box);
      } else {
        const input = el("input");
        input.type = spec.type === "number" ? "number" : "text";
        input.dataset.name = spec.name;
        if (spec.value) input.value = spec.value;
        wrapper.appendChild(input);
      }
      return wrapper;
    }

    function collect() {
      const step = STEP_TAGS[currentStep];
      if (!step) throw new Error("no typed payload for step " + currentStep);
      const body = { step };
      const specs = FIELDS[currentStep] || [];
      for (const spec of specs) {
        const nodes = fields.querySelectorAll('[data-name="' + spec.name + '"]');
        if (spec.type === "checks") {
          body[spec.name] = Array.from(nodes).filter((node) => node.checked).map((node) => node.value);
        } else if (spec.type === "checkbox") {
          body[spec.name] = nodes[0] ? nodes[0].checked : false;
        } else if (spec.type === "number") {
          body[spec.name] = Number(nodes[0] ? nodes[0].value : 0);
        } else if (spec.type === "lines") {
          body[spec.name] = parseLines(nodes[0] ? nodes[0].value : "", spec.name);
        } else {
          body[spec.name] = nodes[0] ? nodes[0].value.trim() : "";
        }
      }
      if (currentStep === "admin-credentials" && !body.restic_repository) delete body.restic_repository;
      return body;
    }

    function parseLines(text, name) {
      if (name === "credentials_json") return text;
      if (name === "volumes") {
        return text.split("\n").map((line) => line.trim()).filter(Boolean).map((line) => {
          const parts = line.split(/\s+/);
          if (parts.length !== VOLUME_SPEC_PARTS) throw new Error("each volume line needs: service container_path host_subpath");
          return { container_service: parts[0], container_path: parts[1], host_subpath: parts[2] };
        });
      }
      const map = {};
      for (const line of text.split("\n")) {
        const trimmed = line.trim();
        if (!trimmed) continue;
        const index = trimmed.indexOf("=");
        if (index <= 0) throw new Error("each line must be KEY=value");
        map[trimmed.slice(0, index).trim()] = trimmed.slice(index + 1).trim();
      }
      return map;
    }
  };

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }
})();
