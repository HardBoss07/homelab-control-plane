use std::collections::BTreeMap;

use hl_core::{PathLayout, StackConfig, VolumeMapping, shell_quote};
use serde_json::{Map, Value, json};

use super::yaml::{host_path, merge_depends_on};

/// Adds one `init-perms-<service>` container per service with configured uid/gid
/// and gates the target service on its successful completion. Each generated
/// script guards the recursive `chown -R` behind a top-level `stat` ownership
/// check so an already-correct mount is skipped on later startups.
pub fn add_init_services(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
    alpine_image: &str,
    services: &mut Map<String, Value>,
) {
    let mut grouped: BTreeMap<&str, Vec<&VolumeMapping>> = BTreeMap::new();
    for volume in &stack.volumes {
        grouped
            .entry(volume.container_service.as_str())
            .or_default()
            .push(volume);
    }

    for (service, volumes) in grouped {
        let owned = volumes
            .into_iter()
            .filter(|volume| volume.uid.is_some() || volume.gid.is_some())
            .collect::<Vec<_>>();
        if owned.is_empty() {
            continue;
        }
        let Some(uid) = owned.iter().find_map(|volume| volume.uid) else {
            continue;
        };
        let gid = owned.iter().find_map(|volume| volume.gid);
        let owner = match gid {
            Some(gid) => format!("{uid}:{gid}"),
            None => uid.to_string(),
        };
        let quoted_paths: Vec<String> = owned
            .iter()
            .map(|volume| shell_quote(&volume.container_path))
            .collect();
        let binds = owned
            .iter()
            .map(|volume| {
                let host = layout
                    .stack_data_dir(stack_name)
                    .join(volume.host_subpath.trim());
                json!(format!("{}:{}", host_path(&host), volume.container_path))
            })
            .collect::<Vec<_>>();
        let init_name = format!("init-perms-{service}");
        let stat_format = if gid.is_some() { "%u:%g" } else { "%u" };
        let script = render_init_script(&owner, stat_format, &quoted_paths);

        services.insert(
            init_name.clone(),
            json!({
                "image": alpine_image,
                "restart": "no",
                "user": "0:0",
                "volumes": binds,
                "entrypoint": ["sh", "-c", script],
            }),
        );

        if let Some(Value::Object(target)) = services.get_mut(service) {
            merge_depends_on(target, &init_name, "service_completed_successfully");
        }
    }
}

/// Renders the guarded init script for one service. Each mount is probed with
/// a top-level `stat` ownership test and the recursive `chown -R` only runs
/// for a mount whose current owner does not already match the expected numeric
/// uid and gid. The top-level mount entry acts as the sentinel for the whole
/// bind, so a correct mount skips the recursive walk on every later startup.
fn render_init_script(owner: &str, stat_format: &str, paths: &[String]) -> String {
    let mut script = String::from("set -e\n");
    for path in paths {
        script.push_str(&format!(
            "if [ \"$(stat -c '{stat_format}' {path})\" != '{owner}' ]; then chown -R {owner} {path}; fi\n"
        ));
    }
    script
}
