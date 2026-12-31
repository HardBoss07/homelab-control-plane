// Guided wizard session half: starts, aborts, commits, and steps the wizard
// session, renders each step through the form module, and hands
// interrupted-session recovery to the wizard-pending module.

(function () {
  const FLOW_PATHS = { "init-node": "init", "add-stack": "add" };

  function flowPath(label) {
    return FLOW_PATHS[label] || label;
  }

  function isRejectedTotp(error) {
    return (
      Boolean(error) &&
      error.status === 400 &&
      error.code === "invalid_request" &&
      typeof error.message === "string" &&
      error.message.includes("TOTP verification failed: invalid TOTP code")
    );
  }

  window.hlWizardSession = function (hl) {
    hl = hl || window.hlCore;
    const state = window.hlWizardState;
    const render = window.hlWizardApi.render;
    const collect = window.hlWizardApi.collect;
    const form = document.getElementById("wizard-form");
    const abortButton = document.getElementById("abort-wizard");
    const commitButton = document.getElementById("commit-wizard");
    const startButton = document.getElementById("start-wizard");
    const backButton = document.getElementById("wizard-back");
    const submitButton = document.getElementById("submit-step");
    const loadPendingButton = document.getElementById("load-pending");

    // Abort, commit, and back are meaningless without an active session,
    // so all three buttons stay disabled until a session starts or resumes.
    abortButton.disabled = true;
    commitButton.disabled = true;
    backButton.disabled = true;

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
        "#start-wizard, #abort-wizard, #commit-wizard, #wizard-back, #submit-step, #load-pending, #wizard-pending button",
      );
      buttons.forEach((item) => (item.disabled = true));
      return hl.withBusy(button, action).finally(() => {
        busy = false;
        buttons.forEach((item) => (item.disabled = false));
        const active = Boolean(state.sessionId);
        abortButton.disabled = !active;
        commitButton.disabled = !(active && !state.currentStep);
        backButton.disabled = !active;
      });
    }

    function requireSession() {
      if (!state.sessionId)
        throw hl.validationError(
          "session",
          "start or resume a wizard session first",
        );
    }

    function sessionPath(suffix) {
      return "/api/wizard/" + encodeURIComponent(state.sessionId) + suffix;
    }

    async function startSession() {
      state.flow = document.getElementById("flow").value;
      const value = await hl.api("/api/wizard", {
        method: "POST",
        body: JSON.stringify({ flow: state.flow }),
      });
      beginSession(value);
      hl.notify("Wizard session started.", true);
      await refreshPending();
    }

    function commitOutput(value) {
      const warnings = Array.isArray(value.warnings) ? value.warnings : [];
      const lines = [];
      if (warnings.length) {
        lines.push("Commit completed with " + warnings.length + " warning(s):");
        for (const warning of warnings) lines.push("- " + String(warning));
        lines.push("");
      }
      lines.push(
        "Vault and manifest committed for session " + value.session_id + ".",
      );
      return lines.join("\n");
    }

    async function abortSession() {
      requireSession();
      const value = await hl.api(sessionPath("/abort"), { method: "POST" });
      // The abort response is a discard confirmation, so render a plain
      // sentence instead of dumping the raw response JSON.
      hl.print(
        "wizard-output",
        "Session " + value.session_id + " discarded.",
      );
      reset();
      hl.notify("Session discarded.", true);
      await refreshPending();
    }

    async function commitSession() {
      requireSession();
      const value = await hl.api(sessionPath("/commit"), { method: "POST" });
      hl.print("wizard-output", commitOutput(value));
      const warnings = Array.isArray(value.warnings) ? value.warnings : [];
      reset();
      hl.notify(
        warnings.length
          ? "Session committed with " + warnings.length + " warning(s)."
          : "Session committed.",
        warnings.length === 0,
      );
      await refreshPending();
    }

    async function stepBack() {
      requireSession();
      // Moving back re-renders the previous step, so clear any stale
      // transient error banner before the request starts.
      clearStepErrors();
      const value = await hl.api("/api/wizard/" + state.flow + "/step", {
        method: "POST",
        body: JSON.stringify({ session_id: state.sessionId, step: "back" }),
      });
      render(value);
    }

    async function postStep(body, submittingTotp) {
      try {
        return await hl.api("/api/wizard/" + state.flow + "/step", {
          method: "POST",
          body: JSON.stringify(body),
        });
      } catch (error) {
        // A rejected TOTP code gets a targeted hint; every other failure
        // is rethrown so the shared busy handler reports it.
        if (submittingTotp && isRejectedTotp(error))
          throw hl.validationError(
            "code",
            "Code rejected. Generate a fresh 6-digit code and try again.",
          );
        throw error;
      }
    }

    function notifyStepResult(value, submittingTotp) {
      if (value.needs_cloudflare)
        hl.notify(
          "Cloudflare credentials are required and will be verified live.",
          false,
        );
      else if (submittingTotp)
        hl.notify("Code accepted. The TOTP seed is stored securely.", true);
      else hl.notify("Step accepted.", true);
    }

    function handleStepSubmit() {
      // A fresh submission on the same step starts from a clean state: any
      // transient banner or field highlight from the previous attempt goes
      // away before the new request runs.
      clearStepErrors();
      if (!state.sessionId) {
        hl.notifyError(
          hl.validationError(
            "session",
            "start or resume a wizard session first",
          ),
        );
        return;
      }
      // A session whose flow is already complete has no current step: the
      // form is hidden and collect() has no field specs to gather, so a
      // stale submit event must not build or post a step payload.
      if (!state.currentStep) return;
      let body;
      try {
        body = Object.assign({ session_id: state.sessionId }, collect());
      } catch (error) {
        hl.notifyError(error);
        return;
      }
      const submittingTotp = state.currentStep === "totp-enrollment";
      guarded(submitButton, async () => {
        const value = await postStep(body, submittingTotp);
        // The step result replaces the old step UI, so a transient error
        // banner from a failed attempt never survives acceptance or a move
        // to the next step.
        clearStepErrors();
        notifyStepResult(value, submittingTotp);
        render(value);
      });
    }

    startButton.addEventListener("click", () =>
      guarded(startButton, startSession),
    );
    abortButton.addEventListener("click", () =>
      guarded(abortButton, abortSession),
    );
    commitButton.addEventListener("click", () =>
      guarded(commitButton, commitSession),
    );
    backButton.addEventListener("click", () => guarded(backButton, stepBack));
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      handleStepSubmit();
    });

    // Interrupted-session recovery lives in its own module; the session
    // module supplies the live-session hooks it needs. beginSession and
    // guarded are function declarations, so hoisting covers the order.
    const refreshPending = window.hlWizardPending.create(
      hl,
      state,
      beginSession,
      guarded,
    );
    loadPendingButton.addEventListener("click", () =>
      guarded(loadPendingButton, refreshPending),
    );
    hl.registerRefresher("onboarding", refreshPending);

    function beginSession(value) {
      state.sessionId = value.session_id;
      state.flow = flowPath(value.flow);
      document.getElementById("wizard-id").textContent = state.sessionId;
      render(value);
    }

    function reset() {
      state.sessionId = null;
      state.flow = null;
      state.currentStep = null;
      state.details = {};
      state.presetName = null;
      state.selectedServices = [];
      document.getElementById("wizard-fields").replaceChildren();
      form.classList.add("hidden");
      document.getElementById("wizard-id").textContent = "none";
      document.getElementById("wizard-step").textContent = "none";
      const debug = document.getElementById("wizard-debug");
      if (debug) debug.classList.add("hidden");
      const debugJson = document.getElementById("wizard-debug-json");
      if (debugJson) debugJson.textContent = "";
      abortButton.disabled = true;
      commitButton.disabled = true;
      backButton.disabled = true;
    }

    // Transient step errors do not outlive acceptance, navigation, or a
    // fresh submission. Mirrors the tab-switch cleanup in core/dom.js show():
    // drop stale error banners and field highlights, scoped to the
    // onboarding section so no other panel is touched.
    function clearStepErrors() {
      const section = document.getElementById("view-onboarding");
      if (!section) return;
      for (const node of section.querySelectorAll(".error-banner"))
        node.remove();
      for (const node of section.querySelectorAll(".field-error"))
        node.classList.remove("field-error");
    }

    // The scoped-secrets renderer clears stale banners when it runs, so the
    // session module publishes the cleanup on the shared wizard API.
    window.hlWizardApi.clearStepErrors = clearStepErrors;
  };
})();
