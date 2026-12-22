// Guided wizard panel: session start, step submission, commit, abort, plus
// recovery of interrupted sessions listed by /api/wizard/pending.

(function () {
  const data = window.hlWizardData;
  const FLOW_PATHS = { "init-node": "init", "add-stack": "add" };
  const TOTP_CODE_LENGTH = 6;
  const VOLUME_SPEC_PARTS = 3;

  window.hlWizard = function (hl) {
    hl = hl || window.hlCore;
    let sessionId = null;
    let flow = null;
    let currentStep = null;
    let details = {};
    const form = document.getElementById("wizard-form");
    const fields = document.getElementById("wizard-fields");
    const pendingBox = document.getElementById("wizard-pending");
    const abortButton = document.getElementById("abort-wizard");
    const commitButton = document.getElementById("commit-wizard");

    // Abort and commit are meaningless without an active session, so both
    // buttons stay disabled until a session starts or resumes.
    abortButton.disabled = true;
    commitButton.disabled = true;

    document
      .getElementById("start-wizard")
      .addEventListener("click", async () => {
        try {
          flow = document.getElementById("flow").value;
          const value = await hl.api("/api/wizard", {
            method: "POST",
            body: JSON.stringify({ flow }),
          });
          beginSession(value);
          hl.notify("Wizard session started.", true);
          refreshPending();
        } catch (error) {
          hl.notifyError(error);
        }
      });

    document
      .getElementById("abort-wizard")
      .addEventListener("click", async () => {
        try {
          if (!sessionId)
            throw hl.validationError(
              "session",
              "start or resume a wizard session first",
            );
          const value = await hl.api(
            "/api/wizard/" + encodeURIComponent(sessionId) + "/abort",
            { method: "POST" },
          );
          hl.print("wizard-output", value);
          reset();
          hl.notify("Session discarded.", true);
          refreshPending();
        } catch (error) {
          hl.notifyError(error);
        }
      });

    document
      .getElementById("commit-wizard")
      .addEventListener("click", async () => {
        try {
          if (!sessionId)
            throw hl.validationError(
              "session",
              "start or resume a wizard session first",
            );
          const value = await hl.api(
            "/api/wizard/" + encodeURIComponent(sessionId) + "/commit",
            { method: "POST" },
          );
          hl.print("wizard-output", value);
          reset();
          hl.notify("Session committed.", true);
          refreshPending();
        } catch (error) {
          hl.notifyError(error);
        }
      });

    document
      .getElementById("wizard-back")
      .addEventListener("click", async () => {
        try {
          if (!sessionId)
            throw hl.validationError(
              "session",
              "start or resume a wizard session first",
            );
          const value = await hl.api("/api/wizard/" + flow + "/step", {
            method: "POST",
            body: JSON.stringify({ session_id: sessionId, step: "back" }),
          });
          render(value);
        } catch (error) {
          hl.notifyError(error);
        }
      });

    form.addEventListener("submit", async (event) => {
      event.preventDefault();
      try {
        if (!sessionId)
          throw hl.validationError(
            "session",
            "start or resume a wizard session first",
          );
        const body = Object.assign({ session_id: sessionId }, collect());
        const value = await hl.api("/api/wizard/" + flow + "/step", {
          method: "POST",
          body: JSON.stringify(body),
        });
        if (value.needs_cloudflare)
          hl.notify(
            "Cloudflare credentials are required and will be verified live.",
            false,
          );
        else hl.notify("Step accepted.", true);
        render(value);
      } catch (error) {
        hl.notifyError(error);
      }
    });

    document
      .getElementById("load-pending")
      .addEventListener("click", refreshPending);
    hl.registerRefresher("onboarding", refreshPending);

    function beginSession(value) {
      sessionId = value.session_id;
      flow = flowPath(value.flow);
      document.getElementById("wizard-id").textContent = sessionId;
      abortButton.disabled = false;
      commitButton.disabled = false;
      render(value);
    }

    function flowPath(label) {
      return FLOW_PATHS[label] || label;
    }

    async function refreshPending() {
      try {
        const value = await hl.api("/api/wizard/pending");
        pendingBox.replaceChildren();
        const rows = value.pending || [];
        if (!rows.length) {
          pendingBox.appendChild(
            hl.el("p", "muted", "No interrupted wizard sessions."),
          );
          return;
        }
        for (const entry of rows) pendingBox.appendChild(pendingRow(entry));
      } catch (error) {
        hl.notifyError(error);
      }
    }

    function pendingRow(entry) {
      const row = hl.el("div", "row");
      row.appendChild(
        hl.el(
          "span",
          "muted",
          entry.id +
            " (" +
            entry.flow +
            ", next step: " +
            entry.next_step +
            ")",
        ),
      );
      const button = hl.el("button", "", "Resume");
      button.type = "button";
      button.addEventListener("click", async () => {
        try {
          const value = await hl.api("/api/wizard/resume", {
            method: "POST",
            body: JSON.stringify({ id: entry.id }),
          });
          beginSession(value);
          hl.notify("Session resumed.", true);
          refreshPending();
        } catch (error) {
          hl.notifyError(error);
        }
      });
      row.appendChild(button);
      return row;
    }

    function reset() {
      sessionId = null;
      flow = null;
      currentStep = null;
      details = {};
      form.classList.add("hidden");
      document.getElementById("wizard-id").textContent = "none";
      document.getElementById("wizard-step").textContent = "none";
      abortButton.disabled = true;
      commitButton.disabled = true;
    }

    function render(value) {
      details = value.details || {};
      currentStep = value.needs_cloudflare
        ? "cloudflare-credentials"
        : value.step;
      document.getElementById("wizard-step").textContent =
        currentStep || "ready to commit";
      hl.print("wizard-output", value);
      fields.replaceChildren();
      const specs = data.FIELDS[currentStep] || [];
      if (currentStep === "totp-enrollment" && details.otpauth_uri) {
        fields.appendChild(
          hl.el(
            "p",
            "muted",
            "Add this account to your authenticator, then submit.",
          ),
        );
        fields.appendChild(hl.el("pre", "", details.otpauth_uri));
      } else if (!specs.length && !currentStep) {
        fields.appendChild(
          hl.el(
            "p",
            "muted",
            "Every step is complete. Commit the session to apply it.",
          ),
        );
      }
      for (const spec of specs) fields.appendChild(field(spec));
      form.classList.toggle(
        "hidden",
        !currentStep && !specs.length ? false : !currentStep,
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
          (details.discovered && details.discovered.services) || [];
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
        input.type = spec.type === "number" ? "number" : "text";
        input.dataset.name = spec.name;
        if (spec.class) input.classList.add(spec.class);
        if (spec.inputMode) input.inputMode = spec.inputMode;
        if (spec.class === "totp") input.maxLength = TOTP_CODE_LENGTH;
        if (spec.value) input.value = spec.value;
        wrapper.appendChild(input);
      }
      return wrapper;
    }

    function collect() {
      const step = data.STEP_TAGS[currentStep];
      if (!step)
        throw hl.validationError(
          "step",
          "no typed payload for step " + currentStep,
        );
      const body = { step };
      const specs = data.FIELDS[currentStep] || [];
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
      if (currentStep === "totp-enrollment")
        body.code = hl.requireTotp(body.code);
      if (currentStep === "admin-credentials" && !body.restic_repository)
        delete body.restic_repository;
      return body;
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
            if (parts.length !== VOLUME_SPEC_PARTS)
              throw hl.validationError(
                "volumes",
                "each volume line needs: service container_path host_subpath",
              );
            return {
              container_service: parts[0],
              container_path: parts[1],
              host_subpath: parts[2],
            };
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
  };
})();
