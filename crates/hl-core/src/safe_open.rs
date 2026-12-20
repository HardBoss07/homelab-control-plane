//! Read-only file opens that refuse symlink following.

use std::fs::File;
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// `O_NOFOLLOW` open flag for the verified target.
///
/// Verified in this environment against the local Linux headers:
/// `/usr/include/x86_64-linux-gnu/asm/fcntl.h` includes
/// `/usr/include/asm-generic/fcntl.h`, which defines `O_NOFOLLOW` as
/// `00400000` (`0o400000`). That value is verified only for Linux x86_64;
/// other architectures define different values (for example aarch64 and arm
/// use `0o100000`, while powerpc and powerpc64 use a different bit), so
/// unverified targets fail to compile instead of silently passing a wrong
/// value.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const O_NOFOLLOW: i32 = 0o400000;

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
compile_error!("safe_open supports Linux x86_64 only; verify O_NOFOLLOW for this target first");

/// Opens `path` read-only with `O_NOFOLLOW` set.
///
/// When the final path component is a symlink the open fails with `ELOOP`
/// instead of silently following the link target. Log readers use this to
/// refuse symlinked `*.log` files planted in the daemon-owned runtime log
/// directory, which would otherwise be read with daemon privileges. The raw
/// `io::Result` matches `File::open` so callers branch on `ErrorKind` the
/// same way, including a `NotFound` miss treated as an empty log.
pub fn open_no_follow(path: &Path) -> io::Result<File> {
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_NOFOLLOW)
        .open(path)
}
