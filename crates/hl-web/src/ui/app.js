(function () {
  const TOTP_CODE_LENGTH = 6;
  const DEFAULT_ACTOR = "web";
  const TOKEN_STORAGE_KEY = "hl-token";
  const HEADER_AUTHORIZATION = "Authorization";
  const HEADER_CONTENT_TYPE = "Content-Type";
  const HEADER_ACTOR = "X-Homelab-Actor";
  const BEARER_PREFIX = "Bearer ";
  const JSON_CONTENT_TYPE = "application/json";
  const VIEW_STATUS = "status";
  const EMPTY_FIELD_FALLBACK = "-";
  const LOGS_INITIAL_TEXT = "No log lines loaded.";
  const LOGS_EMPTY_TEXT = "No matching log lines.";
  const JOURNAL_EMPTY_TEXT = "No matching journal events.";
  const SSE_DATA_PREFIX = "data:";
  const SSE_EVENT_SEPARATOR = "\n\n";
  const JSON_INDENT_SPACES = 2;

  const tokenInput = document.getElementById("token");
  const status = document.getElementById("status");
  let streamController = null;

  const stored = sessionStorage.getItem(TOKEN_STORAGE_KEY);
  if (stored) tokenInput.value = stored;
  tokenInput.addEventListener("change", () => sessionStorage.setItem(TOKEN_STORAGE_KEY, tokenInput.value));
  document.getElementById("rollback-code").maxLength = TOTP_CODE_LENGTH;
  document.getElementById("restore-code").maxLength = TOTP_CODE_LENGTH;

  function token() { return tokenInput.value.trim(); }
  function setStatus(text, ok) {
    status.textContent = text;
    status.className = ok ? "ok" : "error";
  }
  function show(view) {
    for (const section of document.querySelectorAll("main > section")) {
      section.classList.toggle("hidden", section.id !== "view-" + view);
    }
    for (const button of document.querySelectorAll("nav button")) {
      button.classList.toggle("active", button.dataset.view === view);
    }
    if (view === VIEW_STATUS && token()) {
      refreshStatus();
    }
  }
  document.querySelectorAll("nav button").forEach((button) => {
    button.addEventListener("click", () => show(button.dataset.view));
  });

  async function api(path, options) {
    const init = Object.assign({ headers: {} }, options || {});
    init.headers = Object.assign({ [HEADER_AUTHORIZATION]: BEARER_PREFIX + token() }, init.headers);
    if (init.body && !init.headers[HEADER_CONTENT_TYPE]) {
      init.headers[HEADER_CONTENT_TYPE] = JSON_CONTENT_TYPE;
    }
    const response = await fetch(path, init);
    const text = await response.text();
    let data;
    try { data = text ? JSON.parse(text) : {}; } catch (error) { data = { raw: text }; }
    if (!response.ok) throw new Error(data.error || response.status + " " + response.statusText);
    return data;
  }

  function print(id, value) {
    document.getElementById(id).textContent = typeof value === "string"
      ? value
      : JSON.stringify(value, null, JSON_INDENT_SPACES);
  }

  document.getElementById("load-routes").addEventListener("click", async () => {
    try {
      const data = await api("/api/routes");
      print("routes-output", data);
      setStatus("Routes loaded.", true);
    } catch (error) { setStatus(error.message, false); }
  });

  function logQuery() {
    const params = new URLSearchParams();
    const stack = document.getElementById("log-stack").value.trim();
    if (stack) params.set("stack", stack);
    const container = document.getElementById("log-container").value.trim();
    if (container) params.set("container", container);
    params.set("level", document.getElementById("log-level").value);
    const pattern = document.getElementById("log-pattern").value.trim();
    if (pattern) {
      params.set("pattern", pattern);
      params.set("mode", document.getElementById("log-mode").value);
    }
    for (const name of ["since", "until"]) {
      const value = document.getElementById("log-" + name).value.trim();
      if (value) params.set(name, value);
    }
    return params;
  }

  document.getElementById("load-logs").addEventListener("click", async () => {
    try {
      const data = await api("/api/logs?" + logQuery().toString());
      print("logs-output", data.lines.map(formatLine).join("\n") || LOGS_EMPTY_TEXT);
      setStatus("Log snapshot loaded.", true);
    } catch (error) { setStatus(error.message, false); }
  });

  function formatLine(line) {
    return [line.timestamp || EMPTY_FIELD_FALLBACK, line.stack, line.severity, line.message].join(" ");
  }

  document.getElementById("stream-logs").addEventListener("click", async () => {
    if (streamController) streamController.abort();
    const controller = new AbortController();
    streamController = controller;
    try {
      const response = await fetch("/api/logs/stream?" + logQuery().toString(), {
        headers: { [HEADER_AUTHORIZATION]: BEARER_PREFIX + token() },
        signal: controller.signal
      });
      if (!response.ok) throw new Error(response.status + " " + response.statusText);
      const output = document.getElementById("logs-output");
      const reader = response.body.getReader();
      const decoder = new TextDecoder();
      let buffer = "";
      while (true) {
        const chunk = await reader.read();
        if (chunk.done) break;
        buffer += decoder.decode(chunk.value, { stream: true });
        const events = buffer.split(SSE_EVENT_SEPARATOR);
        buffer = events.pop() || "";
        for (const part of events) {
          const data = part.split("\n")
            .filter((line) => line.startsWith(SSE_DATA_PREFIX))
            .map((line) => line.slice(SSE_DATA_PREFIX.length).replace(/^ /, ""))
            .join("\n");
          if (!data) continue;
          if (output.textContent === LOGS_INITIAL_TEXT || output.textContent === LOGS_EMPTY_TEXT) {
            output.textContent = data;
          } else {
            output.textContent += "\n" + data;
          }
          setStatus("Log stream connected.", true);
        }
        output.scrollTop = output.scrollHeight;
      }
      setStatus("Log stream ended.", true);
    } catch (error) {
      if (error.name !== "AbortError") setStatus(error.message, false);
    }
  });

  document.getElementById("stop-logs").addEventListener("click", () => {
    if (streamController) streamController.abort();
    streamController = null;
    setStatus("Log stream stopped.", true);
  });

  document.getElementById("do-rollback").addEventListener("click", async () => {
    try {
      const stack = document.getElementById("rollback-stack").value.trim();
      const actor = document.getElementById("rollback-actor").value.trim() || DEFAULT_ACTOR;
      const code = document.getElementById("rollback-code").value.trim();
      if (!stack) throw new Error("stack is required");
      const data = await api("/api/rollback/" + encodeURIComponent(stack), {
        method: "POST",
        headers: { [HEADER_ACTOR]: actor },
        body: JSON.stringify({ code })
      });
      print("rollback-output", data);
      setStatus("Rollback applied.", true);
    } catch (error) { setStatus(error.message, false); }
  });

  function populateSnapshots(snapshots) {
    const select = document.getElementById("restore-snapshot");
    select.replaceChildren();
    const latestOption = document.createElement("option");
    latestOption.value = "";
    latestOption.textContent = "latest";
    select.appendChild(latestOption);
    for (const snap of snapshots) {
      const id = snap.id || snap.short_id || "";
      const labelId = snap.short_id || snap.id || EMPTY_FIELD_FALLBACK;
      const option = document.createElement("option");
      option.value = id;
      option.textContent = snap.time ? labelId + " (" + snap.time + ")" : labelId;
      select.appendChild(option);
    }
  }

  document.getElementById("load-snapshots").addEventListener("click", async () => {
    try {
      const stack = document.getElementById("restore-stack").value.trim();
      if (!stack) throw new Error("stack is required");
      const data = await api("/api/snapshots/" + encodeURIComponent(stack));
      const snapshots = Array.isArray(data.snapshots) ? data.snapshots : [];
      populateSnapshots(snapshots);
      print("restore-output", data);
      setStatus("Snapshots loaded.", true);
    } catch (error) { setStatus(error.message, false); }
  });

  document.getElementById("do-restore").addEventListener("click", async () => {
    try {
      const stack = document.getElementById("restore-stack").value.trim();
      if (!stack) throw new Error("stack is required");
      const actor = document.getElementById("restore-actor").value.trim() || DEFAULT_ACTOR;
      const code = document.getElementById("restore-code").value.trim();
      const snapshot = document.getElementById("restore-snapshot").value.trim();
      const body = snapshot ? { code, snapshot } : { code };
      const data = await api("/api/restore/" + encodeURIComponent(stack), {
        method: "POST",
        headers: { [HEADER_ACTOR]: actor },
        body: JSON.stringify(body)
      });
      print("restore-output", data);
      setStatus("Restore applied.", true);
    } catch (error) { setStatus(error.message, false); }
  });

  function journalQuery() {
    const params = new URLSearchParams();
    const stack = document.getElementById("journal-stack").value.trim();
    if (stack) params.set("stack", stack);
    const kind = document.getElementById("journal-kind").value.trim();
    if (kind) params.set("kind", kind);
    const pattern = document.getElementById("journal-pattern").value.trim();
    if (pattern) {
      params.set("pattern", pattern);
      params.set("mode", document.getElementById("journal-mode").value);
    }
    for (const name of ["since", "until"]) {
      const value = document.getElementById("journal-" + name).value.trim();
      if (value) params.set(name, value);
    }
    return params;
  }

  function formatEvent(event) {
    return [
      event.timestamp,
      event.kind,
      event.stack || EMPTY_FIELD_FALLBACK,
      event.actor || EMPTY_FIELD_FALLBACK,
      event.detail
    ].join(" ");
  }

  document.getElementById("load-journal").addEventListener("click", async () => {
    try {
      const data = await api("/api/journal?" + journalQuery().toString());
      const events = Array.isArray(data.events) ? data.events : [];
      print("journal-output", events.map(formatEvent).join("\n") || JOURNAL_EMPTY_TEXT);
      setStatus("Journal loaded.", true);
    } catch (error) { setStatus(error.message, false); }
  });

  function displayValue(value, fallback) {
    return value === null || value === undefined ? fallback : String(value);
  }

  function formatStatus(maintenance, osUpdates) {
    return [
      "Maintenance",
      "  last_reconcile: " + displayValue(maintenance.last_reconcile, "never"),
      "  last_backup: " + displayValue(maintenance.last_backup, "never"),
      "  last_verify: " + displayValue(maintenance.last_verify, "never"),
      "  verified_snapshots: " + displayValue(maintenance.verified_snapshots, "0"),
      "",
      "Host OS updates",
      "  reboot_required: " + displayValue(osUpdates.reboot_required, "false"),
      "  pending_updates: " + displayValue(osUpdates.pending_updates, "unknown"),
      "  security_updates: " + displayValue(osUpdates.security_updates, "unknown")
    ].join("\n");
  }

  async function refreshStatus() {
    try {
      const [maintenance, osUpdates] = await Promise.all([
        api("/api/status"),
        api("/api/os-updates")
      ]);
      print("status-output", formatStatus(maintenance, osUpdates));
      setStatus("Status loaded.", true);
    } catch (error) { setStatus(error.message, false); }
  }

  document.getElementById("load-status").addEventListener("click", refreshStatus);

  if (typeof window.hlWizard === "function") {
    window.hlWizard({ api, print, setStatus, token });
  }
})();
