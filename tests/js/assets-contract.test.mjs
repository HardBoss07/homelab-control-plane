// Static console asset contracts exercised outside the Rust router smoke tests:
// strict dark theme tokens, sticky header geometry, readable dense controls,
// and the hidden toast box utility.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";

const uiDir = path.resolve(import.meta.dirname, "../../crates/hl-web/src/ui");
const read = (relative) => fs.readFileSync(path.join(uiDir, relative), "utf8");

test("console shell and styles stay strictly dark with sticky header", () => {
  const html = read("index.html");
  const tokens = read("css/tokens.css");
  const styles = read("css/base.css");
  for (const forbidden of ["theme-toggle", "data-theme-choice", "/theme.js"]) {
    assert.equal(html.includes(forbidden), false, `html carries ${forbidden}`);
  }
  assert.ok(tokens.includes("color-scheme: dark;"));
  assert.ok(tokens.includes("--ds-bg-page: #060607;"));
  for (const forbidden of [
    "prefers-color-scheme",
    "data-theme",
    "color-scheme: light",
  ]) {
    assert.equal(
      tokens.includes(forbidden),
      false,
      `tokens carry ${forbidden}`,
    );
  }
  assert.ok(styles.includes("position: sticky;"));
  assert.ok(styles.includes("top: 0;"));
  assert.ok(styles.includes("z-index: var(--ds-z-header);"));
  assert.ok(tokens.includes("--ds-z-header: 30;"));
  assert.ok(styles.includes("@media (min-width: 1800px)"));
  assert.ok(styles.includes("margin-inline: auto;"));
  assert.equal(styles.includes("max-width: 1100px"), false);
  assert.equal(styles.includes(".theme-toggle"), false);
});

test("wide tables, chips, and danger actions stay readable", () => {
  const components = read("css/components.css");
  for (const marker of [
    "min-width: 720px;",
    "white-space: nowrap;",
    "font-size: 13px;",
    "padding: 8px 12px;",
    "min-height: 34px;",
    "flex: 0 0 130px;",
  ]) {
    assert.ok(components.includes(marker), `components missing ${marker}`);
  }
  const tokens = read("css/tokens.css");
  assert.ok(tokens.includes("--ds-danger: #ff8080;"));
  assert.ok(tokens.includes("--ds-on-danger: #0e0e10;"));
  const styles = read("css/base.css");
  assert.ok(styles.includes("color: var(--ds-on-danger);"));
  assert.ok(styles.includes("minmax(0, 1.6fr)"));
});

test("toast markup and styles hide empty containers", () => {
  const html = read("index.html");
  assert.ok(html.includes('id="toasts" class="hidden"'));
  const components = read("css/components.css");
  assert.ok(components.includes("#toasts:empty"));
  const styles = read("css/base.css");
  const hiddenStart = styles.indexOf(".hidden,");
  assert.notEqual(hiddenStart, -1, "base.css is missing .hidden utility");
  const hiddenRule = styles.slice(hiddenStart).split("}")[0];
  assert.ok(hiddenRule.includes("[hidden]"));
  assert.ok(hiddenRule.includes("display: none !important;"));
});
