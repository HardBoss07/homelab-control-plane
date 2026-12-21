//! Filesystem and Docker discovery used by the wipe planner.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hl_core::{Manifest, PathLayout};

use super::exec::WipeHost;
use super::model::{
    CORE_INGRESS_PROJECT, DockerStack, RUNTIME_STATE_DIR, STATE_SUBDIRS, StackOrigin,
};

/// Discovers manifest stacks, core ingress, and labeled Compose projects.
pub(super) fn discover_stacks(
    layout: &PathLayout,
    manifest: Option<&Manifest>,
    host: &dyn WipeHost,
) -> Vec<DockerStack> {
    let mut stacks: BTreeMap<String, DockerStack> = BTreeMap::new();
    if let Some(manifest) = manifest {
        for name in manifest.stacks.keys() {
            let workdir = layout.runtime_stack_dir(name);
            stacks.insert(
                name.clone(),
                DockerStack {
                    project: name.clone(),
                    origin: StackOrigin::Manifest,
                    files: runtime_compose_files(&workdir),
                    containers: Vec::new(),
                    workdir,
                },
            );
        }
    }

    let ingress_dir = layout.root().join("deploy").join(CORE_INGRESS_PROJECT);
    let ingress_file = ingress_dir.join("compose.yml");
    if ingress_file.is_file() {
        stacks.insert(
            CORE_INGRESS_PROJECT.to_owned(),
            DockerStack {
                project: CORE_INGRESS_PROJECT.to_owned(),
                origin: StackOrigin::CoreIngress,
                files: vec![ingress_file],
                containers: Vec::new(),
                workdir: ingress_dir,
            },
        );
    }

    for managed in host.managed_projects() {
        if managed.project.is_empty() || stacks.contains_key(&managed.project) {
            continue;
        }
        let workdir = managed
            .files
            .first()
            .and_then(|file| file.parent())
            .map_or_else(|| layout.root().to_path_buf(), Path::to_path_buf);
        stacks.insert(
            managed.project.clone(),
            DockerStack {
                project: managed.project,
                origin: StackOrigin::Labeled,
                files: managed.files,
                containers: Vec::new(),
                workdir,
            },
        );
    }
    let mut stacks = stacks.into_values().collect::<Vec<_>>();
    for stack in &mut stacks {
        stack.containers = host.project_containers(&stack.project);
    }
    stacks
}

fn runtime_compose_files(workdir: &Path) -> Vec<PathBuf> {
    [
        workdir.join(hl_core::COMPOSE_STANDALONE_FILE_NAME),
        workdir.join(hl_core::COMPOSE_OVERRIDE_FILE_NAME),
    ]
    .into_iter()
    .filter(|path| path.is_file())
    .collect()
}

/// Returns the state directories that currently exist under the root.
pub(super) fn delete_paths(root: &Path) -> Vec<PathBuf> {
    let candidates = STATE_SUBDIRS
        .iter()
        .map(|name| root.join(name))
        .chain(std::iter::once(PathBuf::from(RUNTIME_STATE_DIR)))
        .collect::<Vec<_>>();
    existing(&candidates)
}

/// Filters a candidate list to paths that currently exist.
pub(super) fn existing(candidates: &[PathBuf]) -> Vec<PathBuf> {
    candidates
        .iter()
        .filter(|path| path.symlink_metadata().is_ok())
        .cloned()
        .collect()
}
