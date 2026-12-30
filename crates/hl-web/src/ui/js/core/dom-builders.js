// Shared console core, DOM builders: the element factory, display text
// formatter, data table builder, and pretty JSON printer. Loaded right
// after core/api.js and before core/dom.js, which consumes these builders
// for toasts, banners, and the confirmation dialog.

(function () {
  const JSON_INDENT_SPACES = 2;

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  // Renders a value for table cells and fallback text fields.
  function displayText(value) {
    if (value === null || value === undefined) return "-";
    if (typeof value === "boolean") return value ? "yes" : "no";
    return String(value);
  }

  // Returns the string form of a value or the given fallback when nullish.
  function displayOr(value, fallback) {
    return value === null || value === undefined ? fallback : String(value);
  }

  function table(columns, rows) {
    const node = el("table", "data-table");
    const head = el("thead");
    const headRow = el("tr");
    for (const column of columns) headRow.appendChild(el("th", "", column));
    head.appendChild(headRow);
    node.appendChild(head);
    const body = el("tbody");
    for (const row of rows) {
      const cells = el("tr");
      for (const cell of row)
        cells.appendChild(el("td", "", displayText(cell)));
      body.appendChild(cells);
    }
    node.appendChild(body);
    return node;
  }

  function print(id, value) {
    document.getElementById(id).textContent =
      typeof value === "string"
        ? value
        : JSON.stringify(value, null, JSON_INDENT_SPACES);
  }

  window.hlCore.el = el;
  window.hlCore.displayText = displayText;
  window.hlCore.displayOr = displayOr;
  window.hlCore.table = table;
  window.hlCore.print = print;
})();
