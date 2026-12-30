// Console entry point. The shared core module runs first and the panel
// modules register their behavior here. The load order in index.html
// guarantees every dependency is defined before this file runs.

(function () {
  const MODULES = [
    "hlHelpers",
    "hlUiHelpers",
    "hlWizardForm",
    "hlWizardCollect",
    "hlWizardSession",
    "hlStacks",
    "hlSecrets",
    "hlStatus",
    "hlRoutes",
    "hlLogs",
    "hlJournal",
    "hlRestore",
    "hlRollback",
    "hlPanels",
  ];

  const hl = window.hlCore;
  const statusLine = document.getElementById("status");
  if (!hl) {
    if (statusLine) {
      statusLine.textContent = "Console core failed to load.";
      statusLine.className = "error";
    }
    return;
  }
  const missing = MODULES.filter((name) => typeof window[name] !== "function");
  if (missing.length) {
    hl.notify("Console modules failed to load: " + missing.join(", "), false);
    return;
  }
  for (const name of MODULES) window[name](hl);
  hl.show("onboarding");
})();
