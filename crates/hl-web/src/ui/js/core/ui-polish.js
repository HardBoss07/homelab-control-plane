"use strict";

/* Standalone UI-only progressive enhancement layer for Homelab Control Plane.
   Handles navigation disclosure/sub-menus, keyboard traversal, custom tooltips,
   ARIA/state mirroring, horizontal overflow cues, and modal focus trapping.
   ZERO network requests, ZERO business logic, ZERO routing or storage. */

(function () {
  const prefersReducedMotion =
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  const HAMBURGER_PATH = "M3 5h12M3 9h12M3 13h12";
  const CLOSE_PATH = "M4 4l10 10M14 4L4 14";

  /* -----------------------------------------------------------------------
     1. NAVIGATION SUB-MENUS & MOBILE DRAWER CONTROLLER
     ----------------------------------------------------------------------- */
  function initNavigation() {
    const nav = document.querySelector("nav.tabs");
    const drawerToggle = document.querySelector(".nav-drawer-toggle");
    if (!nav) return;

    function syncDrawerIcon(isOpen) {
      if (!drawerToggle) return;
      drawerToggle.setAttribute("aria-expanded", String(isOpen));
      const path = drawerToggle.querySelector("svg path");
      if (path) {
        path.setAttribute("d", isOpen ? CLOSE_PATH : HAMBURGER_PATH);
      }
    }

    function closeAllSubmenus(restoreFocusTo) {
      nav
        .querySelectorAll(".nav-trigger[aria-expanded='true']")
        .forEach((btn) => {
          btn.setAttribute("aria-expanded", "false");
          const menuId = btn.getAttribute("aria-controls");
          const menu = menuId
            ? document.getElementById(menuId)
            : btn.nextElementSibling;
          if (menu && menu.classList.contains("nav-submenu")) {
            menu.classList.add("hidden");
          }
        });
      if (restoreFocusTo && typeof restoreFocusTo.focus === "function") {
        restoreFocusTo.focus();
      }
    }

    function closeDrawer(restoreFocus) {
      if (!drawerToggle || nav.getAttribute("data-open") !== "true") return;
      nav.setAttribute("data-open", "false");
      syncDrawerIcon(false);
      closeAllSubmenus();
      if (restoreFocus) drawerToggle.focus();
    }

    function positionSubmenu(menu) {
      menu.removeAttribute("data-align");
      menu.style.left = "";
      menu.style.right = "";
      const rect = menu.getBoundingClientRect();
      if (rect.right > window.innerWidth - 12) {
        menu.setAttribute("data-align", "right");
        const shifted = menu.getBoundingClientRect();
        if (shifted.left < 12) {
          // Right alignment would clip against the viewport edge; pin the
          // left edge 12px in relative to the positioned host instead.
          const host = menu.offsetParent;
          const hostLeft = host ? host.getBoundingClientRect().left : 0;
          menu.style.left = `${12 - hostLeft}px`;
          menu.style.right = "auto";
        }
      }
    }

    function syncActiveGroupStates() {
      nav.querySelectorAll(".nav-group").forEach((group) => {
        const trigger = group.querySelector(".nav-trigger");
        if (!trigger) return;
        const activeChild = group.querySelector(
          ".nav-submenu button.active, .nav-submenu button[data-state='on']",
        );
        if (activeChild) {
          trigger.setAttribute("data-active-group", "true");
        } else {
          trigger.removeAttribute("data-active-group");
        }
      });
      nav.querySelectorAll("button[data-view]").forEach((btn) => {
        const isOn =
          btn.classList.contains("active") ||
          btn.getAttribute("data-state") === "on";
        if (isOn) {
          btn.setAttribute("aria-current", "page");
        } else {
          btn.removeAttribute("aria-current");
        }
      });
    }

    if (drawerToggle) {
      syncDrawerIcon(nav.getAttribute("data-open") === "true");
      drawerToggle.addEventListener("click", () => {
        const isOpen = nav.getAttribute("data-open") === "true";
        nav.setAttribute("data-open", String(!isOpen));
        syncDrawerIcon(!isOpen);
        if (isOpen) closeAllSubmenus();
      });
    }

    nav.addEventListener("click", (e) => {
      const trigger = e.target.closest(".nav-trigger");
      if (trigger) {
        const isExpanded = trigger.getAttribute("aria-expanded") === "true";
        closeAllSubmenus();
        hideTooltip();
        if (!isExpanded) {
          trigger.setAttribute("aria-expanded", "true");
          const menuId = trigger.getAttribute("aria-controls");
          const menu = menuId
            ? document.getElementById(menuId)
            : trigger.nextElementSibling;
          if (menu && menu.classList.contains("nav-submenu")) {
            menu.classList.remove("hidden");
            positionSubmenu(menu);
            const firstItem = menu.querySelector("button:not(:disabled)");
            if (firstItem) firstItem.focus();
          }
        }
        return;
      }

      const viewBtn = e.target.closest("button[data-view]");
      if (viewBtn) {
        closeAllSubmenus();
        closeDrawer(false);
      }
    });

    nav.addEventListener("keydown", (e) => {
      if (e.key === "Escape") {
        const openMenu = e.target.closest(".nav-submenu");
        if (openMenu) {
          e.preventDefault();
          const group = openMenu.closest(".nav-group");
          const trigger = group ? group.querySelector(".nav-trigger") : null;
          closeAllSubmenus(trigger);
          return;
        }
        const expandedTrigger = e.target.closest(
          ".nav-trigger[aria-expanded='true']",
        );
        if (expandedTrigger) {
          e.preventDefault();
          closeAllSubmenus(expandedTrigger);
          return;
        }
        if (nav.getAttribute("data-open") === "true") {
          e.preventDefault();
          closeDrawer(true);
          return;
        }
      }

      const openMenu = e.target.closest(".nav-submenu");
      if (!openMenu) return;
      const items = Array.from(
        openMenu.querySelectorAll("button:not(:disabled)"),
      );
      if (!items.length) return;
      const idx = items.indexOf(document.activeElement);

      if (e.key === "ArrowDown") {
        e.preventDefault();
        items[(idx + 1) % items.length].focus();
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        items[(idx - 1 + items.length) % items.length].focus();
      } else if (e.key === "Home") {
        e.preventDefault();
        items[0].focus();
      } else if (e.key === "End") {
        e.preventDefault();
        items[items.length - 1].focus();
      }
    });

    nav.addEventListener("focusout", (e) => {
      const group = e.target.closest(".nav-group");
      if (!group) return;
      if (e.relatedTarget && !group.contains(e.relatedTarget)) {
        const trigger = group.querySelector(
          ".nav-trigger[aria-expanded='true']",
        );
        if (trigger) closeAllSubmenus();
      }
    });

    // The drawer toggle lives outside nav, so Escape pressed while focus sits
    // on it or elsewhere in the page never reaches the nav-scoped handler.
    document.addEventListener("keydown", (e) => {
      if (e.key !== "Escape") return;
      if (nav.getAttribute("data-open") !== "true") return;
      if (document.querySelector(".modal-overlay:not(.hidden):not([hidden])"))
        return;
      closeDrawer(true);
    });

    let resizeRaf = null;
    window.addEventListener("resize", () => {
      if (resizeRaf) return;
      resizeRaf = requestAnimationFrame(() => {
        resizeRaf = null;
        nav
          .querySelectorAll(".nav-submenu:not(.hidden)")
          .forEach(positionSubmenu);
      });
    });

    document.addEventListener("click", (e) => {
      if (
        !nav.contains(e.target) &&
        (!drawerToggle || !drawerToggle.contains(e.target))
      ) {
        closeAllSubmenus();
      }
    });

    const navObserver = new MutationObserver(syncActiveGroupStates);
    navObserver.observe(nav, {
      subtree: true,
      attributes: true,
      attributeFilter: ["class", "data-state"],
    });
    syncActiveGroupStates();
  }

  /* -----------------------------------------------------------------------
     2. CUSTOM TOOLTIP CONTROLLER
     ----------------------------------------------------------------------- */
  let tooltipEl = null;
  let tooltipTimer = null;
  let activeTipTarget = null;
  let pendingTipTarget = null;

  // Detach only this layer's tooltip id from a target's description so
  // dynamic error ids added elsewhere survive.
  function detachTooltipDescribedBy(target) {
    if (!target || !tooltipEl) return;
    const cur = target.getAttribute("aria-describedby") || "";
    const next = cur
      .split(/\s+/)
      .filter((id) => id && id !== tooltipEl.id)
      .join(" ");
    if (next) {
      target.setAttribute("aria-describedby", next);
    } else {
      target.removeAttribute("aria-describedby");
    }
  }

  function ensureTooltipEl() {
    if (tooltipEl) return tooltipEl;
    tooltipEl = document.createElement("div");
    tooltipEl.className = "ui-tooltip hidden";
    tooltipEl.setAttribute("role", "tooltip");
    tooltipEl.id = "ui-global-tooltip";
    const arrow = document.createElement("span");
    arrow.className = "ui-tooltip-arrow";
    tooltipEl.appendChild(arrow);
    document.body.appendChild(tooltipEl);
    return tooltipEl;
  }

  function migrateNativeTitles(root) {
    if (!root) return;
    if (
      root.nodeType === 1 &&
      root.hasAttribute &&
      root.hasAttribute("title")
    ) {
      const text = root.getAttribute("title");
      if (text && !root.hasAttribute("data-tooltip")) {
        root.setAttribute("data-tooltip", text);
      }
      root.removeAttribute("title");
    }
    if (root.querySelectorAll) {
      root.querySelectorAll("[title]").forEach((el) => {
        const text = el.getAttribute("title");
        if (text && !el.hasAttribute("data-tooltip")) {
          el.setAttribute("data-tooltip", text);
        }
        el.removeAttribute("title");
      });
    }
  }

  function showTooltip(target) {
    const text = target.getAttribute("data-tooltip");
    if (!text) return;
    if (activeTipTarget && activeTipTarget !== target) {
      detachTooltipDescribedBy(activeTipTarget);
    }
    const tip = ensureTooltipEl();
    const arrow = tip.querySelector(".ui-tooltip-arrow");
    tip.textContent = text;
    tip.appendChild(arrow);
    tip.classList.remove("hidden");
    activeTipTarget = target;

    const accName = (
      target.getAttribute("aria-label") ||
      target.textContent ||
      ""
    ).trim();
    if (accName !== text.trim()) {
      const cur = target.getAttribute("aria-describedby") || "";
      const tokens = cur.split(/\s+/).filter(Boolean);
      if (!tokens.includes(tip.id)) tokens.push(tip.id);
      target.setAttribute("aria-describedby", tokens.join(" "));
    }

    const rect = target.getBoundingClientRect();
    const tipRect = tip.getBoundingClientRect();
    const pad = 8;

    let placement = "top";
    let top = rect.top - tipRect.height - pad;
    if (top < 8) {
      placement = "bottom";
      top = rect.bottom + pad;
    }

    let left = rect.left + rect.width / 2 - tipRect.width / 2;
    left = Math.max(8, Math.min(left, window.innerWidth - tipRect.width - 8));

    tip.setAttribute("data-placement", placement);
    tip.style.top = `${Math.round(top)}px`;
    tip.style.left = `${Math.round(left)}px`;

    const arrowLeft = Math.max(
      10,
      Math.min(rect.left + rect.width / 2 - left - 4, tipRect.width - 18),
    );
    arrow.style.left = `${Math.round(arrowLeft)}px`;
  }

  function hideTooltip() {
    clearTimeout(tooltipTimer);
    pendingTipTarget = null;
    if (activeTipTarget && tooltipEl) {
      detachTooltipDescribedBy(activeTipTarget);
    }
    if (tooltipEl) tooltipEl.classList.add("hidden");
    activeTipTarget = null;
  }

  function initTooltips() {
    migrateNativeTitles(document);

    document.addEventListener(
      "pointerenter",
      (e) => {
        const target = e.target.closest
          ? e.target.closest("[data-tooltip]")
          : null;
        if (!target) return;
        if (target === pendingTipTarget || target === activeTipTarget) return;
        clearTimeout(tooltipTimer);
        pendingTipTarget = target;
        const delay = prefersReducedMotion ? 0 : 200;
        tooltipTimer = setTimeout(() => {
          pendingTipTarget = null;
          showTooltip(target);
        }, delay);
      },
      true,
    );

    document.addEventListener(
      "pointerleave",
      (e) => {
        if (e.target === pendingTipTarget) {
          clearTimeout(tooltipTimer);
          pendingTipTarget = null;
        }
        if (
          activeTipTarget &&
          e.target === activeTipTarget &&
          (!e.relatedTarget || !activeTipTarget.contains(e.relatedTarget))
        ) {
          hideTooltip();
        }
      },
      true,
    );

    document.addEventListener(
      "focusin",
      (e) => {
        const target = e.target.closest
          ? e.target.closest("[data-tooltip]")
          : null;
        if (target && target.matches(":focus-visible")) {
          clearTimeout(tooltipTimer);
          pendingTipTarget = null;
          showTooltip(target);
        }
      },
      true,
    );

    document.addEventListener("focusout", hideTooltip, true);
    document.addEventListener("scroll", hideTooltip, {
      capture: true,
      passive: true,
    });
    window.addEventListener("resize", hideTooltip, { passive: true });
    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape") hideTooltip();
    });
  }

  /* -----------------------------------------------------------------------
     3. ARIA / VISUAL STATE MIRRORING, BUSY LOCK & TOAST ENHANCEMENT
     ----------------------------------------------------------------------- */
  let errIdSeq = 0;

  function syncAriaAndToasts() {
    document.querySelectorAll("button").forEach((btn) => {
      const isBusy = btn.getAttribute("aria-busy") === "true";
      if (isBusy) {
        if (!btn.classList.contains("busy")) {
          btn.classList.add("busy");
          btn.setAttribute("data-ui-busy-mirrored", "true");
        }
        if (btn.getAttribute("aria-disabled") !== "true") {
          btn.setAttribute("aria-disabled", "true");
          btn.setAttribute("data-ui-aria-disabled-mirrored", "true");
        }
      } else {
        // Only undo what this layer mirrored, so a busy class or disabled
        // attribute applied elsewhere is never stripped by surprise.
        if (btn.hasAttribute("data-ui-busy-mirrored")) {
          btn.classList.remove("busy");
          btn.removeAttribute("data-ui-busy-mirrored");
        }
        if (
          btn.hasAttribute("data-ui-aria-disabled-mirrored") &&
          !btn.disabled
        ) {
          btn.removeAttribute("aria-disabled");
          btn.removeAttribute("data-ui-aria-disabled-mirrored");
        }
      }
    });

    document.querySelectorAll("input, select, textarea").forEach((field) => {
      const isInvalid = field.getAttribute("aria-invalid") === "true";
      const next = field.nextElementSibling;
      const errId =
        next && next.classList.contains("field-error-msg")
          ? next.id || (next.id = `err-${++errIdSeq}`)
          : null;

      if (isInvalid) {
        if (!field.classList.contains("field-error")) {
          field.classList.add("field-error");
          field.setAttribute("data-ui-invalid-mirrored", "true");
        }
        if (errId) {
          const cur = (field.getAttribute("aria-describedby") || "")
            .split(/\s+/)
            .filter(Boolean);
          if (!cur.includes(errId)) {
            cur.push(errId);
            field.setAttribute("aria-describedby", cur.join(" "));
          }
        }
      } else {
        if (field.hasAttribute("data-ui-invalid-mirrored")) {
          field.classList.remove("field-error");
          field.removeAttribute("data-ui-invalid-mirrored");
        }
        if (errId) {
          const cur = (field.getAttribute("aria-describedby") || "")
            .split(/\s+/)
            .filter((id) => id && id !== errId);
          if (cur.length) {
            field.setAttribute("aria-describedby", cur.join(" "));
          } else {
            field.removeAttribute("aria-describedby");
          }
        }
      }
    });

    const toasts = document.getElementById("toasts");
    if (toasts) {
      toasts
        .querySelectorAll(".toast:not([data-toast-init])")
        .forEach((toast) => {
          toast.setAttribute("data-toast-init", "true");
          const isError = toast.classList.contains("toast-error");
          if (!toast.hasAttribute("role")) {
            toast.setAttribute("role", isError ? "alert" : "status");
          }
          if (!toast.querySelector(".toast-dismiss")) {
            const btn = document.createElement("button");
            btn.type = "button";
            btn.className = "toast-dismiss";
            btn.setAttribute("aria-label", "Dismiss notification");
            btn.textContent = "×";
            btn.addEventListener("click", () => toast.remove());
            toast.appendChild(btn);
          }
        });
    }
  }

  function initBusyGuard() {
    document.addEventListener(
      "click",
      (e) => {
        const busyBtn = e.target.closest
          ? e.target.closest("button.busy, button[aria-busy='true']")
          : null;
        if (busyBtn) {
          e.preventDefault();
          e.stopImmediatePropagation();
        }
      },
      true,
    );
    document.addEventListener(
      "keydown",
      (e) => {
        if (e.key !== "Enter" && e.key !== " ") return;
        const busyBtn = e.target.closest
          ? e.target.closest("button.busy, button[aria-busy='true']")
          : null;
        if (busyBtn) {
          e.preventDefault();
          e.stopImmediatePropagation();
        }
      },
      true,
    );
  }

  /* -----------------------------------------------------------------------
     4. HORIZONTAL OVERFLOW AFFORDANCE HELPER
     ----------------------------------------------------------------------- */
  const observedOverflowEls = new WeakSet();
  const observedOverflowChildren = new WeakSet();
  let overflowResizeObserver = null;

  function updateOverflow(el) {
    const canLeft = el.scrollLeft > 2;
    const canRight = el.scrollLeft + el.clientWidth < el.scrollWidth - 2;
    el.setAttribute("data-overflow-left", String(canLeft));
    el.setAttribute("data-overflow-right", String(canRight));
  }

  function attachOverflowTo(root) {
    if (!root) return;
    const list = [];
    if (root.nodeType === 1 && typeof root.matches === "function") {
      if (root.matches(".table-scroll, .volume-rows")) {
        list.push(root);
      }
    }
    if (typeof root.querySelectorAll === "function") {
      root
        .querySelectorAll(".table-scroll, .volume-rows")
        .forEach((el) => list.push(el));
    }
    // A freshly added node may sit inside an already-observed container.
    // Refresh that container so its overflow cues include the new content.
    if (root.nodeType === 1 && typeof root.closest === "function") {
      const host = root.closest(".table-scroll, .volume-rows");
      if (host && !list.includes(host)) {
        list.push(host);
      }
      // An already-observed host skips the observe step below, so a child
      // that joined after first observation gets observed directly here.
      if (
        host &&
        host !== root &&
        overflowResizeObserver &&
        observedOverflowEls.has(host) &&
        !observedOverflowChildren.has(root)
      ) {
        observedOverflowChildren.add(root);
        overflowResizeObserver.observe(root);
      }
    }

    list.forEach((el) => {
      updateOverflow(el);
      if (observedOverflowEls.has(el)) return;
      observedOverflowEls.add(el);
      el.addEventListener("scroll", () => updateOverflow(el), {
        passive: true,
      });
      if (overflowResizeObserver) {
        overflowResizeObserver.observe(el);
        Array.from(el.children).forEach((child) => {
          overflowResizeObserver.observe(child);
          observedOverflowChildren.add(child);
        });
      }
    });
  }

  function initOverflowIndicators() {
    if (typeof ResizeObserver === "function") {
      overflowResizeObserver = new ResizeObserver((entries) => {
        entries.forEach((entry) => {
          const target =
            entry.target.classList.contains("table-scroll") ||
            entry.target.classList.contains("volume-rows")
              ? entry.target
              : entry.target.closest(".table-scroll, .volume-rows");
          if (target) updateOverflow(target);
        });
      });
    } else {
      window.addEventListener("resize", () => {
        document
          .querySelectorAll(".table-scroll, .volume-rows")
          .forEach(updateOverflow);
      });
    }
    attachOverflowTo(document);
  }

  /* -----------------------------------------------------------------------
     5. MODAL FOCUS TRAP, INERT BACKGROUND & ESCAPE / BACKDROP DISMISSAL
     ----------------------------------------------------------------------- */
  function initModalFocus() {
    // Stack of open overlays with the focus target each one opened from, so
    // stacked modals unwind to the layer beneath instead of a stale opener.
    const modalStack = [];
    let lastOutsideFocus = null;
    let backdropPointerDownTarget = null;

    function getTopVisibleModal() {
      const modals = Array.from(
        document.querySelectorAll(".modal-overlay:not(.hidden):not([hidden])"),
      );
      return modals.length ? modals[modals.length - 1] : null;
    }

    function getFocusable(container) {
      return Array.from(
        container.querySelectorAll(
          "button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), a[href], [contenteditable]:not([contenteditable='false']), [tabindex]:not([tabindex='-1'])",
        ),
      ).filter(
        (el) =>
          !el.closest("[hidden], .hidden") &&
          el.getClientRects().length > 0 &&
          getComputedStyle(el).visibility !== "hidden",
      );
    }

    function setBackgroundInert(isInert) {
      document.querySelectorAll("body > header, body > main").forEach((el) => {
        if (isInert) {
          el.setAttribute("inert", "");
        } else {
          el.removeAttribute("inert");
        }
      });
    }

    function findCancelButton(modal) {
      const explicit = modal.querySelector("[data-modal-cancel]");
      if (explicit) return explicit;
      const secondaries = modal.querySelectorAll("button.secondary");
      if (secondaries.length === 1) return secondaries[0];
      return null;
    }

    // Focus landing outside any overlay is the opener candidate for the next
    // modal. Recorded here because confirmDialog moves focus into the overlay
    // before this layer can observe the open mutation.
    document.addEventListener("focusin", (e) => {
      if (
        e.target.nodeType === 1 &&
        e.target !== document.body &&
        e.target.closest &&
        !e.target.closest(".modal-overlay")
      ) {
        lastOutsideFocus = e.target;
      }
    });

    function captureOpener() {
      const active = document.activeElement;
      if (
        active &&
        active !== document.body &&
        active.closest &&
        !active.closest(".modal-overlay")
      ) {
        return active;
      }
      // Focus already moved inside an overlay (or nowhere): when a modal is
      // beneath, the opener is that layer's first focusable target.
      const lower = modalStack[modalStack.length - 1];
      if (lower && document.contains(lower.modal)) {
        const focusable = getFocusable(lower.modal);
        if (focusable.length) return focusable[0];
      }
      return lastOutsideFocus && document.contains(lastOutsideFocus)
        ? lastOutsideFocus
        : null;
    }

    function restoreFocus(entry) {
      const opener = entry.opener;
      if (
        opener &&
        document.contains(opener) &&
        typeof opener.focus === "function"
      ) {
        opener.focus();
        return;
      }
      // The opener vanished; fall through to the modal beneath, if any.
      const lower = modalStack[modalStack.length - 1];
      if (lower) {
        const focusable = getFocusable(lower.modal);
        if (focusable.length) focusable[0].focus();
      }
    }

    function syncModalStack() {
      const visible = Array.from(
        document.querySelectorAll(".modal-overlay:not(.hidden):not([hidden])"),
      );
      while (modalStack.length) {
        const entry = modalStack[modalStack.length - 1];
        if (document.contains(entry.modal) && visible.includes(entry.modal))
          break;
        modalStack.pop();
        restoreFocus(entry);
      }
      visible.forEach((modal) => {
        if (modalStack.some((e) => e.modal === modal)) return;
        modalStack.push({ modal, opener: captureOpener() });
      });
    }

    function handleModalVisibility() {
      syncModalStack();
      const top = modalStack.length
        ? modalStack[modalStack.length - 1].modal
        : null;
      // Scroll lock rides a class on body so the state is observable and
      // stacked modals share one lock.
      document.body.classList.toggle("modal-open", Boolean(top));
      setBackgroundInert(Boolean(top));
      modalStack.forEach((entry, idx) => {
        if (idx === modalStack.length - 1) {
          entry.modal.removeAttribute("inert");
        } else {
          entry.modal.setAttribute("inert", "");
        }
      });
      if (top) {
        const focusable = getFocusable(top);
        if (focusable.length && !top.contains(document.activeElement)) {
          focusable[0].focus();
        }
      }
    }

    document.addEventListener("pointerdown", (e) => {
      backdropPointerDownTarget = e.target;
    });

    document.addEventListener("pointercancel", () => {
      backdropPointerDownTarget = null;
    });

    document.addEventListener("click", (e) => {
      if (
        e.target.classList &&
        e.target.classList.contains("modal-overlay") &&
        backdropPointerDownTarget === e.target
      ) {
        const cancelBtn = findCancelButton(e.target);
        if (cancelBtn) cancelBtn.click();
      }
      backdropPointerDownTarget = null;
    });

    document.addEventListener("keydown", (e) => {
      const visibleModal = getTopVisibleModal();
      if (!visibleModal) return;

      if (e.key === "Escape") {
        const cancelBtn = findCancelButton(visibleModal);
        if (cancelBtn) cancelBtn.click();
        return;
      }

      if (e.key === "Tab") {
        const focusable = getFocusable(visibleModal);
        if (!focusable.length) return;
        const first = focusable[0];
        const last = focusable[focusable.length - 1];
        if (e.shiftKey && document.activeElement === first) {
          e.preventDefault();
          last.focus();
        } else if (!e.shiftKey && document.activeElement === last) {
          e.preventDefault();
          first.focus();
        }
      }
    });

    const modalObserver = new MutationObserver((mutations) => {
      const touchesModal = (node) =>
        node.nodeType === 1 &&
        typeof node.closest === "function" &&
        (node.classList.contains("modal-overlay") ||
          node.closest(".modal-overlay"));
      const relevant = mutations.some((m) => {
        const nodes = Array.from(m.addedNodes).concat(
          Array.from(m.removedNodes),
        );
        return nodes.some(touchesModal) || (m.target && touchesModal(m.target));
      });
      if (relevant) handleModalVisibility();
    });
    modalObserver.observe(document.body, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ["class", "hidden"],
    });
    handleModalVisibility();
  }

  /* -----------------------------------------------------------------------
     BOOT
     ----------------------------------------------------------------------- */
  document.addEventListener("DOMContentLoaded", () => {
    initNavigation();
    initTooltips();
    initBusyGuard();
    syncAriaAndToasts();
    initOverflowIndicators();
    initModalFocus();

    const domObserver = new MutationObserver((mutations) => {
      mutations.forEach((m) => {
        m.addedNodes.forEach((node) => {
          if (node.nodeType === 1) {
            migrateNativeTitles(node);
            attachOverflowTo(node);
          }
        });
      });
      syncAriaAndToasts();
    });
    domObserver.observe(document.body, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ["aria-busy", "aria-invalid"],
    });
  });
})();
