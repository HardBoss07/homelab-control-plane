#!/usr/bin/env bash
# Bare-host restore drill: import an HLRECOV2 bundle into an empty target root,
# verify secret modes, and run the signed readiness checks.
set -euo pipefail

BUNDLE=""
TARGET="/srv/homelab"
PASSPHRASE_FILE=""
IDENTITY_FILE=""
TOTP_FILE=""
TOTP=""
HEALTH_ADDR="127.0.0.1:8443"
WEBHOOK_ADDR="172.17.0.1:8787"
INTERNAL_ADDR="${HOMELAB_WEB_INTERNAL_ADDR:-172.17.0.1:8443}"
FORCE=0
START_DAEMON=0
HL_CLI="${HL_CLI:-hl-cli}"
DAEMON_BINARY="/usr/local/bin/homelab-d"
TOTP_TMP=""
DAEMON_PID=""

usage() {
  cat <<'EOF'
Usage: scripts/restore-drill.sh --bundle FILE --passphrase-file FILE \
         --identity-file FILE (--totp CODE | --totp-file FILE) [options]

Options:
  --bundle FILE          Encrypted HLRECOV2 recovery bundle
  --target DIR           Empty restore target (default: /srv/homelab)
  --passphrase-file FILE File that holds the bundle passphrase
  --identity-file FILE   File that holds the AGE-SECRET-KEY-1... identity
  --totp CODE            Current 6-digit TOTP code
  --totp-file FILE       File that holds the current TOTP code
  --health-addr ADDR     homelab-d readiness endpoint (default: 127.0.0.1:8443)
  --webhook-addr ADDR    Webhook listener address (default: 172.17.0.1:8787)
  --internal-addr ADDR   Internal console listener address (default: 172.17.0.1:8443)
  --start-daemon         Start homelab-d on the target for a self-contained drill
  --force                Allow a non-empty target without deleting its contents
  -h, --help             Show this help
EOF
}

die() {
  echo "restore-drill: $*" >&2
  exit 1
}

need_value() {
  [ "$#" -ge 2 ] || die "$1 needs a value"
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --bundle)
      need_value "$@"
      BUNDLE="$2"
      shift 2
      ;;
    --target)
      need_value "$@"
      TARGET="$2"
      shift 2
      ;;
    --passphrase-file)
      need_value "$@"
      PASSPHRASE_FILE="$2"
      shift 2
      ;;
    --identity-file)
      need_value "$@"
      IDENTITY_FILE="$2"
      shift 2
      ;;
    --totp)
      need_value "$@"
      TOTP="$2"
      shift 2
      ;;
    --totp-file)
      need_value "$@"
      TOTP_FILE="$2"
      shift 2
      ;;
    --health-addr)
      need_value "$@"
      HEALTH_ADDR="$2"
      shift 2
      ;;
    --webhook-addr)
      need_value "$@"
      WEBHOOK_ADDR="$2"
      shift 2
      ;;
    --internal-addr)
      need_value "$@"
      INTERNAL_ADDR="$2"
      shift 2
      ;;
    --force)
      FORCE=1
      shift
      ;;
    --start-daemon)
      START_DAEMON=1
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

[ -n "$BUNDLE" ] || die "--bundle is required"
[ -f "$BUNDLE" ] || die "bundle not found: $BUNDLE"
[ -n "$PASSPHRASE_FILE" ] || die "--passphrase-file is required"
[ -f "$PASSPHRASE_FILE" ] || die "passphrase file not found: $PASSPHRASE_FILE"
[ -n "$IDENTITY_FILE" ] || die "--identity-file is required"
[ -f "$IDENTITY_FILE" ] || die "identity file not found: $IDENTITY_FILE"
if [ -n "$TOTP_FILE" ] && [ -n "$TOTP" ]; then
  die "use --totp or --totp-file, not both"
fi
if [ -n "$TOTP_FILE" ]; then
  [ -f "$TOTP_FILE" ] || die "TOTP file not found: $TOTP_FILE"
elif [ -n "$TOTP" ]; then
  TOTP_TMP="$(mktemp)"
  printf '%s\n' "$TOTP" >"$TOTP_TMP"
  chmod 0600 "$TOTP_TMP"
  TOTP_FILE="$TOTP_TMP"
else
  die "--totp or --totp-file is required"
fi

cleanup() {
  if [ -n "$DAEMON_PID" ]; then
    kill "$DAEMON_PID" 2>/dev/null || true
    wait "$DAEMON_PID" 2>/dev/null || true
  fi
  if [ -n "$TOTP_TMP" ]; then
    rm -f "$TOTP_TMP"
  fi
}
trap cleanup EXIT

command -v "$HL_CLI" >/dev/null 2>&1 || die "hl-cli not found: $HL_CLI"
[ -f "$DAEMON_BINARY" ] || die "daemon binary missing: $DAEMON_BINARY"

if [ -e "$TARGET" ] && [ -n "$(ls -A "$TARGET" 2>/dev/null)" ]; then
  [ "$FORCE" -eq 1 ] || die "target $TARGET is not empty; pass --force to reuse it"
fi
if [ ! -d "$TARGET" ]; then
  install -d -m 0755 "$TARGET"
fi

echo "restore-drill: restoring $BUNDLE into $TARGET"
"$HL_CLI" --root "$TARGET" restore-bundle \
  --bundle "$BUNDLE" \
  --passphrase-file "$PASSPHRASE_FILE" \
  --totp-file "$TOTP_FILE" \
  --identity-file "$IDENTITY_FILE"

check_mode() {
  local path="$1" expected="$2" actual
  [ -e "$path" ] || die "missing restored path: $path"
  actual="$(stat -c '%a' "$path")"
  [ "$actual" = "$expected" ] ||
    die "$path has mode $actual, expected $expected"
  echo "restore-drill: $path mode $actual"
}

check_mode "$TARGET/secrets" 700
check_mode "$TARGET/secrets/identity.key" 600
check_mode "$TARGET/secrets/vault.age" 600
check_mode "$TARGET/secrets/totp.age" 600
[ -f "$TARGET/config/homelab.toml" ] || die "missing restored manifest: $TARGET/config/homelab.toml"

if [ "$START_DAEMON" -eq 1 ]; then
  echo "restore-drill: starting $DAEMON_BINARY on $TARGET"
  HOMELAB_ROOT="$TARGET" \
    HOMELAB_WEB_ADDR="$HEALTH_ADDR" \
    HOMELAB_WEB_INTERNAL_ADDR="$INTERNAL_ADDR" \
    HOMELAB_D_WEBHOOK_ADDR="$WEBHOOK_ADDR" \
    HOMELAB_D_SOCKET="$TARGET/runtime/homelab-d.sock" \
    RUST_LOG=warn \
    "$DAEMON_BINARY" &
  DAEMON_PID=$!
  health_host="${HEALTH_ADDR%:*}"
  health_port="${HEALTH_ADDR##*:}"
  ready=0
  for _ in $(seq 1 30); do
    if (exec 3<>"/dev/tcp/$health_host/$health_port") 2>/dev/null; then
      ready=1
      break
    fi
    kill -0 "$DAEMON_PID" 2>/dev/null || die "daemon exited before becoming ready on $HEALTH_ADDR"
    sleep 1
  done
  [ "$ready" -eq 1 ] || die "daemon did not become ready on $HEALTH_ADDR within 30 seconds"
fi

"$HL_CLI" --root "$TARGET" doctor \
  --health-addr "$HEALTH_ADDR" \
  --webhook-addr "$WEBHOOK_ADDR" \
  --internal-addr "$INTERNAL_ADDR" \
  --webhook-test

echo "restore-drill: PASS"
