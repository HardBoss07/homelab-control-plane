//! Static environment defaults and Docker healthchecks for built-in presets.

use crate::presets::Preset;

impl Preset {
    /// Returns env defaults that do not depend on route hostnames.
    #[must_use]
    pub fn static_env(&self, service: &str) -> Vec<(&'static str, &'static str)> {
        let companion = self
            .volumes
            .iter()
            .any(|volume| volume.service.as_deref() == Some(service));
        match (self.name.as_str(), companion) {
            ("nextcloud", false) => vec![
                ("MYSQL_HOST", "nextcloud_db"),
                ("MYSQL_DATABASE", "nextcloud"),
                ("MYSQL_USER", "nextcloud"),
                ("NEXTCLOUD_ADMIN_USER", "admin"),
            ],
            ("immich", false) => vec![
                ("DB_HOSTNAME", "database"),
                ("DB_USERNAME", "immich"),
                ("DB_DATABASE_NAME", "immich"),
                ("REDIS_HOSTNAME", "redis"),
            ],
            ("nextcloud", true) if service == "nextcloud_db" => {
                vec![("MYSQL_DATABASE", "nextcloud"), ("MYSQL_USER", "nextcloud")]
            }
            ("immich", true) if service == "database" => {
                vec![("POSTGRES_USER", "immich"), ("POSTGRES_DB", "immich")]
            }
            _ => Vec::new(),
        }
    }

    /// Returns the shell command and start period for one service healthcheck.
    #[must_use]
    pub fn healthcheck(&self, service: &str) -> Option<(&'static str, &'static str)> {
        let primary = self.service_name();
        if service == primary {
            return match self.name.as_str() {
                // status.php answers 200 even before the instance is installed,
                // so only report healthy once the JSON says installed:true.
                // The 120s start period absorbs the first-boot install window.
                "nextcloud" => Some((
                    r#"curl -fsS http://127.0.0.1/status.php | grep -q '"installed":true' || exit 1"#,
                    "120s",
                )),
                "jellyfin" => Some((
                    "curl -fsS http://127.0.0.1:8096/health >/dev/null || exit 1",
                    "60s",
                )),
                "vaultwarden" => Some((
                    "curl -fsS http://127.0.0.1/alive >/dev/null || exit 1",
                    "60s",
                )),
                // Official portainer/portainer-ce images do not include /bin/sh or curl.
                "portainer" => None,
                "immich" => Some((
                    "curl -fsS http://127.0.0.1:2283/api/server/ping >/dev/null || exit 1",
                    "120s",
                )),
                "forgejo" => Some((
                    "curl -fsS http://127.0.0.1:3000/api/healthz >/dev/null || exit 1",
                    "60s",
                )),
                _ => None,
            };
        }
        match (self.name.as_str(), service) {
            ("nextcloud", "nextcloud_db") => {
                Some(("healthcheck.sh --connect --innodb_initialized", "60s"))
            }
            ("immich", "database") => Some(("pg_isready -U immich -d immich", "60s")),
            ("immich", "redis") => Some(("redis-cli ping", "30s")),
            _ => None,
        }
    }
}
