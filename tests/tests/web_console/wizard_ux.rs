//! Onboarding wizard UX checks: inline password Show/Hide and Copy controls
//! plus the structured volume mapping editor parsing and serialization.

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
    source.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[tokio::test]
async fn password_fields_render_show_hide_and_copy_controls() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let html = asset(&app, "/").await?;
    for marker in [
        "href=\"/styles-wizard.css\"",
        "src=\"/wizard-field-controls.js\"",
        "src=\"/wizard-volumes.js\"",
    ] {
        assert!(html.contains(marker), "index.html missing {marker}");
    }

    let controls = normalize(&asset(&app, "/wizard-field-controls.js").await?);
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

    let special = normalize(&asset(&app, "/wizard-special.js").await?);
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

    let form = normalize(&asset(&app, "/wizard-form.js").await?);
    for marker in [
        "spec.type === \"password\" ? \"password\"",
        "window.hlWizardFieldControls.attachPasswordControls(input, hl)",
    ] {
        assert!(
            form.contains(marker),
            "wizard-form password field missing {marker}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn volume_editor_parses_edits_and_serializes_rows() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let fields = asset(&app, "/wizard-data-fields.js").await?;
    for marker in [
        "nextcloud /var/www/html var-www-html 33 33",
        "nextcloud_db /var/lib/mysql var-lib-mysql 999 999",
        "33 = www-data (web), 999 = mysql (database), 1000 = regular user",
    ] {
        assert!(fields.contains(marker), "field spec missing {marker}");
    }

    let volumes = normalize(&asset(&app, "/wizard-volumes.js").await?);
    for marker in [
        "const COLUMNS = [\"service\", \"container_path\", \"host_subpath\", \"uid\", \"gid\"];",
        "line.split(/\\s+/)",
        "(existing && existing.value) ||",
        "spec.placeholder ||",
        "const initial = parse(initialText);",
        "state.selectedServices || []",
        "COLUMNS.map((column) => values[column])",
        ".filter(Boolean)",
        ".join(\" \")",
        ".join(\"\\n\")",
        "hl.el(\"button\", \"secondary\", \"Add mapping\")",
        "hl.el(\"button\", \"secondary\", \"Remove\")",
        "row.remove();",
        "hidden.dataset.name = spec.name || \"volumes\";",
        "rows.addEventListener(\"input\", () => sync(wrapper));",
        "spec.hint || OWNERSHIP_HINT",
        "window.hlWizardVolumes = {",
        "serialize: serialize,",
        "sync: sync,",
    ] {
        assert!(volumes.contains(marker), "volume editor missing {marker}");
    }

    let special = normalize(&asset(&app, "/wizard-special.js").await?);
    for marker in [
        "function renderVolumeMapping(fields)",
        "window.hlWizardVolumes.render(fields, spec)",
        "\"volume-mapping\": renderVolumeMapping",
    ] {
        assert!(special.contains(marker), "wizard-special missing {marker}");
    }

    let collect = normalize(&asset(&app, "/wizard-collect.js").await?);
    for marker in [
        "const VOLUME_SPEC_PARTS = 3;",
        "parts.length !== VOLUME_SPEC_PARTS",
        "window.hlWizardVolumes.sync(fields)",
        "state.selectedServices = body.services.slice();",
    ] {
        assert!(collect.contains(marker), "wizard-collect missing {marker}");
    }
    Ok(())
}
