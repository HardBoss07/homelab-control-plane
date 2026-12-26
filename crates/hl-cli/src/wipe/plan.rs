//! Pure wipe planning: inspect the host and produce a typed deletion plan.

use std::path::{Path, PathBuf};

use hl_core::{Manifest, PROXY_NETWORK, PathLayout, load_manifest};

use super::discovery::{delete_paths, discover_stacks, existing};
use super::error::WipeError;
use super::exec::WipeHost;
use super::model::{
    CONTROL_PLANE_CONTAINERS, DEFAULT_CONFIRMATION_PHRASE, DockerStack, INSTALLED_UNIT,
    NetworkPlan, PRESERVED_BINARIES, PreservedItem, PreservedKind, SEALED_CREDENTIAL,
    SystemdAction, UNIT_DROPIN_DIR, WipeOptions, WipePlan,
};
use super::paths::{validate_delete_target, validate_root};

/// Builds the plan by reading the manifest first, then probing Docker.
pub fn build_plan(
    layout: &PathLayout,
    options: &WipeOptions,
    host: &dyn WipeHost,
) -> Result<WipePlan, WipeError> {
    let root = layout.root().to_path_buf();
    validate_root(&root)?;
    let (manifest, manifest_warning) = match load_manifest(layout) {
        Ok(manifest) => (Some(manifest), None),
        Err(error) => (
            None,
            Some(format!(
                "homelab.toml could not be read ({error}); only labeled Compose projects \
                 under {} are torn down.",
                root.display()
            )),
        ),
    };
    let confirmation_phrase = manifest.as_ref().map_or_else(
        || DEFAULT_CONFIRMATION_PHRASE.to_owned(),
        |manifest| format!("WIPE {}", manifest.node.name),
    );

    let preserved_items = preserved_items(&root);
    let systemd_actions = vec![
        SystemdAction::StopDaemon,
        SystemdAction::DisableDaemon,
        SystemdAction::RemoveUnit(PathBuf::from(INSTALLED_UNIT)),
        SystemdAction::RemoveDropIns(PathBuf::from(UNIT_DROPIN_DIR)),
        SystemdAction::DaemonReload,
    ];

    let credential_files = existing(&[PathBuf::from(SEALED_CREDENTIAL)]);
    let docker_stacks = discover_stacks(layout, manifest.as_ref(), host);
    let paths_to_delete = delete_paths(&root);

    for path in credential_files.iter().chain(paths_to_delete.iter()) {
        validate_delete_target(path, &root)?;
    }
    for path in systemd_actions.iter().filter_map(SystemdAction::path) {
        validate_delete_target(path, &root)?;
    }

    let network = network_plan(host, &docker_stacks);
    let volume_warning = volume_warning(host, &docker_stacks, options.include_volumes);
    let external_warnings = external_warnings(
        manifest.as_ref(),
        &root,
        manifest_warning,
        volume_warning,
        options.delete_cloudflare,
    );

    Ok(WipePlan {
        root,
        confirmation_phrase,
        preserved_items,
        systemd_actions,
        credential_files,
        docker_stacks,
        paths_to_delete,
        network,
        external_warnings,
        include_volumes: options.include_volumes,
    })
}

fn preserved_items(root: &Path) -> Vec<PreservedItem> {
    let mut items = PRESERVED_BINARIES
        .iter()
        .map(|binary| PreservedItem {
            kind: PreservedKind::Binary,
            label: format!("/usr/local/bin/{binary}"),
            path: Some(Path::new("/usr/local/bin").join(binary)),
        })
        .collect::<Vec<_>>();
    items.push(PreservedItem {
        kind: PreservedKind::UserGroup,
        label: format!("system user and group '{}'", hl_core::HOMELAB_USER),
        path: None,
    });
    let deploy = root.join("deploy");
    items.push(PreservedItem {
        kind: PreservedKind::DeployDir,
        label: format!("{} (read by hl-cli init)", deploy.display()),
        path: Some(deploy),
    });
    items
}

fn network_plan(host: &dyn WipeHost, stacks: &[DockerStack]) -> NetworkPlan {
    let attachments = host
        .network_attachments(PROXY_NETWORK)
        .into_iter()
        .filter(|name| !CONTROL_PLANE_CONTAINERS.contains(&name.as_str()))
        .filter(|name| !is_tracked_container(name, stacks))
        .collect::<Vec<_>>();
    let (remove, reason) = if attachments.is_empty() {
        (
            true,
            "no non-control-plane containers are attached".to_owned(),
        )
    } else {
        (
            false,
            format!(
                "kept because these containers are attached: {}",
                attachments.join(", ")
            ),
        )
    };
    NetworkPlan {
        name: PROXY_NETWORK.to_owned(),
        attachments,
        remove,
        reason,
    }
}

/// Returns true when a container name belongs to one of the tracked projects.
fn is_tracked_container(name: &str, stacks: &[DockerStack]) -> bool {
    let name = name.trim_start_matches('/');
    stacks.iter().any(|stack| {
        stack
            .containers
            .iter()
            .any(|container| container.trim_start_matches('/') == name)
    })
}

fn volume_warning(
    host: &dyn WipeHost,
    stacks: &[DockerStack],
    include_volumes: bool,
) -> Option<String> {
    let volumes = stacks
        .iter()
        .flat_map(|stack| host.project_volumes(&stack.project))
        .collect::<Vec<_>>();
    if include_volumes {
        return Some(
            "Docker volumes for tracked projects will be removed because --include-volumes \
             was passed."
                .to_owned(),
        );
    }
    if volumes.is_empty() {
        return Some(
            "Docker volumes are preserved. Pass --include-volumes to delete the volumes of \
             tracked projects."
                .to_owned(),
        );
    }
    Some(format!(
        "Docker volumes are preserved: {}. Pass --include-volumes to delete them.",
        volumes.join(", ")
    ))
}

fn external_warnings(
    manifest: Option<&Manifest>,
    root: &Path,
    manifest_warning: Option<String>,
    volume_warning: Option<String>,
    delete_cloudflare: bool,
) -> Vec<String> {
    let mut warnings = Vec::new();
    if let Some(warning) = manifest_warning {
        warnings.push(warning);
    }
    if delete_cloudflare {
        warnings.push(
            "Cloudflare Tunnel, DNS CNAME records pointing to the tunnel, and 'homelab-' Access \
             applications will be deleted using the vault credentials before local secrets."
                .to_owned(),
        );
    } else {
        warnings.push(
            "Cloudflare Tunnel, DNS CNAME records, and 'homelab-' Access applications are NOT \
             deleted; choose the Cloudflare cleanup option or remove them in the Cloudflare \
             dashboard or API."
                .to_owned(),
        );
    }
    match manifest.and_then(|manifest| manifest.backup.as_ref()) {
        Some(backup) => warnings.push(format!(
            "The Restic repository referenced by vault key '{}' is NOT deleted. If it lives \
             outside {} (for example /mnt/backups/restic), remove it manually.",
            backup.repository_key,
            root.display()
        )),
        None => warnings.push(format!(
            "Any Restic repository stored outside {} (for example /mnt/backups/restic) is \
             NOT deleted.",
            root.display()
        )),
    }
    if let Some(warning) = volume_warning {
        warnings.push(warning);
    }
    warnings
}
