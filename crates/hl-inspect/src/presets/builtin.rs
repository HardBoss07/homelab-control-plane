//! Built-in preset catalog.

use hl_core::Exposure;

use crate::pinning::ImageTrack;

use super::{Preset, PresetEnvTemplate, PresetVolume};

mod env;
mod secrets;

/// Returns the built-in preset catalog.
#[must_use]
pub fn builtin_presets() -> Vec<Preset> {
    vec![
        Preset {
            name: "nextcloud".into(),
            description: Some("Self-hosted file sync and collaboration platform".into()),
            image: "nextcloud".into(),
            image_track: Some(ImageTrack::any()),
            service: None,
            ports: vec![80],
            volumes: vec![
                volume("data", "/var/www/html", 33, 33),
                service_volume(
                    "nextcloud_db",
                    "db",
                    "/var/lib/mysql",
                    Some("mariadb"),
                    Some(ImageTrack::major(11)),
                    999,
                    999,
                ),
            ],
            env_templates: nextcloud_env_templates(),
            backup_hook: Some(
                "MYSQL_PWD=\"$MYSQL_PASSWORD\" mariadb-dump -u nextcloud nextcloud".into(),
            ),
            recommended_exposure: Some(Exposure::Public),
            secrets: secrets::nextcloud_secrets(),
        },
        Preset {
            name: "jellyfin".into(),
            description: Some("Media server for movies, shows, and music".into()),
            image: "jellyfin/jellyfin".into(),
            image_track: Some(ImageTrack::any()),
            service: None,
            ports: vec![8096],
            volumes: vec![
                volume("config", "/config", 1000, 1000),
                volume("cache", "/cache", 1000, 1000),
            ],
            env_templates: Vec::new(),
            backup_hook: None,
            recommended_exposure: Some(Exposure::Tailscale),
            secrets: secrets::jellyfin_secrets(),
        },
        Preset {
            name: "vaultwarden".into(),
            description: Some("Lightweight Bitwarden-compatible password vault".into()),
            image: "vaultwarden/server".into(),
            image_track: Some(ImageTrack::any()),
            service: None,
            ports: vec![80],
            volumes: vec![volume("data", "/data", 0, 0)],
            env_templates: vec![env_template("DOMAIN", "https://{host}")],
            backup_hook: None,
            recommended_exposure: Some(Exposure::Public),
            secrets: secrets::vaultwarden_secrets(),
        },
        Preset {
            name: "portainer".into(),
            description: Some("Container management interface".into()),
            image: "portainer/portainer-ce".into(),
            image_track: Some(ImageTrack::any()),
            service: None,
            ports: vec![9443],
            volumes: vec![volume("data", "/data", 0, 0)],
            env_templates: Vec::new(),
            backup_hook: None,
            recommended_exposure: Some(Exposure::Tailscale),
            secrets: secrets::portainer_secrets(),
        },
        Preset {
            name: "immich".into(),
            description: Some("Photo and video backup platform".into()),
            image: "ghcr.io/immich-app/immich-server".into(),
            image_track: Some(ImageTrack::any()),
            service: None,
            ports: vec![2283],
            volumes: vec![
                volume("data", "/data", 1000, 1000),
                service_volume(
                    "database",
                    "postgres",
                    "/var/lib/postgresql/data",
                    Some("postgres"),
                    Some(ImageTrack::major(16).with_variant("alpine")),
                    999,
                    999,
                ),
                service_volume(
                    "redis",
                    "redis",
                    "/data",
                    Some("redis"),
                    Some(ImageTrack::major(7).with_variant("alpine")),
                    999,
                    999,
                ),
            ],
            env_templates: Vec::new(),
            backup_hook: Some("PGPASSWORD=\"$POSTGRES_PASSWORD\" pg_dump -U immich immich".into()),
            recommended_exposure: Some(Exposure::Tailscale),
            secrets: secrets::immich_secrets(),
        },
        Preset {
            name: "forgejo".into(),
            description: Some("Lightweight self-hosted Git service".into()),
            image: "codeberg.org/forgejo/forgejo".into(),
            image_track: Some(ImageTrack::any()),
            service: None,
            ports: vec![3000],
            volumes: vec![volume("data", "/data", 1000, 1000)],
            env_templates: forgejo_env_templates(),
            backup_hook: None,
            recommended_exposure: Some(Exposure::Tailscale),
            secrets: secrets::forgejo_secrets(),
        },
    ]
}

fn forgejo_env_templates() -> Vec<PresetEnvTemplate> {
    vec![
        env_template("FORGEJO__server__ROOT_URL", "https://{host}"),
        env_template("FORGEJO__server__DOMAIN", "{host}"),
    ]
}

fn nextcloud_env_templates() -> Vec<PresetEnvTemplate> {
    vec![
        env_template("NEXTCLOUD_TRUSTED_DOMAINS", "{hosts}"),
        env_template("OVERWRITEPROTOCOL", "https"),
        env_template("OVERWRITECLIURL", "https://{host}"),
        env_template("TRUSTED_PROXIES", "{proxy_cidr}"),
    ]
}

fn env_template(key: &str, template: &str) -> PresetEnvTemplate {
    PresetEnvTemplate {
        key: key.into(),
        template: template.into(),
        service: None,
    }
}

fn volume(host_subpath: &str, container_path: &str, uid: u32, gid: u32) -> PresetVolume {
    PresetVolume {
        host_subpath: host_subpath.into(),
        container_path: container_path.into(),
        service: None,
        image: None,
        image_track: None,
        uid: Some(uid),
        gid: Some(gid),
    }
}

fn service_volume(
    service: &str,
    host_subpath: &str,
    container_path: &str,
    image: Option<&str>,
    image_track: Option<ImageTrack>,
    uid: u32,
    gid: u32,
) -> PresetVolume {
    PresetVolume {
        service: Some(service.into()),
        image: image.map(str::to_owned),
        image_track,
        ..volume(host_subpath, container_path, uid, gid)
    }
}
