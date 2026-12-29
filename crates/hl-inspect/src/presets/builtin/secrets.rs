//! Secret specifications for built-in vendored presets.

use crate::presets::PresetSecretSpec;

pub(super) fn nextcloud_secrets() -> Vec<PresetSecretSpec> {
    vec![
        secret(
            "MYSQL_ROOT_PASSWORD",
            "MariaDB root password",
            "Root password for the bundled MariaDB database container.",
            true,
            true,
            &[],
        ),
        secret(
            "MYSQL_PASSWORD",
            "Nextcloud database password",
            "Password for the Nextcloud database user in the bundled MariaDB container.",
            true,
            true,
            &[],
        ),
        secret(
            "NEXTCLOUD_ADMIN_PASSWORD",
            "Nextcloud admin password",
            "Initial password for the Nextcloud administrator account.",
            true,
            true,
            &[],
        ),
        setting(
            "NEXTCLOUD_ADMIN_USER",
            "Nextcloud admin user",
            "Initial user name for the Nextcloud administrator account.",
            true,
            "admin",
        ),
    ]
}

pub(super) fn jellyfin_secrets() -> Vec<PresetSecretSpec> {
    Vec::new()
}

pub(super) fn vaultwarden_secrets() -> Vec<PresetSecretSpec> {
    vec![
        secret(
            "ADMIN_TOKEN",
            "Vaultwarden admin token",
            "Secret token that unlocks the /admin page; leave unset to disable the admin panel.",
            false,
            true,
            &[],
        ),
        secret(
            "SMTP_PASSWORD",
            "SMTP password",
            "Password for the outbound mail relay used for account emails.",
            false,
            false,
            &[],
        ),
    ]
}

pub(super) fn portainer_secrets() -> Vec<PresetSecretSpec> {
    Vec::new()
}

pub(super) fn immich_secrets() -> Vec<PresetSecretSpec> {
    vec![
        secret(
            "DB_PASSWORD",
            "Immich database password",
            "Password for the PostgreSQL user used by Immich.",
            true,
            true,
            &["POSTGRES_PASSWORD"],
        ),
        secret(
            "JWT_SECRET",
            "Immich JWT secret",
            "Secret used to sign Immich access tokens.",
            true,
            true,
            &[],
        ),
    ]
}

pub(super) fn forgejo_secrets() -> Vec<PresetSecretSpec> {
    vec![
        secret(
            "FORGEJO__security__SECRET_KEY",
            "Forgejo secret key",
            "Fixed application secret key required by Forgejo for signing sessions and CSRF tokens.",
            true,
            true,
            &[],
        ),
        secret(
            "FORGEJO__security__INTERNAL_TOKEN",
            "Forgejo internal token",
            "Fixed internal API token required by Forgejo for inter-service authentication.",
            true,
            true,
            &[],
        ),
    ]
}

fn secret(
    env_key: &str,
    label: &str,
    description: &str,
    required: bool,
    generatable: bool,
    alias_env_keys: &[&str],
) -> PresetSecretSpec {
    PresetSecretSpec {
        env_key: env_key.to_owned(),
        label: label.to_owned(),
        description: description.to_owned(),
        required,
        generatable,
        alias_env_keys: alias_env_keys.iter().map(|key| (*key).to_owned()).collect(),
        default_value: None,
        masked: true,
    }
}

fn setting(
    env_key: &str,
    label: &str,
    description: &str,
    required: bool,
    default_value: &str,
) -> PresetSecretSpec {
    PresetSecretSpec {
        env_key: env_key.to_owned(),
        label: label.to_owned(),
        description: description.to_owned(),
        required,
        generatable: false,
        alias_env_keys: Vec::new(),
        default_value: Some(default_value.to_owned()),
        masked: false,
    }
}
