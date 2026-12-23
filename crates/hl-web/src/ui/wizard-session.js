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
    const startButton = document.getElementById("start-wizard");
    const backButton = document.getElementById("wizard-back");
    const submitButton = document.getElementById("submit-step");

    // Abort and commit are meaningless without an active session, so both
    // buttons stay disabled until a session starts or resumes.
    abortButton.disabled = true;
    commitButton.disabled = true;

    // One in-flight wizard action at a time: every wizard button, including
    // the Resume buttons rendered into the pending box, is disabled while
    // busy and re-entrant clicks are ignored. The finally block re-asserts
    // the disabled invariant because the busy cleanup re-enables buttons
    // unconditionally, even when reset() cleared the session. Commit needs
    // an active session whose flow is already complete: state.currentStep
    // is null exactly when the daemon would accept a commit.
    let busy = false;
    function guarded(button, action) {
      if (busy) return Promise.resolve();
      busy = true;
      const buttons = document.querySelectorAll(
        "#start-wizard, #abort-wizard, #commit-wizard, #wizard-back, #submit-step, #wizard-pending button",
      );
      buttons.forEach((item) => (item.disabled = true));
      return hl.withBusy(button, action).finally(() => {
        busy = false;
        buttons.forEach((item) => (item.disabled = false));
        const active = Boolean(state.sessionId);
        abortButton.disabled = !active;
        commitButton.disabled = !(active && !state.currentStep);
      });
    }

    startButton.addEventListener("click", () => {
      guarded(startButton, async () => {
        state.flow = document.getElementById("flow").value;
        const value = await hl.api("/api/wizard", {
          method: "POST",
          body: JSON.stringify({ flow: state.flow }),
        });
        beginSession(value);
        hl.notify("Wizard session started.", true);
        refreshPending();
      });
    });

    abortButton.addEventListener("click", () => {
      guarded(abortButton, async () => {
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
      });
    });

    commitButton.addEventListener("click", () => {
      guarded(commitButton, async () => {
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
      });
    });

    backButton.addEventListener("click", () => {
      guarded(backButton, async () => {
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
      });
    });

    form.addEventListener("submit", (event) => {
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
      guarded(submitButton, async () => {
        let value;
        try {
          value = await hl.api("/api/wizard/" + state.flow + "/step", {
            method: "POST",
            body: JSON.stringify(body),
          });
        } catch (error) {
          // A rejected TOTP code gets a targeted hint; every other failure
          // is rethrown so the shared busy handler reports it.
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
            throw hl.validationError(
              "code",
              "Code rejected. Generate a fresh 6-digit code and try again.",
            );
          throw error;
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
    });

    document
      .getElementById("load-pending")
      .addEventListener("click", refreshPending);
    hl.registerRefresher("onboarding", refreshPending);

    function beginSession(value) {
      state.sessionId = value.session_id;
      state.flow = flowPath(value.flow);
      document.getElementById("wizard-id").textContent = state.sessionId;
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
      // Resume starts a live session, so it carries the same busy guard as
      // the other wizard buttons: a double click must not fire two
      // concurrent resume requests.
      button.addEventListener("click", () => {
        guarded(button, async () => {
          const value = await hl.api("/api/wizard/resume", {
            method: "POST",
            body: JSON.stringify({ id: entry.id }),
          });
          beginSession(value);
          hl.notify("Session resumed.", true);
          refreshPending();
        });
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
