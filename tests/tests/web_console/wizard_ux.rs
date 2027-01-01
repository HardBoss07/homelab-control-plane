//! Onboarding wizard UX checks: password controls and volume editor.
use std::sync::Arc;

use anyhow::Result;
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use homelab_tests::TestEnv;
use tower::ServiceExt;

use super::common::{ImageDeployer, app, context};

async fn asset(app: &Router, path: &str) -> Result<String> {
    let response = app
        .clone()
        .oneshot(Request::builder().uri(path).body(Body::empty())?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    let body = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
    Ok(String::from_utf8(body.to_vec())?)
}

fn normalize(source: &str) -> String {
    source
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("( ", "(")
        .replace(" )", ")")
        .replace(",)", ")")
}

#[tokio::test]
async fn password_fields_render_show_hide_and_copy_controls() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let html = asset(&app, "/").await?;
    for marker in [
        "href=\"/css/wizard.css\"",
        "src=\"/js/wizard/field-controls.js\"",
        "src=\"/js/wizard/volumes.js\"",
    ] {
        assert!(html.contains(marker), "index.html missing {marker}");
    }

    let controls = normalize(&asset(&app, "/js/wizard/field-controls.js").await?);
    for marker in [
        "const reveal = input.type === \"password\";",
        "input.type = reveal ? \"text\" : \"password\";",
        "toggle.textContent = reveal ? \"Hide\" : \"Show\";",
        "toggle.setAttribute(\"aria-label\", \"Show password\");",
        "copyButton.setAttribute(\"aria-label\", \"Copy password\");",
        "toggle.dataset.role = \"password-toggle\";",
        "copyButton.dataset.role = \"password-copy\";",
        "navigator.clipboard.writeText(input.value)",
        "flash(button, \"Copied\")",
        "Clipboard access was denied",
    ] {
        assert!(
            controls.contains(marker),
            "password controls missing {marker}"
        );
    }

    let special = normalize(&asset(&app, "/js/wizard/special.js").await?);
    for marker in [
        "input.type = spec.masked === false ? \"text\" : \"password\";",
        "window.hlWizardFieldControls.attachPasswordControls(input, hl)",
        "controls.appendChild(generateButton(input, hl))",
        "button.addEventListener(\"click\", () => { input.value = window.hlWizardPassword.generate(); });",
    ] {
        assert!(
            special.contains(marker),
            "scoped-secrets renderer missing {marker}"
        );
    }

    let form = normalize(&asset(&app, "/js/wizard/form.js").await?);
    for marker in [
        "spec.type === \"password\" ? \"password\"",
        "window.hlWizardFieldControls.attachPasswordControls(input, hl)",
    ] {
        assert!(
            form.contains(marker),
            "/js/wizard/form.js password field missing {marker}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn volume_editor_parses_edits_and_serializes_rows() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let fields = asset(&app, "/js/wizard/data-fields.js").await?;
    for marker in [
        "nextcloud /var/www/html var-www-html 33 33",
        "nextcloud_db /var/lib/mysql var-lib-mysql 999 999",
        "33 = www-data (web), 999 = mysql (database), 1000 = regular user",
    ] {
        assert!(fields.contains(marker), "field spec missing {marker}");
    }

    let volumes = normalize(&asset(&app, "/js/wizard/volumes.js").await?);
    for marker in [
        "const COLUMNS = [\"service\", \"container_path\", \"host_subpath\", \"uid\", \"gid\"];",
        "line.split(/\\s+/)",
        "(existing && existing.value) || spec.value || \"\";",
        "const initial = initialText ? parse(initialText) : presetRows(state);",
        "preset.persistent_paths",
        "state.selectedServices || []",
        "function rowIsPopulated(values)",
        "if (values.gid && !values.uid) return \"\";",
        "ordered.join(\" \")",
        ".join(\"\\n\")",
        "function validate(container, hl)",
        "hl.el(\"button\", \"secondary\", \"Add mapping\")",
        "hl.el(\"button\", \"secondary\", \"Remove\")",
        "row.remove();",
        "hidden.dataset.name = spec.name || \"volumes\";",
        "rows.addEventListener(\"input\", () => sync(wrapper));",
        "spec.hint || OWNERSHIP_HINT",
        "window.hlWizardVolumes = {",
        "serialize: serialize,",
        "sync: sync,",
        "validate: validate,",
    ] {
        assert!(volumes.contains(marker), "volume editor missing {marker}");
    }
    assert!(
        !volumes.contains("spec.placeholder ||"),
        "volume editor must not promote placeholder text into rows"
    );
    assert!(
        !volumes.contains("COLUMNS.map((column) => values[column])"),
        "volume editor must not compact positional volume columns"
    );
    let special = normalize(&asset(&app, "/js/wizard/special.js").await?);
    for marker in [
        "function renderVolumeMapping(fields)",
        "window.hlWizardVolumes.render(fields, spec)",
        "\"volume-mapping\": renderVolumeMapping",
    ] {
        assert!(
            special.contains(marker),
            "/js/wizard/special.js missing {marker}"
        );
    }
    let collect = normalize(&asset(&app, "/js/wizard/collect.js").await?);
    for marker in [
        "const VOLUME_SPEC_PARTS = 3;",
        "parts.length !== VOLUME_SPEC_PARTS",
        "window.hlWizardVolumes.sync(fields)",
        "window.hlWizardVolumes.validate(fields, hl)",
        "state.selectedServices = body.services.slice();",
    ] {
        assert!(
            collect.contains(marker),
            "/js/wizard/collect.js missing {marker}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn backup_hook_prefills_selected_preset_hook() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let special = normalize(&asset(&app, "/js/wizard/special.js").await?);
    for marker in [
        "function prefillBackupHook(fields)",
        "if (input && !input.value.trim()) input.value = preset.backup_hook;",
        "prefillBackupHook: prefillBackupHook,",
    ] {
        assert!(
            special.contains(marker),
            "backup-hook prefill missing {marker}"
        );
    }
    let form = normalize(&asset(&app, "/js/wizard/form.js").await?);
    assert!(
        form.contains("window.hlWizardSpecial.prefillBackupHook(fields)"),
        "form must prefill the backup-hook input after rendering fields"
    );
    Ok(())
}

#[test]
fn preset_commit_populates_required_secret_metadata() -> Result<()> {
    use hl_core::{BuildMode, Exposure, SourceType};
    use hl_secrets::VaultIdentity;
    use hl_wizard::{FlowData, WizardSession, commit_session};

    let env = TestEnv::new()?;
    let layout = env.layout();
    std::fs::write(
        layout.manifest_path(),
        super::common::manifest().to_toml_string()?,
    )?;
    std::fs::create_dir_all(layout.presets_dir())?;
    std::fs::write(
        layout.presets_dir().join("nextcloud.toml"),
        r#"name = "nextcloud"
image = "nextcloud"
[[secrets]]
env_key = "MYSQL_PASSWORD"
label = "DB password"
description = "Database password"
required = true
[[secrets]]
env_key = "NEXTCLOUD_ADMIN_PASSWORD"
label = "Admin password"
description = "Admin password"
required = true
"#,
    )?;
    let mut session = WizardSession::start_add_stack("preset-meta", 1);
    let FlowData::AddStack(data) = &mut session.data else {
        return Err(anyhow::anyhow!("expected add-stack session"));
    };
    data.stack_name = Some("nextcloud".to_owned());
    data.source_type = Some(SourceType::Preset);
    data.location = Some("nextcloud".to_owned());
    data.build_mode = Some(BuildMode::Image);
    data.inspected = hl_inspect::find_preset(&layout.presets_dir(), "nextcloud")?
        .map(|preset| preset.to_inspected_source());
    data.selected_services = vec!["nextcloud".to_owned()];
    data.published_port = Some(80);
    data.exposure = Some(Exposure::Tailscale);
    data.subdomain = Some("cloud".to_owned());
    session.next_step = session.steps().len();
    let identity = VaultIdentity::generate();
    commit_session(layout, &identity, &session)?;
    let manifest =
        hl_core::Manifest::from_toml_str(&std::fs::read_to_string(layout.manifest_path())?)?;
    let stack = manifest
        .stacks
        .get("nextcloud")
        .ok_or_else(|| anyhow::anyhow!("committed preset stack missing"))?;
    assert_eq!(
        stack.secrets,
        vec![
            "MYSQL_PASSWORD".to_owned(),
            "NEXTCLOUD_ADMIN_PASSWORD".to_owned()
        ]
    );
    Ok(())
}

#[test]
fn wizard_assets_reflect_commit_warning_reset_and_back_fixes() {
    let form = include_str!("../../../crates/hl-web/src/ui/js/wizard/form.js");
    assert!(
        form.contains("Commit the session to write the vault and manifest."),
        "form copy must describe vault and manifest commit only"
    );
    assert!(
        !form.contains("Commit the session to apply it."),
        "form copy must not claim deployment"
    );
    let session = include_str!("../../../crates/hl-web/src/ui/js/wizard/session.js");
    for marker in [
        "await refreshPending();",
        "Commit completed with ",
        "Vault and manifest committed for session ",
        "if (debug) debug.classList.add(\"hidden\");",
        "if (debugJson) debugJson.textContent = \"\";",
    ] {
        assert!(session.contains(marker), "session.js missing {marker}");
    }
    assert!(
        !session.contains("Session committed.\", true"),
        "commit must not unconditionally report a clean success"
    );
    let step_back = session
        .split("async function stepBack()")
        .nth(1)
        .and_then(|rest| rest.split("async function postStep").next())
        .unwrap_or("");
    let clear_at = step_back.find("clearStepErrors();");
    let request_at = step_back.find("hl.api(");
    assert!(
        matches!((clear_at, request_at), (Some(clear), Some(request)) if clear < request),
        "stepBack must clear stale step errors before sending the request"
    );
}
