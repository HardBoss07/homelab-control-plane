use std::fs;

use crate::VolumeMapping;
use crate::error::{CoreError, CoreResult};

use super::PathLayout;

impl PathLayout {
    /// Creates host volume directories for a stack and applies Unix ownership when configured.
    pub fn ensure_stack_volume_dirs(
        &self,
        stack_name: &str,
        volumes: &[VolumeMapping],
    ) -> CoreResult<()> {
        for volume in volumes {
            let dir = self
                .stack_data_dir(stack_name)
                .join(volume.host_subpath.trim());
            fs::create_dir_all(&dir).map_err(|source| CoreError::Io {
                path: dir.clone(),
                source,
            })?;
            #[cfg(unix)]
            if volume.uid.is_some() || volume.gid.is_some() {
                if let Err(source) = std::os::unix::fs::chown(&dir, volume.uid, volume.gid) {
                    // Unprivileged daemon/CLI runs defer ownership to the init-perms container.
                    if source.kind() != std::io::ErrorKind::PermissionDenied {
                        return Err(CoreError::Io { path: dir, source });
                    }
                }
            }
        }
        Ok(())
    }
}
