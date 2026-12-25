// Theme polarity controller for the console header. The System, Light, and
// Dark buttons set data-theme on the document root and persist the choice
// in localStorage under one key. System removes the attribute so the
// prefers-color-scheme media query decides. This module stores only the UI
// preference; it never touches the hl-session cookie, the API token input,
// or any secret material.

(function () {
  const THEME_KEY = "hl-ui-theme";
  const root = document.documentElement;
  const buttons = document.querySelectorAll("[data-theme-choice]");
  if (buttons.length === 0) return;

  function applyTheme(choice, persist) {
    if (choice === "light" || choice === "dark") {
      root.setAttribute("data-theme", choice);
    } else {
      root.removeAttribute("data-theme");
    }
    for (const button of buttons) {
      const pressed = button.dataset.themeChoice === choice;
      button.setAttribute("aria-pressed", String(pressed));
      button.setAttribute("data-state", pressed ? "on" : "off");
    }
    if (!persist) return;
    try {
      localStorage.setItem(THEME_KEY, choice);
    } catch (error) {
      // Storage can be blocked; the page still themes for this session.
      void error;
    }
  }

  let stored = null;
  try {
    stored = localStorage.getItem(THEME_KEY);
  } catch (error) {
    void error;
  }
  const initial = stored === "light" || stored === "dark" ? stored : "system";
  applyTheme(initial, false);

  for (const button of buttons) {
    button.addEventListener("click", () =>
      applyTheme(button.dataset.themeChoice, true),
    );
  }
})();
