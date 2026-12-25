// Routes panel: readable route table with backend targets, middleware chips,
// and TLS badges, plus a collapsed details element holding the raw compiled
// Traefik JSON for inspection. All dynamic strings use textContent only.

(function () {
  const EMPTY_TEXT = "-";

  window.hlRoutes = function (hl) {
    hl = hl || window.hlCore;
    const output = document.getElementById("routes-output");

    hl.wire("load-routes", loadRoutes);
    hl.registerRefresher("routes", loadRoutes);

    async function loadRoutes() {
      if (!hl.isAuthenticated()) return;
      const seq = hl.beginRequest("routes");
      try {
        const value = await hl.api("/api/routes");
        if (!hl.isCurrentRequest("routes", seq)) return;
        renderRoutes(output, value, hl);
        hl.notify("Routes loaded.", true);
      } catch (error) {
        if (!hl.isCurrentRequest("routes", seq)) return;
        hl.notifyError(error);
      }
    }

    function renderRoutes(box, value, hl) {
      box.replaceChildren();
      const routers = value.routers || {};
      const services = value.services || {};
      const names = Object.keys(routers);
      const summary = hl.el(
        "p",
        "muted",
        "node " +
          nodeDisplay(value) +
          ", " +
          names.length +
          " router(s), " +
          Object.keys(services).length +
          " service(s).",
      );
      box.appendChild(summary);
      if (!names.length) {
        box.appendChild(hl.el("p", "muted", "No routers are compiled yet."));
        return;
      }
      // The route table is the widest element in the panel, so it gets its
      // own horizontal scroll wrapper: at 640px and 375px the table scrolls
      // inside the cell instead of overflowing the bento grid.
      const scrollWrap = hl.el("div", "table-scroll");
      scrollWrap.appendChild(routeTable(routers, services, hl));
      box.appendChild(scrollWrap);
      box.appendChild(rawDetails(hl, value));
    }

    function routeTable(routers, services, hl) {
      const node = hl.el("table", "data-table");
      const head = hl.el("thead");
      const headRow = hl.el("tr");
      for (const column of [
        "router",
        "rule",
        "entry points",
        "service",
        "backend",
        "middlewares",
        "tls",
      ]) {
        headRow.appendChild(hl.el("th", "", column));
      }
      head.appendChild(headRow);
      node.appendChild(head);
      const body = hl.el("tbody");
      for (const name of Object.keys(routers)) {
        body.appendChild(routeRow(name, routers[name], services, hl));
      }
      node.appendChild(body);
      return node;
    }

    function routeRow(name, router, services, hl) {
      const row = hl.el("tr");
      row.appendChild(hl.el("td", "", name));
      row.appendChild(
        hl.el("td", "rule-cell", displayOr(router.rule, EMPTY_TEXT)),
      );
      row.appendChild(
        hl.el("td", "", (router.entryPoints || []).join(", ") || EMPTY_TEXT),
      );
      row.appendChild(hl.el("td", "", displayOr(router.service, EMPTY_TEXT)));
      row.appendChild(
        hl.el("td", "", backendFor(router.service, services) || EMPTY_TEXT),
      );
      row.appendChild(middlewareCell(router.middlewares, hl));
      row.appendChild(tlsCell(router.tls, hl));
      return row;
    }

    function backendFor(name, services) {
      const service = services[name];
      if (!service) return null;
      const balancer = service.loadBalancer;
      const servers = (balancer && balancer.servers) || [];
      return servers.map((server) => server.url).join(", ") || null;
    }

    function middlewareCell(middlewares, hl) {
      const cell = hl.el("td");
      const chips = hl.el("div", "chips");
      const names = middlewares || [];
      if (!names.length) {
        cell.appendChild(hl.el("span", "muted", EMPTY_TEXT));
        return cell;
      }
      for (const name of names) chips.appendChild(hl.el("span", "chip", name));
      cell.appendChild(chips);
      return cell;
    }

    function tlsCell(tls, hl) {
      const cell = hl.el("td");
      cell.appendChild(
        tls
          ? hl.el("span", "badge badge-ok", "tls")
          : hl.el("span", "muted", EMPTY_TEXT),
      );
      return cell;
    }

    function rawDetails(hl, value) {
      const details = hl.el("details", "raw-details");
      details.appendChild(hl.el("summary", "", "Raw compiled Traefik config"));
      details.appendChild(hl.el("pre", "", JSON.stringify(value, null, 2)));
      return details;
    }

    function displayOr(value, fallback) {
      return value === null || value === undefined || value === ""
        ? fallback
        : String(value);
    }

    // The normalized /api/routes contract carries the node as a display string
    // under "node" ("name (root-domain)") plus the bare name under
    // "node_name". Read the display string and fall back to the bare name, so
    // a missing or non-string value can never render as "[object Object]".
    function nodeDisplay(value) {
      const node = value.node;
      if (typeof node === "string" && node !== "") return node;
      const name = value.node_name;
      if (typeof name === "string" && name !== "") return name;
      return EMPTY_TEXT;
    }
  };
})();
