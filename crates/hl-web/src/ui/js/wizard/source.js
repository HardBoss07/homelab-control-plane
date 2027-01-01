// Source-selection special case: the location control swaps between a
// preset catalog dropdown and a per-type text field, the field label and
// placeholder follow the chosen source type, and build mode stays in sync
// with the source type.

(function () {
  const PRESETS_PATH = "/api/presets";
  const state = window.hlWizardState;
  const SOURCE_META = {
    preset: { label: "Preset name" },
    git: {
      label: "Git repository URL",
      placeholder: "https://github.com/owner/repo.git",
    },
    image: {
      label: "Image reference",
      placeholder: "ghcr.io/example/app:tag",
    },
  };
  // Preset and image sources always build from a vendored image; Git
  // sources default to GHCR and let the operator switch to a local build.
  const BUILD_MODES = { preset: "image", git: "ghcr", image: "image" };
  const FORCED = { preset: true, git: false, image: true };

  let catalog = null;

  async function loadCatalog(hl) {
    if (catalog) return catalog;
    const value = await hl.api(PRESETS_PATH);
    catalog = value.presets || [];
    return catalog;
  }

  // One dropdown option per preset: name, description, and the catalog
  // facts the operator needs before choosing.
  function presetText(preset) {
    const parts = [];
    const services = (preset.services || []).join(", ");
    if (services) parts.push("services: " + services);
    if (preset.default_port) parts.push("port " + preset.default_port);
    const required = (preset.secrets || [])
      .filter((secret) => secret.required)
      .map((secret) => secret.env_key);
    if (required.length) parts.push("secrets: " + required.join(", "));
    if (preset.recommended_exposure)
      parts.push("exposure: " + preset.recommended_exposure);
    const suffix = parts.length ? " (" + parts.join("; ") + ")" : "";
    return preset.name + " - " + preset.description + suffix;
  }

  function textLocation(hl, type, current) {
    const meta = SOURCE_META[type] || SOURCE_META.git;
    const input = hl.el("input");
    input.type = "text";
    // Keep the field label's htmlFor target when the control swaps.
    input.id = window.hlWizardFormFields.fieldId("location");
    input.dataset.name = "location";
    if (meta.placeholder) input.placeholder = meta.placeholder;
    current.replaceWith(input);
  }

  function presetLocation(hl, fields, current) {
    // The catalog fetch is async: a stale response must not clobber a
    // newer source type or a cleared form.
    const node = current;
    loadCatalog(hl)
      .then((presets) => {
        if (!fields.contains(node)) return;
        const select = hl.el("select");
        select.id = window.hlWizardFormFields.fieldId("location");
        select.dataset.name = "location";
        const empty = hl.el("option", "", "Choose a preset");
        empty.value = "";
        empty.disabled = true;
        empty.selected = true;
        select.appendChild(empty);
        for (const preset of presets) {
          const option = hl.el("option", "", presetText(preset));
          option.value = preset.name;
          select.appendChild(option);
        }
        // The backup-hook step offers the selected preset's hook as a
        // one-click fill, so track the selection as it changes.
        const track = () => {
          state.presetName = select.value || null;
        };
        track();
        select.addEventListener("change", track);
        node.replaceWith(select);
      })
      .catch((error) => hl.notifyError(error));
  }

  function applySourceType(hl, fields, label, type) {
    const meta = SOURCE_META[type] || SOURCE_META.git;
    const current = fields.querySelector('[data-name="location"]');
    if (!current) return;
    const requiredMarker = label.querySelector(".req");
    label.textContent = meta.label;
    if (requiredMarker) label.appendChild(requiredMarker);
    const buildMode = fields.querySelector('[data-name="build_mode"]');
    buildMode.value = BUILD_MODES[type] || "ghcr";
    buildMode.disabled = Boolean(FORCED[type]);
    if (type !== "preset") {
      // Only preset sources carry a recommended backup hook, so a
      // non-preset source clears any earlier preset choice.
      state.presetName = null;
      textLocation(hl, type, current);
      return;
    }
    presetLocation(hl, fields, current);
  }

  function attach(hl, fields) {
    const sourceSelect = fields.querySelector('[data-name="source_type"]');
    const buildMode = fields.querySelector('[data-name="build_mode"]');
    if (!sourceSelect || !buildMode) return;
    const label = fields
      .querySelector('[data-name="location"]')
      .closest(".field")
      .querySelector("label");
    sourceSelect.addEventListener("change", () =>
      applySourceType(hl, fields, label, sourceSelect.value),
    );
    applySourceType(hl, fields, label, sourceSelect.value);
  }

  // Synchronous catalog lookup for the backup-hook step. Returns null when
  // no preset was selected or the catalog was never fetched in this page
  // load (resumed session), so the step falls back to the plain text field.
  function presetEntry(name) {
    if (!name || !catalog) return null;
    return catalog.find((preset) => preset.name === name) || null;
  }

  window.hlWizardSource = { attach, presetEntry };
})();
