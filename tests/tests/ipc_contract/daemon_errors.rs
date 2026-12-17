//! Daemon error mapping into structured IPC failures.

use std::path::PathBuf;

use anyhow::{Result, bail};
use hl_ipc::{IpcFailure, StorageError};
use homelab_d::DaemonError;

#[test]
fn unknown_stack_maps_to_missing_stack() {
    assert_eq!(
        IpcFailure::from(DaemonError::UnknownStack("web_app".to_owned())),
        IpcFailure::MissingStack {
            stack: "web_app".to_owned(),
        }
    );
}

#[test]
fn missing_secret_key_maps_to_missing_credentials() {
    let key = "stacks.web_app.api_key";
    let error = DaemonError::Secrets(hl_secrets::SecretsError::MissingKey(key.to_owned()));
    assert_eq!(
        IpcFailure::from(error),
        IpcFailure::MissingCredentials {
            context: key.to_owned(),
        }
    );
}

#[test]
fn io_and_storage_io_errors_map_to_io_failure() -> Result<()> {
    let path = PathBuf::from("/srv/homelab/runtime/state.json");
    let direct = DaemonError::Io {
        path: path.clone(),
        source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied"),
    };
    match IpcFailure::from(direct) {
        IpcFailure::Io {
            path: got_path,
            detail,
        } => {
            assert_eq!(got_path, path);
            assert!(detail.contains("denied"));
        }
        other => bail!("expected io failure, got {other:?}"),
    }

    let storage = DaemonError::Storage(StorageError::Io {
        path: path.clone(),
        source: std::io::Error::other("disk full"),
    });
    match IpcFailure::from(storage) {
        IpcFailure::Io {
            path: got_path,
            detail,
        } => {
            assert_eq!(got_path, path);
            assert!(detail.contains("disk full"));
        }
        other => bail!("expected io failure from storage, got {other:?}"),
    }
    Ok(())
}

#[test]
fn json_and_storage_encode_errors_map_to_protocol_failure() -> Result<()> {
    let json_error = serde_json::from_str::<u32>("not-json")
        .err()
        .ok_or_else(|| anyhow::anyhow!("expected JSON parse error"))?;
    match IpcFailure::from(DaemonError::Json(json_error)) {
        IpcFailure::Protocol { detail } => assert!(!detail.is_empty()),
        other => bail!("expected protocol failure, got {other:?}"),
    }

    let encode_error = serde_json::from_str::<u32>("{")
        .err()
        .ok_or_else(|| anyhow::anyhow!("expected JSON parse error"))?;
    match IpcFailure::from(DaemonError::Storage(StorageError::Encode(encode_error))) {
        IpcFailure::Protocol { detail } => assert!(!detail.is_empty()),
        other => bail!("expected protocol failure from storage, got {other:?}"),
    }
    Ok(())
}

#[test]
fn operational_errors_map_to_operation_failure() -> Result<()> {
    let cases = [
        (DaemonError::Git("git failed".to_owned()), "git failed"),
        (DaemonError::Ipc("ipc failed".to_owned()), "ipc failed"),
        (DaemonError::Task("task failed".to_owned()), "task failed"),
        (
            DaemonError::Secrets(hl_secrets::SecretsError::Decryption(
                "bad passphrase".to_owned(),
            )),
            "bad passphrase",
        ),
        (
            DaemonError::Core(hl_core::CoreError::Validation(
                "invalid manifest".to_owned(),
            )),
            "invalid manifest",
        ),
        (
            DaemonError::InvalidSignature,
            "invalid GitHub webhook signature",
        ),
    ];

    for (error, needle) in cases {
        match IpcFailure::from(error) {
            IpcFailure::Operation { detail } => {
                assert!(detail.contains(needle), "detail was {detail}");
            }
            other => bail!("expected operation failure, got {other:?}"),
        }
    }
    Ok(())
}

#[test]
fn storage_core_and_core_io_errors_map_to_io_failure() -> Result<()> {
    let path = PathBuf::from("/srv/homelab/homelab.toml");
    let cases = [
        (
            DaemonError::Core(hl_core::CoreError::Io {
                path: path.clone(),
                source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied"),
            }),
            "denied",
        ),
        (
            DaemonError::Storage(StorageError::Core(hl_core::CoreError::Io {
                path: path.clone(),
                source: std::io::Error::other("disk full"),
            })),
            "disk full",
        ),
    ];

    for (error, needle) in cases {
        match IpcFailure::from(error) {
            IpcFailure::Io {
                path: got_path,
                detail,
            } => {
                assert_eq!(got_path, path);
                assert!(detail.contains(needle), "detail was {detail}");
            }
            other => bail!("expected io failure, got {other:?}"),
        }
    }
    Ok(())
}

#[test]
fn toml_parse_and_serialize_errors_map_to_protocol_failure() -> Result<()> {
    let parse = hl_core::Manifest::from_toml_str("node = [")
        .err()
        .ok_or_else(|| anyhow::anyhow!("expected TOML parse error"))?;
    let storage_parse = hl_core::Manifest::from_toml_str("node = [")
        .err()
        .ok_or_else(|| anyhow::anyhow!("expected TOML parse error"))?;
    let cases = [
        DaemonError::Core(parse),
        DaemonError::Storage(StorageError::Core(storage_parse)),
    ];
    for error in cases {
        match IpcFailure::from(error) {
            IpcFailure::Protocol { detail } => assert!(!detail.is_empty()),
            other => bail!("expected protocol failure, got {other:?}"),
        }
    }

    let serialize = toml::to_string(&std::collections::BTreeMap::from([(1_u32, "value")]))
        .err()
        .ok_or_else(|| anyhow::anyhow!("expected TOML serialize error"))?;
    match IpcFailure::from(DaemonError::Core(hl_core::CoreError::TomlSerialize(
        serialize,
    ))) {
        IpcFailure::Protocol { detail } => assert!(!detail.is_empty()),
        other => bail!("expected protocol failure from serialize, got {other:?}"),
    }
    Ok(())
}

#[test]
fn docker_ingress_and_backup_errors_map_to_operation_failure() -> Result<()> {
    let cases = [
        (
            DaemonError::Docker(hl_docker::DockerError::InvalidStack(
                "missing image".to_owned(),
            )),
            "missing image",
        ),
        (
            DaemonError::Ingress(hl_ingress::IngressError::InvalidRoute {
                stack: "web_app".to_owned(),
                reason: "empty domain".to_owned(),
            }),
            "empty domain",
        ),
        (
            DaemonError::Backup(hl_backup::BackupError::PreHookFailed("web_app".to_owned())),
            "web_app",
        ),
    ];

    for (error, needle) in cases {
        match IpcFailure::from(error) {
            IpcFailure::Operation { detail } => {
                assert!(detail.contains(needle), "detail was {detail}");
            }
            other => bail!("expected operation failure, got {other:?}"),
        }
    }
    Ok(())
}
