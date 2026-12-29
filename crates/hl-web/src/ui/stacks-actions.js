// Stack lifecycle action buttons: start, stop, restart, the TOTP-confirmed
// image update, and the TOTP-confirmed removal. Built by the stacks panel
// factory, which supplies the shared hl surface and the post-removal
// refresh callback. Every button stays busy-guarded through hl.withBusy.
// Buttons render as 16px inline SVG icons; the accessible name comes from
// aria-label and title, so the icon markup itself stays hidden from AT.

window.hlStacksActions = function (hl, refreshStacks) {
  const SVG_NS = "http://www.w3.org/2000/svg";
  const ICON_PATHS = {
    start: "M5.5 3.5v9l7-4.5z",
    stop: "M5.5 4v8M10.5 4v8",
    restart: "M12.7 5.4A4.7 4.7 0 1 1 8 3.3M8 1.9l1.9 1.4L8 4.7",
    update: "M8 2v6M5.5 5.5 8 8l2.5-2.5M3.5 12.5h9",
    remove: "M4.5 4.5l7 7M11.5 4.5l-7 7",
  };

  // Builds one icon button. The svg is aria-hidden and carries no name of
  // its own, so aria-label and title announce the action to assistive tech.
  function iconButton(icon, label, className) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = className;
    button.setAttribute("aria-label", label);
    button.title = label;
    const svg = document.createElementNS(SVG_NS, "svg");
    svg.setAttribute("viewBox", "0 0 16 16");
    svg.setAttribute("aria-hidden", "true");
    svg.setAttribute("fill", "none");
    svg.setAttribute("stroke", "currentColor");
    svg.setAttribute("stroke-width", "1.5");
    svg.setAttribute("stroke-linecap", "round");
    svg.setAttribute("stroke-linejoin", "round");
    const path = document.createElementNS(SVG_NS, "path");
    path.setAttribute("d", ICON_PATHS[icon]);
    svg.appendChild(path);
    button.appendChild(svg);
    return button;
  }

  function actionButton(stack, action) {
    const button = iconButton(
      action,
      action + " " + stack,
      action === "stop" ? "danger" : "",
    );
    button.addEventListener("click", () =>
      hl.withBusy(button, async () => {
        const value = await hl.api(
          "/api/stacks/" + encodeURIComponent(stack) + "/" + action,
          { method: "POST" },
        );
        hl.notify("Stack " + value.stack + " " + value.action + ".", true);
      }),
    );
    return button;
  }

  function updateButton(stack) {
    const button = iconButton("update", "update image for " + stack, "");
    button.addEventListener("click", () =>
      hl.withBusy(button, async () => {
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
      }),
    );
    return button;
  }

  function removeButton(stack) {
    const button = iconButton("remove", "remove " + stack, "danger");
    button.addEventListener("click", () =>
      hl.withBusy(button, async () => {
        const values = await hl.confirmDialog({
          title: "Remove stack " + stack,
          message:
            "This stops every container of the stack, deletes it from the manifest, and removes its scoped .env file.",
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
        refreshStacks();
      }),
    );
    return button;
  }

  return {
    actionButton: actionButton,
    updateButton: updateButton,
    removeButton: removeButton,
  };
};
