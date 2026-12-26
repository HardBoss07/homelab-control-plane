// Session-scoped DOM scrub: clears wizard, panel, output, select, and banner
// state after sign out or session expiry. Sensitive input IDs stay in auth.js
// beside the session flow.

window.hlAuthScrub = {
  clear: function () {
    const fields = document.getElementById("wizard-fields");
    if (fields) fields.replaceChildren();
    const debugJson = document.getElementById("wizard-debug-json");
    if (debugJson) debugJson.textContent = "";
    const debug = document.getElementById("wizard-debug");
    if (debug) debug.classList.add("hidden");
    for (const id of ["wizard-id", "wizard-step"]) {
      const node = document.getElementById(id);
      if (node) node.textContent = "none";
    }
    for (const id of [
      "logs-output",
      "wizard-output",
      "journal-output",
      "status-output",
      "log-result",
      "stream-state",
      "rollback-output",
      "restore-output",
      "secrets-output",
      "password-output",
      "apply-output",
      "backup-output",
      "plan-summary",
      "doctor-health",
    ]) {
      const node = document.getElementById(id);
      if (node) node.textContent = "";
    }
    for (const id of [
      "wizard-pending",
      "stacks-table",
      "presets-table",
      "status-cards",
      "doctor-table",
      "plan-table",
      "secrets-list",
      "routes-output",
    ]) {
      const node = document.getElementById(id);
      if (node) node.replaceChildren();
    }
    for (const id of [
      "log-stack",
      "apply-stack",
      "rollback-stack",
      "restore-stack",
      "journal-stack",
      "restore-snapshot",
      "secret-rotate-stack",
    ]) {
      const select = document.getElementById(id);
      if (!select) continue;
      select.replaceChildren();
      if (id === "restore-snapshot") {
        const latest = document.createElement("option");
        latest.value = "";
        latest.textContent = "latest";
        select.appendChild(latest);
      }
    }
    for (const banner of document.querySelectorAll(".error-banner"))
      banner.remove();
  },
};
