// Stack lifecycle action buttons: start, stop, restart, the TOTP-confirmed
// image update, and the TOTP-confirmed removal. Built by the stacks panel
// factory, which supplies the shared hl surface and the post-removal
// refresh callback. Every button stays busy-guarded through hl.withBusy.
// Each button renders a 16px icon backed by a standalone SVG asset in
// ui/assets/, masked with currentColor. The accessible name comes from
// aria-label and title, so the icon itself stays hidden from AT.

window.hlStacksActions = function (hl, refreshStacks) {
  const ICONS = ["start", "stop", "restart", "update", "remove"];

  // Builds one icon button. The icon span is aria-hidden and carries no name
  // of its own, so aria-label and title announce the action to assistive tech.
  function iconButton(icon, label, className, title) {
    if (!ICONS.includes(icon)) return null;
    const button = document.createElement("button");
    button.type = "button";
    button.className = className;
    button.setAttribute("aria-label", label);
    button.title = title || label;
    const graphic = document.createElement("span");
    graphic.className = "stack-icon stack-icon-" + icon;
    graphic.setAttribute("aria-hidden", "true");
    button.appendChild(graphic);
    return button;
  }

  async function runStackAction(stack, action) {
    const value = await hl.api(
      "/api/stacks/" + encodeURIComponent(stack) + "/" + action,
      { method: "POST" },
    );
    hl.notify("Stack " + value.stack + " " + value.action + ".", true);
    await refreshStacks({ silent: true });
  }

  function actionButton(stack, action) {
    const title =
      action === "restart"
        ? "restart " +
          stack +
          ": restarts containers in place and does not reload rotated secrets or updated env_file values. Use Start (up) or Apply to recreate containers."
        : undefined;
    const button = iconButton(
      action,
      action + " " + stack,
      action === "stop" ? "danger" : "",
      title,
    );
    button.addEventListener("click", () =>
      hl.withBusy(button, () => runStackAction(stack, action)),
    );
    return button;
  }

  async function updateStack(stack) {
    const values = await hl.confirmDialog({
      title: "Update image for " + stack,
      message:
        "This redeploys the stack at its pinned digest and runs the pre-update backup when configured. A current 6-digit TOTP code is required.",
      fields: [{ name: "code", label: "TOTP code", totp: true }],
    });
    if (!values) return;
    const value = await hl.api("/api/update/" + encodeURIComponent(stack), {
      method: "POST",
      body: JSON.stringify({ code: values.code }),
    });
    const label = value.changed
      ? "updated to " + value.digest
      : "already current";
    hl.notify("Stack " + value.stack + " " + label + ".", true);
    await refreshStacks({ silent: true });
  }

  function updateButton(stack) {
    const button = iconButton("update", "update image for " + stack, "");
    button.addEventListener("click", () =>
      hl.withBusy(button, () => updateStack(stack)),
    );
    return button;
  }

  async function removeStack(stack) {
    const values = await hl.confirmDialog({
      title: "Remove stack " + stack,
      message:
        "This stops every container of the stack, deletes it from the manifest, and removes its scoped .env file. Data under data/<stack>, runtime files under runtime/stacks/<stack>, and vault secret keys are retained.",
      fields: [
        {
          name: "confirm",
          label: "Type the stack name exactly",
          require: stack,
        },
        { name: "code", label: "TOTP code", totp: true },
      ],
    });
    if (!values) return;
    const value = await hl.api(
      "/api/stacks/" + encodeURIComponent(stack) + "/remove",
      {
        method: "POST",
        body: JSON.stringify({
          code: values.code,
          confirm: values.confirm,
        }),
      },
    );
    hl.notify("Stack " + value.stack + " removed.", true);
    await refreshStacks();
  }

  function removeButton(stack) {
    const button = iconButton("remove", "remove " + stack, "danger");
    button.addEventListener("click", () =>
      hl.withBusy(button, () => removeStack(stack)),
    );
    return button;
  }

  return {
    actionButton: actionButton,
    updateButton: updateButton,
    removeButton: removeButton,
  };
};
