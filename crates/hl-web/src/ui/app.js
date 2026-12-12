(function () {
  const TOTP_CODE_LENGTH = 6;
  const tokenInput = document.getElementById("token");
  const status = document.getElementById("status");
  let streamController = null;

  const stored = sessionStorage.getItem("hl-token");
  if (stored) tokenInput.value = stored;
  tokenInput.addEventListener("change", () => sessionStorage.setItem("hl-token", tokenInput.value));
  document.getElementById("rollback-code").maxLength = TOTP_CODE_LENGTH;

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
  }
  document.querySelectorAll("nav button").forEach((button) => {
    button.addEventListener("click", () => show(button.dataset.view));
  });

  async function api(path, options) {
    const init = Object.assign({ headers: {} }, options || {});
    init.headers = Object.assign({ "Authorization": "Bearer " + token() }, init.headers);
    if (init.body && !init.headers["Content-Type"]) init.headers["Content-Type"] = "application/json";
    const response = await fetch(path, init);
    const text = await response.text();
    let data;
    try { data = text ? JSON.parse(text) : {}; } catch (error) { data = { raw: text }; }
    if (!response.ok) throw new Error(data.error || response.status + " " + response.statusText);
    return data;
  }

  function print(id, value) {
    document.getElementById(id).textContent = typeof value === "string" ? value : JSON.stringify(value, null, 2);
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
      print("logs-output", data.lines.map(formatLine).join("\n") || "No matching log lines.");
      setStatus("Log snapshot loaded.", true);
    } catch (error) { setStatus(error.message, false); }
  });

  function formatLine(line) {
    return [line.timestamp || "-", line.stack, line.severity, line.message].join(" ");
  }

  document.getElementById("stream-logs").addEventListener("click", async () => {
    if (streamController) streamController.abort();
    const controller = new AbortController();
    streamController = controller;
    try {
      const response = await fetch("/api/logs/stream?" + logQuery().toString(), {
        headers: { "Authorization": "Bearer " + token() },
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
        const events = buffer.split("\n\n");
        buffer = events.pop() || "";
        for (const part of events) {
          const data = part.split("\n")
            .filter((line) => line.startsWith("data:"))
            .map((line) => line.slice(5).replace(/^ /, ""))
            .join("\n");
          if (!data) continue;
          if (output.textContent === "No log lines loaded." || output.textContent === "No matching log lines.") {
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
      const actor = document.getElementById("rollback-actor").value.trim() || "web";
      const code = document.getElementById("rollback-code").value.trim();
      if (!stack) throw new Error("stack is required");
      const data = await api("/api/rollback/" + encodeURIComponent(stack), {
        method: "POST",
        headers: { "X-Homelab-Actor": actor },
        body: JSON.stringify({ code })
      });
      print("rollback-output", data);
      setStatus("Rollback applied.", true);
    } catch (error) { setStatus(error.message, false); }
  });

  if (typeof window.hlWizard === "function") {
    window.hlWizard({ api, print, setStatus, token });
  }
})();
