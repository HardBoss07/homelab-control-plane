// Guided wizard session half: starts, aborts, commits, and steps the wizard
// session, renders each step through the form module, and lists interrupted
// sessions from /api/wizard/pending for recovery.

(function () {
  const FLOW_PATHS = { "init-node": "init", "add-stack": "add" };

  window.hlWizardSession = function (hl) {
    hl = hl || window.hlCore;
    const state = window.hlWizardState;
    const render = window.hlWizardApi.render;
    const collect = window.hlWizardApi.collect;
    const form = document.getElementById("wizard-form");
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
          state.flow = document.getElementById("flow").value;
          const value = await hl.api("/api/wizard", {
            method: "POST",
            body: JSON.stringify({ flow: state.flow }),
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
          if (!state.sessionId)
            throw hl.validationError(
              "session",
              "start or resume a wizard session first",
            );
          const value = await hl.api(
            "/api/wizard/" + encodeURIComponent(state.sessionId) + "/abort",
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
          if (!state.sessionId)
            throw hl.validationError(
              "session",
              "start or resume a wizard session first",
            );
          const value = await hl.api(
            "/api/wizard/" + encodeURIComponent(state.sessionId) + "/commit",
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
          if (!state.sessionId)
            throw hl.validationError(
              "session",
              "start or resume a wizard session first",
            );
          const value = await hl.api("/api/wizard/" + state.flow + "/step", {
            method: "POST",
            body: JSON.stringify({ session_id: state.sessionId, step: "back" }),
          });
          render(value);
        } catch (error) {
          hl.notifyError(error);
        }
      });

    form.addEventListener("submit", async (event) => {
      event.preventDefault();
      if (!state.sessionId) {
        hl.notifyError(
          hl.validationError("session", "start or resume a wizard session first"),
        );
        return;
      }
      let body;
      try {
        body = Object.assign({ session_id: state.sessionId }, collect());
      } catch (error) {
        hl.notifyError(error);
        return;
      }
      const submittingTotp = state.currentStep === "totp-enrollment";
      let value;
      try {
        value = await hl.api("/api/wizard/" + state.flow + "/step", {
          method: "POST",
          body: JSON.stringify(body),
        });
      } catch (error) {
        const totpRejected =
          submittingTotp &&
          error &&
          error.status === 400 &&
          error.code === "invalid_request" &&
          typeof error.message === "string" &&
          error.message.includes(
            "TOTP verification failed: invalid TOTP code",
          );
        if (totpRejected)
          hl.notifyError(
            hl.validationError(
              "code",
              "Code rejected. Generate a fresh 6-digit code and try again.",
            ),
          );
        else hl.notifyError(error);
        return;
      }
      if (value.needs_cloudflare)
        hl.notify(
          "Cloudflare credentials are required and will be verified live.",
          false,
        );
      else if (submittingTotp)
        hl.notify("Code accepted. The TOTP seed is stored securely.", true);
      else hl.notify("Step accepted.", true);
      render(value);
    });

    document
      .getElementById("load-pending")
      .addEventListener("click", refreshPending);
    hl.registerRefresher("onboarding", refreshPending);

    function beginSession(value) {
      state.sessionId = value.session_id;
      state.flow = flowPath(value.flow);
      document.getElementById("wizard-id").textContent = state.sessionId;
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
      state.sessionId = null;
      state.flow = null;
      state.currentStep = null;
      state.details = {};
      document.getElementById("wizard-fields").replaceChildren();
      form.classList.add("hidden");
      document.getElementById("wizard-id").textContent = "none";
      document.getElementById("wizard-step").textContent = "none";
      abortButton.disabled = true;
      commitButton.disabled = true;
    }
  };
})();
