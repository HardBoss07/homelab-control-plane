use std::collections::BTreeMap;

use hl_core::{PathLayout, StackConfig, VolumeMapping};
use serde_json::{Map, Value, json};

use super::yaml::host_path;

/// Adds one `init-perms-<service>` container per service with configured uid/gid
/// and gates the target service on its successful completion.
pub fn add_init_services(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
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
        let paths = owned
            .iter()
            .map(|volume| shell_quote(&volume.container_path))
            .collect::<Vec<_>>()
            .join(" ");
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
        let script = format!("chown -R {owner} {paths}");

        services.insert(
            init_name.clone(),
            json!({
                "image": "alpine:latest",
                "restart": "no",
                "user": "0:0",
                "volumes": binds,
                "entrypoint": ["sh", "-c", script],
            }),
        );

        if let Some(Value::Object(target)) = services.get_mut(service) {
            let depends = target.entry("depends_on").or_insert_with(|| json!({}));
            let mut merged = match std::mem::take(depends) {
                Value::Object(map) => map,
                Value::Array(items) => items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|dep| (dep.to_owned(), json!({ "condition": "service_started" })))
                    .collect(),
                _ => Map::new(),
            };
            merged.insert(
                init_name,
                json!({ "condition": "service_completed_successfully" }),
            );
            *depends = Value::Object(merged);
        }
    }
}

fn shell_quote(value: &str) -> String {
    let safe = !value.is_empty()
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "/._-".contains(character));
    if safe {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}
