#!/usr/bin/env bash
# Install the homelab control plane host prerequisites, binaries, and unit file.
# Idempotent: re-running repairs ownership, modes, and installed files.
set -euo pipefail

ROOT="/srv/homelab"
BIN_DIR="/usr/local/bin"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SOURCE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
UNIT_DIR="/etc/systemd/system"
UNIT_NAME="homelab-d.service"
VERIFY_LOG_DIR="/var/log/homelab-verify"
DRY_RUN=0

usage() {
  cat <<'EOF'
Usage: scripts/install.sh [options]

Options:
  --root DIR          Control plane root (default: /srv/homelab)
  --bin-dir DIR       Binary install directory (default: /usr/local/bin)
  --source-dir DIR    Release or repository directory holding the binaries
  --dry-run           Print every action without changing the host
  -h, --help          Show this help
EOF
}

die() {
  echo "install: $*" >&2
  exit 1
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --root)
      [ "$#" -ge 2 ] || die "--root needs a value"
      ROOT="$2"
      shift 2
      ;;
    --bin-dir)
      [ "$#" -ge 2 ] || die "--bin-dir needs a value"
      BIN_DIR="$2"
      shift 2
      ;;
    --source-dir)
      [ "$#" -ge 2 ] || die "--source-dir needs a value"
      SOURCE_DIR="$2"
      shift 2
      ;;
    --dry-run)
      DRY_RUN=1
      shift
      ;;
    -h | --help)
      usage
      exit 0
      ;;
    *)
      die "unknown argument: $1"
      ;;
  esac
done

# Strip trailing slashes so "$ROOT/dir" joins and the find -path match below
# stay exact. The filesystem root "/" is preserved.
while [ "$ROOT" != "/" ] && [ "${ROOT%/}" != "$ROOT" ]; do
  ROOT="${ROOT%/}"
done
[ -n "$ROOT" ] || ROOT="/"

run() {
  if [ "$DRY_RUN" -eq 1 ]; then
    printf '+ %s\n' "$*"
  else
    "$@"
  fi
}

if [ "$DRY_RUN" -eq 0 ] && [ "$(id -u)" -ne 0 ]; then
  die "run as root (sudo $0)"
fi

BINARIES="homelab-d hl-cli hl-tui hl-log hl-mcp"
for binary in $BINARIES; do
  [ -f "$SOURCE_DIR/$binary" ] || [ -f "$SOURCE_DIR/target/release/$binary" ] ||
    die "missing $binary under $SOURCE_DIR or $SOURCE_DIR/target/release"
done
[ -f "$SOURCE_DIR/deploy/$UNIT_NAME" ] || die "missing deploy/$UNIT_NAME under $SOURCE_DIR"
[ -f "$SOURCE_DIR/scripts/verify-live.sh" ] || die "missing scripts/verify-live.sh under $SOURCE_DIR"
[ -f "$SOURCE_DIR/scripts/verify-live-report.py" ] || die "missing scripts/verify-live-report.py under $SOURCE_DIR"

# Fresh-install UID/GID allocation. Explicitly avoid common container IDs
# (33 www-data, 999 mysql/redis, 1000/1001 regular users) and every occupied
# passwd/group ID in the 950..989 range. Existing accounts are never mutated.
allocate_id() {
  local candidate
  for candidate in $(seq 950 989); do
    if getent passwd "$candidate" >/dev/null; then
      continue
    fi
    if getent group "$candidate" >/dev/null; then
      continue
    fi
    printf '%s\n' "$candidate"
    return 0
  done
  die "no free UID/GID in 950..989 for the homelab service account"
}

# Allocate one shared numeric ID on fresh installs so the homelab UID and GID
# match instead of consuming two sequential candidates. When only the group or
# only the user already exists, reuse its numeric ID for the missing half when
# that ID is still free.
HOMELAB_ID=""
HOMELAB_GID=""
HOMELAB_UID=""
if getent group homelab >/dev/null; then
  HOMELAB_GID="$(getent group homelab | cut -d: -f3)"
fi
if id -u homelab >/dev/null 2>&1; then
  HOMELAB_UID="$(id -u homelab)"
fi
if [ -z "$HOMELAB_GID" ] && [ -z "$HOMELAB_UID" ]; then
  HOMELAB_ID="$(allocate_id)"
  HOMELAB_GID="$HOMELAB_ID"
  HOMELAB_UID="$HOMELAB_ID"
elif [ -z "$HOMELAB_GID" ]; then
  if getent group "$HOMELAB_UID" >/dev/null; then
    HOMELAB_ID="$(allocate_id)"
    HOMELAB_GID="$HOMELAB_ID"
  else
    HOMELAB_GID="$HOMELAB_UID"
  fi
elif [ -z "$HOMELAB_UID" ]; then
  if getent passwd "$HOMELAB_GID" >/dev/null; then
    HOMELAB_ID="$(allocate_id)"
    HOMELAB_UID="$HOMELAB_ID"
  else
    HOMELAB_UID="$HOMELAB_GID"
  fi
fi
if ! getent group homelab >/dev/null; then
  run groupadd --system --gid "$HOMELAB_GID" homelab
fi
if ! id -u homelab >/dev/null 2>&1; then
  run useradd --system --uid "$HOMELAB_UID" --gid homelab --home-dir "$ROOT" \
    --shell /usr/sbin/nologin homelab
fi
if getent group docker >/dev/null; then
  run usermod -aG docker homelab
fi

run install -d -m 0755 "$BIN_DIR"
for binary in $BINARIES; do
  source_path="$SOURCE_DIR/$binary"
  [ -f "$source_path" ] || source_path="$SOURCE_DIR/target/release/$binary"
  run install -m 0755 "$source_path" "$BIN_DIR/$binary"
done

run install -m 0644 "$SOURCE_DIR/deploy/$UNIT_NAME" "$UNIT_DIR/$UNIT_NAME"
run install -m 0755 "$SOURCE_DIR/scripts/verify-live.sh" "$BIN_DIR/hl-verify-live"
run install -m 0755 "$SOURCE_DIR/scripts/verify-live-report.py" "$BIN_DIR/hl-verify-live-report.py"
run install -d -m 0750 "$VERIFY_LOG_DIR"

run install -d -m 0755 -o homelab -g homelab "$ROOT" "$ROOT/deploy"
run cp -R "$SOURCE_DIR/deploy/." "$ROOT/deploy/"
run chown -R homelab:homelab "$ROOT/deploy"
for dir in \
  config config/presets sources runtime runtime/transactions runtime/traefik \
  runtime/cloudflared runtime/stacks data data/core-ingress/letsencrypt logs; do
  run install -d -m 0755 -o homelab -g homelab "$ROOT/$dir"
done
for dir in secrets secrets/cloudflared staging; do
  run install -d -m 0700 -o homelab -g homelab "$ROOT/$dir"
done

# Pre-create the Traefik ACME challenge file so the first unprivileged
# hl-cli apply never hits a root-owned legacy copy (ensure_acme_file
# repairs it later). Skipped when the file or a symlink already exists so
# re-runs never touch live ACME state.
ACME_FILE="${ROOT%/}/data/core-ingress/letsencrypt/acme.json"
DATA_DIR="${ROOT%/}/data"
# Repair ownership under the root without touching an existing ACME file or
# live app data. Only data/core-ingress/letsencrypt may be traversed under
# data/ so re-runs never overwrite app container ownership.
run find "$ROOT" \
  -path "$ACME_FILE" -prune -o \
  \( \
    -path "$DATA_DIR/*" \
    ! -path "$DATA_DIR/core-ingress" \
    ! -path "$DATA_DIR/core-ingress/letsencrypt" \
    ! -path "$DATA_DIR/core-ingress/letsencrypt/*" \
  \) -prune -o \
  -exec chown -h homelab:homelab {} +
if [ ! -e "$ACME_FILE" ] && [ ! -L "$ACME_FILE" ]; then
  run install -m 0600 -o homelab -g homelab /dev/null "$ACME_FILE"
fi

if [ "$DRY_RUN" -eq 0 ] && command -v systemctl >/dev/null; then
  systemctl daemon-reload
fi

cat <<EOF

Installed the control plane binaries (homelab-d, hl-cli, hl-tui, hl-log,
hl-mcp), the homelab-d unit, and the live verification tools into $BIN_DIR
and $UNIT_DIR/$UNIT_NAME.

Next steps:
  1. Initialize the node and write the manifest, vault, and identity:
       sudo hl-cli init
     The init flow checks ufw when it is active and offers to add the three
     rules the node needs. Apply them manually if the check was skipped:
       sudo ufw allow in on tailscale0 to any port 8443 proto tcp
       sudo ufw allow from 172.16.0.0/12 to 172.17.0.1 port 8787 proto tcp
       sudo ufw allow from 172.16.0.0/12 to 172.17.0.1 port 8443 proto tcp
  2. The init flow seals the identity itself: hl-cli init runs systemd-creds
     encrypt into the encrypted credential store, so no manual sealing step
     is needed.
  3. Validate the host and the signed webhook path:
       sudo hl-cli doctor --webhook-test
  4. Enable the daemon at boot and start it now:
       sudo systemctl enable --now homelab-d
       sudo systemctl status homelab-d
  5. After the first deploy, run the live verification suite:
       sudo hl-verify-live --json
     Logs and the debrief report are written to $VERIFY_LOG_DIR.
  6. To remove the node again, run:
       sudo hl-cli wipe
     It deletes every stack, the vault, and the data directories. Type the
     confirmation phrase it prints (WIPE <node name>) to proceed.
EOF
