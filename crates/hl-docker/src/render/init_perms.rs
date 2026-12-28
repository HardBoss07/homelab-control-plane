use std::collections::BTreeMap;

use hl_core::{PathLayout, StackConfig, VolumeMapping, shell_quote};
use serde_json::{Map, Value, json};

use super::yaml::{host_path, merge_depends_on};

/// Adds one `init-perms-<service>` container per service with configured uid/gid
/// and gates the target service on its successful completion.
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
