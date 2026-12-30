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

  function reportCopyFailure(button, hl, message) {
    flash(button, "Copy failed");
    hl.notify(message, false);
  }

  function copy(input, button, hl) {
    const value = input.value;
    if (!value) {
      flash(button, "Nothing to copy");
      return;
    }
    if (!navigator.clipboard || !navigator.clipboard.writeText) {
      reportCopyFailure(
        button,
        hl,
        "Clipboard access is unavailable. Select the value and copy it manually.",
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
          reportCopyFailure(
            button,
            hl,
            "Clipboard access was denied. Select the value and copy it manually.",
          );
        },
      );
    } catch (error) {
      reportCopyFailure(
        button,
        hl,
        "Clipboard access was denied. Select the value and copy it manually.",
      );
    }
  }

  function toggleButton(input, hl) {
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
    return toggle;
  }

  function copyButton(input, hl) {
    const copyButton = hl.el("button", "secondary", "Copy");
    copyButton.type = "button";
    copyButton.setAttribute("aria-label", "Copy password");
    copyButton.dataset.role = "password-copy";
    copyButton.addEventListener("click", () => copy(input, copyButton, hl));
    return copyButton;
  }

  // Builds the inline control row for one password input. The input stays
  // masked by default; Show only flips its type and never clears the value.
  function attachPasswordControls(input, hl) {
    hl = hl || window.hlCore;
    const controls = hl.el("div", "password-controls");
    controls.appendChild(toggleButton(input, hl));
    controls.appendChild(copyButton(input, hl));
    return controls;
  }

  window.hlWizardFieldControls = {
    attachPasswordControls: attachPasswordControls,
  };
})();
