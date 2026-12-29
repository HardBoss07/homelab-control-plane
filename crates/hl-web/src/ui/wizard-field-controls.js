// Inline password field controls: Show/Hide visibility toggle and Copy.
// Shared by the scoped-secrets renderer and generic wizard password fields.

(function () {
  const FEEDBACK_MS = 1500;

  function flash(button, label) {
    const original = button.dataset.label || button.textContent;
    button.dataset.label = original;
    button.textContent = label;
    window.setTimeout(() => {
      if (button.isConnected) button.textContent = original;
    }, FEEDBACK_MS);
  }

  function copy(input, button, hl) {
    const value = input.value;
    if (!value) {
      flash(button, "Nothing to copy");
      return;
    }
    if (!navigator.clipboard || !navigator.clipboard.writeText) {
      flash(button, "Copy failed");
      hl.notify(
        "Clipboard access is unavailable. Select the value and copy it manually.",
        false,
      );
      return;
    }
    try {
      navigator.clipboard.writeText(input.value).then(
        () => {
          flash(button, "Copied");
          hl.notify("Copied to clipboard.", true);
        },
        () => {
          flash(button, "Copy failed");
          hl.notify(
            "Clipboard access was denied. Select the value and copy it manually.",
            false,
          );
        },
      );
    } catch (error) {
      flash(button, "Copy failed");
      hl.notify(
        "Clipboard access was denied. Select the value and copy it manually.",
        false,
      );
    }
  }

  // Builds the inline control row for one password input. The input stays
  // masked by default; Show only flips its type and never clears the value.
  function attachPasswordControls(input, hl) {
    hl = hl || window.hlCore;
    const controls = hl.el("div", "password-controls");
    const toggle = hl.el("button", "secondary", "Show");
    toggle.type = "button";
    toggle.setAttribute("aria-label", "Show password");
    toggle.dataset.role = "password-toggle";
    toggle.addEventListener("click", () => {
      const reveal = input.type === "password";
      input.type = reveal ? "text" : "password";
      toggle.textContent = reveal ? "Hide" : "Show";
      toggle.setAttribute(
        "aria-label",
        reveal ? "Hide password" : "Show password",
      );
    });
    const copyButton = hl.el("button", "secondary", "Copy");
    copyButton.type = "button";
    copyButton.setAttribute("aria-label", "Copy password");
    copyButton.dataset.role = "password-copy";
    copyButton.addEventListener("click", () =>
      copy(input, copyButton, hl),
    );
    controls.appendChild(toggle);
    controls.appendChild(copyButton);
    return controls;
  }

  window.hlWizardFieldControls = {
    attachPasswordControls: attachPasswordControls,
  };
})();
