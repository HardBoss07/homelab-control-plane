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

if ! getent group homelab >/dev/null; then
  run groupadd --system homelab
fi
if ! id -u homelab >/dev/null 2>&1; then
  run useradd --system --gid homelab --home-dir "$ROOT" --shell /usr/sbin/nologin homelab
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
run chown -R homelab:homelab "$ROOT"

if [ "$DRY_RUN" -eq 0 ] && command -v systemctl >/dev/null; then
  systemctl daemon-reload
fi

cat <<EOF

Installed homelab-d and hl-cli into $BIN_DIR and $UNIT_DIR/$UNIT_NAME.

Next steps:
  1. Initialize the node and write the manifest, vault, and identity:
       sudo hl-cli init
  2. Seal the identity for the unit (after init writes $ROOT/secrets/identity.key):
       sudo install -d -m 0700 /etc/credstore.encrypted
       sudo systemd-creds encrypt --name=age-identity \\
         $ROOT/secrets/identity.key /etc/credstore.encrypted/homelab-age.cred
  3. Validate the host and the signed webhook path:
       sudo hl-cli doctor --webhook-test
  4. Enable the daemon at boot and start it now:
       sudo systemctl enable --now homelab-d
       sudo systemctl status homelab-d
  5. After the first deploy, run the live verification suite:
       sudo hl-verify-live --json
     Logs and the debrief report are written to $VERIFY_LOG_DIR.
EOF
