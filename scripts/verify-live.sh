#!/usr/bin/env bash
# Live end-to-end verification for a deployed homelab control plane.
# Reads only the public manifest and file metadata. Never reads or logs
# vault.age, identity.key, totp.age, or materialized .env contents.
set -euo pipefail

ROOT="${HOMELAB_ROOT:-/srv/homelab}"
MANIFEST="$ROOT/config/homelab.toml"
ENV_DIR="${HOMELAB_RUNTIME_ENV_DIR:-/run/homelab-d/env}"
HL_CLI="${HOMELAB_HL_CLI:-hl-cli}"
HTTP_TIMEOUT="${HOMELAB_VERIFY_HTTP_TIMEOUT:-15}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

LOG_DIR_OVERRIDE=""
VERBOSE=0
CONTINUE=0
JSON=0
LOG_DIR="${HOMELAB_LOG_DIR:-/var/log/homelab-verify}"
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
STARTED_UTC="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
START_MS="$(date +%s%3N 2>/dev/null || echo $(( $(date +%s) * 1000 )))"
NODE_HOST="${HOSTNAME:-unknown}"
LOG_FILE=""
JSON_FILE=""
WORK_DIR=""
CHECKS_DIR=""
META_FILE=""
SEQ=0
CURRENT_DIR=""
CHECK_ID=""
CHECK_LAYER=""
CHECK_TARGET=""
CHECK_HINT=""
RUN_STATUS=0
RUN_DURATION_MS=0
FAILED=0

usage() {
  cat <<'EOF'
Usage: verify-live.sh [options]

Options:
  --log-dir DIR   Write the transcript log and JSON report into DIR
  --verbose       Print captured stdout and stderr for every command
  --continue      Run all remaining checks after a failure
  --json          Also write verify-live-<UTC>.json next to the log
  -h, --help      Show this help

Environment:
  HOMELAB_ROOT               Control plane root (default: /srv/homelab)
  HOMELAB_LOG_DIR            Default log directory (default: /var/log/homelab-verify)
  HOMELAB_RUNTIME_ENV_DIR    Materialized env directory (default: /run/homelab-d/env)
  HOMELAB_HL_CLI             hl-cli executable (default: hl-cli)
  HOMELAB_VERIFY_PYTHON      Python 3.11+ interpreter (default: python3)
  HOMELAB_VERIFY_INTERNAL_ADDR  Internal console listener for the 403 guard
                                probe (default: 172.17.0.1:8443)
EOF
}

die() {
  printf 'verify-live: %s\n' "$*" >&2
  exit 2
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --log-dir)
      [ "$#" -ge 2 ] || die "--log-dir needs a value"
      LOG_DIR_OVERRIDE="$2"
      shift 2
      ;;
    --verbose) VERBOSE=1; shift ;;
    --continue) CONTINUE=1; shift ;;
    --json) JSON=1; shift ;;
    -h | --help) usage; exit 0 ;;
    *) die "unknown argument: $1" ;;
  esac
done

for required_tool in docker curl; do
  command -v "$required_tool" >/dev/null 2>&1 || die "required tool not found in PATH: $required_tool"
done

if [ -n "$LOG_DIR_OVERRIDE" ]; then
  LOG_DIR="$LOG_DIR_OVERRIDE"
  mkdir -p "$LOG_DIR" || die "cannot create log directory $LOG_DIR"
elif ! mkdir -p "$LOG_DIR" 2>/dev/null || [ ! -w "$LOG_DIR" ]; then
  LOG_DIR="${TMPDIR:-/tmp}/homelab-verify"
  mkdir -p "$LOG_DIR" || die "cannot create fallback log directory $LOG_DIR"
fi

LOG_FILE="$LOG_DIR/verify-live-$STAMP.log"
JSON_FILE="$LOG_DIR/verify-live-$STAMP.json"
: > "$LOG_FILE"
ln -sfn "$LOG_FILE" "$LOG_DIR/latest.log" 2>/dev/null || true
WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/verify-live.XXXXXX")"
CHECKS_DIR="$WORK_DIR/checks"
META_FILE="$WORK_DIR/meta"
mkdir -p "$CHECKS_DIR"

if [ -n "${HOMELAB_VERIFY_PYTHON:-}" ]; then
  PYTHON_BIN="$HOMELAB_VERIFY_PYTHON"
else
  PYTHON_BIN="$(command -v python3 || command -v python || true)"
fi
[ -n "$PYTHON_BIN" ] || die "python3 3.11 or newer is required (tomllib)"

REPORT_HELPER="$SCRIPT_DIR/verify-live-report.py"
if [ ! -f "$REPORT_HELPER" ]; then
  REPORT_HELPER="$SCRIPT_DIR/hl-verify-live-report.py"
fi
[ -f "$REPORT_HELPER" ] || die "verify-live-report.py is missing next to $SCRIPT_DIR"

now_iso() { date -u +%Y-%m-%dT%H:%M:%SZ; }
now_ms() {
  local value
  value="$(date +%s%3N 2>/dev/null || true)"
  case "$value" in
    '' | *[!0-9]*) printf '%s' "$(( $(date +%s) * 1000 ))" ;;
    *) printf '%s' "$value" ;;
  esac
}

log_line() {
  local line="$*"
  printf '%s\n' "$line" | tee -a "$LOG_FILE"
}

redact_file() {
  sed -E \
    -e 's/([A-Za-z0-9_]*(PASSWORD|PASSWD|SECRET|TOKEN|API_KEY|APIKEY|PRIVATE_KEY)[A-Za-z0-9_]*[[:space:]]*=[[:space:]]*)[^[:space:]]+/\1[REDACTED]/gI' \
    -e 's/([Aa]uthorization:[[:space:]]*[A-Za-z]+[[:space:]]+)[^[:space:]]+/\1[REDACTED]/g' \
    -e 's/AGE-SECRET-KEY-1[0-9A-Z]+/[REDACTED]/g' \
    "$1" 2>/dev/null || cat "$1"
}

start_check() {
  CHECK_ID="$1"
  CHECK_LAYER="$2"
  CHECK_TARGET="$3"
  CHECK_HINT="$4"
  SEQ=$((SEQ + 1))
  local slug
  slug="$(printf '%s' "$CHECK_ID" | tr -c 'A-Za-z0-9._-' '_')"
  CURRENT_DIR="$CHECKS_DIR/$(printf '%03d' "$SEQ")-$slug"
  mkdir -p "$CURRENT_DIR"
  printf '%s' "$CHECK_ID" > "$CURRENT_DIR/id"
  printf '%s' "$CHECK_LAYER" > "$CURRENT_DIR/layer"
  printf '%s' "$CHECK_TARGET" > "$CURRENT_DIR/target"
  printf '%s' "$CHECK_HINT" > "$CURRENT_DIR/hint"
  printf '%s' "$(now_iso)" > "$CURRENT_DIR/started_utc"
  printf '%s' "$CURRENT_DIR" > "$WORK_DIR/current"
  log_line "[$(now_iso)] [START] [$CHECK_ID] layer=$CHECK_LAYER target=$CHECK_TARGET"
}

run_cmd() {
  local command_text
  command_text="$(printf '%q ' "$@")"
  printf '%s' "$command_text" > "$CURRENT_DIR/command"
  log_line "[$(now_iso)] [CMD] [$CHECK_ID] $command_text"
  local started finished
  started="$(now_ms)"
  set +e
  "$@" > "$CURRENT_DIR/stdout.raw" 2> "$CURRENT_DIR/stderr.raw"
  RUN_STATUS=$?
  set -e
  finished="$(now_ms)"
  RUN_DURATION_MS=$((finished - started))
  redact_file "$CURRENT_DIR/stdout.raw" > "$CURRENT_DIR/stdout"
  redact_file "$CURRENT_DIR/stderr.raw" > "$CURRENT_DIR/stderr"
  printf '%s' "$RUN_STATUS" > "$CURRENT_DIR/exit_code"
  printf '%s' "$RUN_DURATION_MS" > "$CURRENT_DIR/duration_ms"
  {
    printf '[%s] [STDOUT %s] BEGIN\n' "$(now_iso)" "$CHECK_ID"
    cat "$CURRENT_DIR/stdout"
    printf '[%s] [STDOUT %s] END\n' "$(now_iso)" "$CHECK_ID"
    printf '[%s] [STDERR %s] BEGIN\n' "$(now_iso)" "$CHECK_ID"
    cat "$CURRENT_DIR/stderr"
    printf '[%s] [STDERR %s] END\n' "$(now_iso)" "$CHECK_ID"
  } >> "$LOG_FILE"
  log_line "[$(now_iso)] [EXIT] [$CHECK_ID] exit=$RUN_STATUS duration=${RUN_DURATION_MS}ms"
  if [ "$VERBOSE" -eq 1 ]; then
    [ -s "$CURRENT_DIR/stdout" ] && { printf -- '--- stdout [%s]\n' "$CHECK_ID"; cat "$CURRENT_DIR/stdout"; }
    [ -s "$CURRENT_DIR/stderr" ] && { printf -- '--- stderr [%s]\n' "$CHECK_ID" >&2; cat "$CURRENT_DIR/stderr" >&2; }
  fi
  return "$RUN_STATUS"
}

finish_check() {
  local verdict="$1"
  local reason="${2:-}"
  printf '%s' "$verdict" > "$CURRENT_DIR/verdict"
  printf '%s' "$reason" > "$CURRENT_DIR/reason"
  log_line "[$(now_iso)] [RESULT] [$CHECK_ID] [$verdict] ${reason}"
  if [ "$verdict" = "FAIL" ]; then
    if [ "$VERBOSE" -eq 0 ]; then
      [ -s "$CURRENT_DIR/stderr" ] && { printf -- '--- stderr [%s]\n' "$CHECK_ID" >&2; cat "$CURRENT_DIR/stderr" >&2; }
      [ -s "$CURRENT_DIR/stdout" ] && { printf -- '--- stdout [%s]\n' "$CHECK_ID"; cat "$CURRENT_DIR/stdout"; }
    fi
    FAILED=1
    if [ "$CONTINUE" -eq 0 ]; then
      exit 1
    fi
  fi
}

check_command() {
  local id="$1" layer="$2" target="$3" hint="$4"
  shift 4
  start_check "$id" "$layer" "$target" "$hint"
  if run_cmd "$@"; then
    finish_check PASS "exit 0"
  else
    finish_check FAIL "exit $RUN_STATUS"
  fi
}

trim_value() {
  printf '%s' "${1//$'\r'/}" | sed -E 's/^[[:space:]]+|[[:space:]]+$//g'
}

on_exit() {
  local status=$?
  trap - EXIT
  set +e
  local ended_utc ended_ms duration_ms json_arg=""
  ended_utc="$(now_iso)"
  ended_ms="$(now_ms)"
  duration_ms=$((ended_ms - START_MS))
  [ "$JSON" -eq 1 ] && json_arg="$JSON_FILE"
  {
    printf 'node=%s\n' "$NODE_HOST"
    printf 'root=%s\n' "$ROOT"
    printf 'started_utc=%s\n' "$STARTED_UTC"
    printf 'ended_utc=%s\n' "$ended_utc"
    printf 'duration_ms=%s\n' "$duration_ms"
    printf 'log_file=%s\n' "$LOG_FILE"
    printf 'json_file=%s\n' "$json_arg"
  } > "$META_FILE"
  if "$PYTHON_BIN" "$REPORT_HELPER" report "$CHECKS_DIR" "$META_FILE" "$json_arg" > "$WORK_DIR/summary.txt" 2>> "$LOG_FILE"; then
    tee -a "$LOG_FILE" < "$WORK_DIR/summary.txt"
  else
    printf 'Overall verdict: FAIL\nLog file: %s\n' "$LOG_FILE"
  fi
  if [ "$status" -eq 0 ] && [ "$FAILED" -eq 1 ]; then
    status=1
  fi
  rm -rf "$WORK_DIR"
  exit "$status"
}

trap on_exit EXIT

log_line "[$(now_iso)] === Homelab live verification ==="
log_line "Root: $ROOT"
log_line "Manifest: $MANIFEST"
log_line "Log file: $LOG_FILE"
log_line "Options: verbose=$VERBOSE continue=$CONTINUE json=$JSON"
log_line ""

start_check "L1-MANIFEST-PARSE" "1" "$MANIFEST" "Restore config/homelab.toml or run sudo hl-cli init."
MANIFEST_TSV=""
if run_cmd "$PYTHON_BIN" "$REPORT_HELPER" parse "$MANIFEST"; then
  MANIFEST_TSV="$(cat "$CURRENT_DIR/stdout")"
  finish_check PASS "manifest parsed"
else
  finish_check FAIL "manifest parse failed"
fi
if [ -z "$MANIFEST_TSV" ]; then
  log_line "Cannot continue: the manifest is unavailable. Rerun after the manifest parses."
  exit 1
fi

ROOT_DOMAIN=""
TAILSCALE_IP=""
ADMIN_SUBDOMAIN="control"
ADMIN_HOST=""
NODE_NAME=""
ACCESS_EMAILS_COUNT=""
BACKUP_ENABLED=""
declare -a ROUTE_STACK=()
declare -a ROUTE_EXPOSURE=()
declare -a ROUTE_FQDN=()
declare -a ROUTE_SERVICE=()
declare -a SERVICE_STACK=()
declare -a SERVICE_NAME=()
declare -a ENV_STACKS=()
declare -a VOLD_STACK=()
declare -a VOLD_SUBPATH=()

while IFS=$'\t' read -r kind first second third fourth _rest; do
  case "$kind" in
    META)
      case "$first" in
        domain) ROOT_DOMAIN="$second" ;;
        tailscale_ip) TAILSCALE_IP="$second" ;;
        admin_subdomain) ADMIN_SUBDOMAIN="$second" ;;
        admin_hostname) ADMIN_HOST="$second" ;;
        node_name) NODE_NAME="$second" ;;
        access_emails_count) ACCESS_EMAILS_COUNT="$second" ;;
        backup_enabled) BACKUP_ENABLED="$second" ;;
      esac
      ;;
    ROUTE)
      ROUTE_STACK+=("$first")
      ROUTE_EXPOSURE+=("$second")
      ROUTE_FQDN+=("$third")
      ROUTE_SERVICE+=("$fourth")
      ;;
    SERVICE)
      SERVICE_STACK+=("$first")
      SERVICE_NAME+=("$second")
      ;;
    ENVSTACK) ENV_STACKS+=("$first") ;;
    VOLDATA)
      VOLD_STACK+=("$first")
      VOLD_SUBPATH+=("$second")
      ;;
  esac
done <<< "$MANIFEST_TSV"

if [ -z "$ADMIN_HOST" ]; then
  ADMIN_HOST="$ADMIN_SUBDOMAIN.$ROOT_DOMAIN"
fi

declare -a HL_CLI_ROOT_ARGS=()
if [ "$ROOT" != "/srv/homelab" ]; then
  HL_CLI_ROOT_ARGS=(--root "$ROOT")
fi

log_line "Node domain: $ROOT_DOMAIN"
log_line "Tailscale IP: $TAILSCALE_IP"
log_line "Routes: ${#ROUTE_FQDN[@]}"
log_line ""

log_line "--- Layer 1: control plane and vault integrity ---"
check_command "L1-DOCTOR" "1" "sudo -u homelab $HL_CLI ${HL_CLI_ROOT_ARGS[*]} doctor" \
  "Run sudo hl-cli doctor and inspect systemctl status homelab-d." \
  sudo -u homelab "$HL_CLI" "${HL_CLI_ROOT_ARGS[@]}" doctor

start_check "L1-PLAN" "1" "sudo -u homelab $HL_CLI ${HL_CLI_ROOT_ARGS[*]} plan" \
  "Run sudo hl-cli plan, then sudo hl-cli apply to reconcile intended drift."
if run_cmd sudo -u homelab "$HL_CLI" "${HL_CLI_ROOT_ARGS[@]}" plan; then
  PLAN_OUTPUT="$(cat "$CURRENT_DIR/stdout")"
  if [[ "$PLAN_OUTPUT" == *"Traefik ingress: 0 added, 0 changed, 0 removed"* &&
        "$PLAN_OUTPUT" == *"Cloudflare DNS: 0 change(s)"* ]]; then
    finish_check PASS "zero ingress and DNS drift"
  else
    finish_check FAIL "plan reports pending drift"
  fi
else
  finish_check FAIL "exit $RUN_STATUS"
fi

if [ "${#ENV_STACKS[@]}" -eq 0 ]; then
  start_check "L1-ENV-NONE" "1" "$ENV_DIR" "No action needed."
  finish_check SKIP "no stack declares scoped secrets"
else
  start_check "L1-ENV-DIR" "1" "$ENV_DIR" \
    "Ensure the daemon materializes $ENV_DIR with mode 0700, then restart homelab-d."
  if run_cmd stat -c '%a %U:%G' "$ENV_DIR"; then
    IFS=' ' read -r mode _rest < "$CURRENT_DIR/stdout" || true
    if [ "${mode:-}" = "700" ]; then
      finish_check PASS "mode 0700"
    else
      finish_check FAIL "mode ${mode:-unknown}, expected 700"
    fi
  else
    finish_check FAIL "env directory missing or unreadable"
  fi
  for stack in "${ENV_STACKS[@]}"; do
    stack_env_dir="$ENV_DIR/$stack"
    start_check "L1-ENV-$stack" "1" "$stack_env_dir" \
      "Remove stale materialized .env files under $ENV_DIR; ephemeral secrets must leave no plaintext .env files at rest."
    if run_cmd find "$ENV_DIR" -type f -name '*.env' -print -quit; then
      stale_env="$(trim_value "$(cat "$CURRENT_DIR/stdout")")"
      if [ -z "$stale_env" ]; then
        finish_check PASS "no stale plaintext .env files at rest"
      else
        finish_check FAIL "stale plaintext .env file present: $stale_env"
      fi
    else
      finish_check FAIL "cannot scan $ENV_DIR for stale .env files"
    fi
  done
fi

start_check "L1-ACCESS-EMAILS" "1" "manifest ingress.access_emails" \
  "Add operator emails to ingress.access_emails in $MANIFEST, then reconcile Cloudflare Access."
case "${ACCESS_EMAILS_COUNT:-}" in
  "" | 0)
    finish_check FAIL "no operator emails; the Access console app denies every request (fail closed)"
    ;;
  *)
    finish_check PASS "$ACCESS_EMAILS_COUNT operator email(s) configured"
    ;;
esac

if [ "${BACKUP_ENABLED:-}" != "true" ]; then
  start_check "L1-BACKUP" "1" "manifest backup settings" \
    "Enable the [backup] section in $MANIFEST to schedule Restic snapshots."
  finish_check SKIP "backup is disabled in the manifest"
else
  RESTIC_DROPIN="/etc/systemd/system/homelab-d.service.d/restic-path.conf"
  start_check "L1-BACKUP-DROPIN" "1" "$RESTIC_DROPIN" \
    "Run sudo hl-cli init as root to install the Restic drop-in, then reload systemd."
  if run_cmd test -f "$RESTIC_DROPIN"; then
    if run_cmd grep -q '^ReadWritePaths=' "$RESTIC_DROPIN"; then
      finish_check PASS "drop-in installed with a ReadWritePaths grant"
    else
      finish_check FAIL "drop-in is missing the ReadWritePaths grant"
    fi
  else
    finish_check SKIP "cannot verify without inspecting the vault whether the Restic repository is a local path outside /srv/homelab or a remote backend"
  fi
fi
log_line ""

log_line "--- Layer 2: core ingress and stack container health ---"
for container in core-ingress-traefik-1 core-ingress-cloudflared-1; do
  start_check "L2-STATE-$container" "2" "$container" \
    "Run sudo docker compose -f $ROOT/deploy/core-ingress/compose.yml up -d and inspect restart logs."
  if run_cmd docker inspect --format '{{.State.Status}} {{.RestartCount}}' "$container"; then
    IFS=' ' read -r state restarts < "$CURRENT_DIR/stdout" || true
    if [ "${state:-}" = "running" ] && [ "${restarts:-}" = "0" ]; then
      finish_check PASS "running, restart count 0"
    else
      finish_check FAIL "state=${state:-unknown} restarts=${restarts:-unknown}"
    fi
  else
    finish_check FAIL "container not available"
  fi
done

start_check "L2-TRAEFIK-LOGS" "2" "core-ingress-traefik-1 logs" \
  "Run sudo docker logs --tail 200 core-ingress-traefik-1 and fix the reported error."
TRAEFIK_SINCE="24h"
if run_cmd docker inspect -f '{{.State.StartedAt}}' core-ingress-traefik-1; then
  TRAEFIK_SINCE="$(cat "$CURRENT_DIR/stdout")"
  if [[ -z "$TRAEFIK_SINCE" || "$TRAEFIK_SINCE" == 0001-01-01T* ]]; then
    TRAEFIK_SINCE="24h"
  fi
fi
if run_cmd docker logs --since "$TRAEFIK_SINCE" --tail 1000 core-ingress-traefik-1; then
  TRAEFIK_LOGS="$(cat "$CURRENT_DIR/stdout" "$CURRENT_DIR/stderr")"
  if [[ "$TRAEFIK_LOGS" == *ERR* ]]; then
    finish_check FAIL "found ERR entries in recent logs"
  else
    finish_check PASS "no ERR entries"
  fi
else
  finish_check FAIL "cannot read traefik logs"
fi

start_check "L2-CLOUDFLARED-LOGS" "2" "core-ingress-cloudflared-1 logs" \
  "Check the tunnel credentials, the generated config, and outbound UDP 7844 access."
CLOUDFLARED_SINCE="24h"
if run_cmd docker inspect -f '{{.State.StartedAt}}' core-ingress-cloudflared-1; then
  CLOUDFLARED_SINCE="$(cat "$CURRENT_DIR/stdout")"
  if [[ -z "$CLOUDFLARED_SINCE" || "$CLOUDFLARED_SINCE" == 0001-01-01T* ]]; then
    CLOUDFLARED_SINCE="24h"
  fi
fi
if run_cmd docker logs --since "$CLOUDFLARED_SINCE" --tail 1000 core-ingress-cloudflared-1; then
  TUNNEL_LOGS="$(cat "$CURRENT_DIR/stdout" "$CURRENT_DIR/stderr")"
  RECENT_TUNNEL_LOGS=""
  if run_cmd docker logs --since "2m" --tail 200 core-ingress-cloudflared-1; then
    RECENT_TUNNEL_LOGS="$(cat "$CURRENT_DIR/stdout" "$CURRENT_DIR/stderr")"
  fi
  if [[ "$TUNNEL_LOGS" == *"permission denied"* ]]; then
    finish_check FAIL "permission denied entries in tunnel logs"
  elif [[ "$TUNNEL_LOGS" == *"tls: failed to verify certificate"* ||
          "$RECENT_TUNNEL_LOGS" == *"Unable to reach the origin service"* ]]; then
    finish_check FAIL "origin TLS or reachability error in tunnel logs"
  elif [[ "$TUNNEL_LOGS" == *"Registered tunnel connection"* ||
          "$TUNNEL_LOGS" == *"quic"* ||
          "$TUNNEL_LOGS" == *"http2"* ]]; then
    finish_check PASS "active tunnel connection"
  else
    finish_check FAIL "no registered tunnel connection found"
  fi
else
  finish_check FAIL "cannot read cloudflared logs"
fi

start_check "L2-ACME-PERMS" "2" "data/core-ingress/letsencrypt permissions" \
  "Run hl-cli init or chmod 0755 ${HOMELAB_ROOT:-/srv/homelab}/data/core-ingress/letsencrypt."
if run_cmd stat -c '%a' "${HOMELAB_ROOT:-/srv/homelab}/data/core-ingress/letsencrypt"; then
  ACME_MODE="$(tr -d '[:space:]' < "$CURRENT_DIR/stdout")"
  if [[ "$ACME_MODE" == "755" ]]; then
    finish_check PASS "mode 0755"
  else
    finish_check FAIL "expected mode 755, got $ACME_MODE"
  fi
else
  finish_check FAIL "cannot stat letsencrypt directory"
fi

ACME_JSON="$ROOT/data/core-ingress/letsencrypt/acme.json"
start_check "L2-ACME-FILE" "2" "$ACME_JSON" \
  "Run sudo hl-cli apply so ensure_acme_file pre-creates it, or sudo chown homelab:homelab the file."
if run_cmd stat -c '%a %U:%G' "$ACME_JSON"; then
  IFS=' ' read -r ACME_FILE_MODE ACME_FILE_OWNER < "$CURRENT_DIR/stdout" || true
  if [ "${ACME_FILE_MODE:-}" = "600" ] && [ "${ACME_FILE_OWNER:-}" = "homelab:homelab" ]; then
    finish_check PASS "mode 0600, homelab:homelab"
  else
    finish_check FAIL "expected 600 homelab:homelab, got ${ACME_FILE_MODE:-unknown} ${ACME_FILE_OWNER:-unknown}"
  fi
else
  finish_check FAIL "acme.json missing or unreadable"
fi

if [ "${#SERVICE_NAME[@]}" -eq 0 ]; then
  start_check "L2-STACKS-NONE" "2" "compose services" "No action needed."
  finish_check SKIP "no services declared in homelab.toml"
else
  for index in "${!SERVICE_NAME[@]}"; do
    stack="${SERVICE_STACK[$index]}"
    service="${SERVICE_NAME[$index]}"
    start_check "L2-STACK-$stack-$service" "2" "compose service $stack/$service" \
      "Run sudo -u homelab hl-cli status and inspect docker ps for the stack project."
    if run_cmd docker ps -a --filter "label=com.docker.compose.project=$stack" \
      --format '{{.Label "com.docker.compose.service"}}|{{.State}}|{{.Status}}'; then
      found_state=""
      found_status=""
      while IFS='|' read -r name state status; do
        if [ "$name" = "$service" ]; then
          found_state="$state"
          found_status="$status"
          break
        fi
      done < "$CURRENT_DIR/stdout"
      if [ -z "$found_state" ]; then
        finish_check FAIL "service container not found"
      elif [ "$found_state" != "running" ]; then
        finish_check FAIL "state=$found_state"
      elif [[ "$found_status" == *"(unhealthy)"* || "$found_status" == *"(health: starting)"* || "$found_status" == *"(starting)"* ]]; then
        finish_check FAIL "$found_status"
      else
        finish_check PASS "$found_status"
      fi
    else
      finish_check FAIL "docker ps failed"
    fi
  done
fi

if [ "${#VOLD_SUBPATH[@]}" -eq 0 ]; then
  start_check "L2-VOLDATA-NONE" "2" "declared volumes" "No action needed."
  finish_check SKIP "no volume mounts declared in homelab.toml"
else
  for index in "${!VOLD_SUBPATH[@]}"; do
    stack="${VOLD_STACK[$index]}"
    subpath="${VOLD_SUBPATH[$index]}"
    vol_path="$ROOT/data/$stack/$subpath"
    start_check "L2-VOLDATA-$stack-$subpath" "2" "$vol_path" \
      "Run sudo -u homelab hl-cli apply to pre-create the bind mount source directory."
    if run_cmd stat "$vol_path"; then
      finish_check PASS "bind mount source directory exists"
    else
      finish_check FAIL "bind mount source directory missing"
    fi
  done
fi
log_line ""

log_line "--- Layer 3: live ingress, TLS, and exposure isolation ---"
TRAEFIK_IP=""
start_check "L3-TRAEFIK-IP" "3" "core-ingress-traefik-1 container IP" \
  "Confirm the core-ingress containers are attached to the shared proxy network."
if run_cmd docker inspect --format '{{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}' core-ingress-traefik-1; then
  RAW_IPS="$(trim_value "$(cat "$CURRENT_DIR/stdout")")"
  read -r TRAEFIK_IP _ <<< "$RAW_IPS"
  if [ -n "$TRAEFIK_IP" ]; then
    finish_check PASS "container IP $TRAEFIK_IP"
  else
    finish_check FAIL "container has no network address"
  fi
else
  finish_check FAIL "cannot inspect traefik container"
fi

http_expect() {
  local id="$1" layer="$2" target="$3" hint="$4" expected="$5"
  shift 5
  start_check "$id" "$layer" "$target" "$hint"
  if run_cmd curl -sS -k -o /dev/null --connect-timeout 5 --max-time "$HTTP_TIMEOUT" \
    -w '%{http_code}' "$@"; then
    :
  fi
  local code
  code="$(trim_value "$(cat "$CURRENT_DIR/stdout")")"
  printf '%s' "$code" > "$CURRENT_DIR/http_code"
  case " $expected " in
    *" $code "*) finish_check PASS "HTTP $code" ;;
    *) finish_check FAIL "HTTP ${code:-000}, expected one of: $expected" ;;
  esac
}

http_reject() {
  local id="$1" layer="$2" target="$3" hint="$4" rejected="$5"
  shift 5
  start_check "$id" "$layer" "$target" "$hint"
  if run_cmd curl -sS -k -o /dev/null --connect-timeout 5 --max-time "$HTTP_TIMEOUT" \
    -w '%{http_code}' "$@"; then
    :
  fi
  local code
  code="$(trim_value "$(cat "$CURRENT_DIR/stdout")")"
  printf '%s' "$code" > "$CURRENT_DIR/http_code"
  case " $rejected " in
    *" $code "*) finish_check FAIL "HTTP ${code:-000} is a rejected response" ;;
    *) finish_check PASS "HTTP ${code:-000}" ;;
  esac
}

if [ -z "$TRAEFIK_IP" ]; then
  start_check "L3-PROBES" "3" "live route probes" "Fix the traefik container network, then rerun."
  finish_check SKIP "traefik container IP is unknown"
else
  SEEN_PROBES="|"
  for index in "${!ROUTE_FQDN[@]}"; do
    stack="${ROUTE_STACK[$index]}"
    exposure="${ROUTE_EXPOSURE[$index]}"
    fqdn="${ROUTE_FQDN[$index]}"
    service="${ROUTE_SERVICE[$index]}"
    probe_key="$exposure:$fqdn"
    case "$SEEN_PROBES" in
      *"|$probe_key|"*) continue ;;
    esac
    SEEN_PROBES="${SEEN_PROBES}${probe_key}|"
    slug="${fqdn//./-}"
    label="${exposure^^}"
    case "$exposure" in
      public | zero-trust)
        http_reject "L3-$label-DIRECT-$slug" "3" "$fqdn via traefik websecure" \
          "Check the Traefik router and the $stack/$service backend health." \
          "404 502 503 504 000" \
          --resolve "$fqdn:443:$TRAEFIK_IP" -H "Host: $fqdn" "https://$fqdn/"
        http_expect "L3-$label-ISOLATION-$slug" "3" "$fqdn via tailscale entrypoint" \
          "Remove the public entrypoint attachment from the tailscale router for $fqdn." \
          "404" \
          -H "Host: $fqdn" "https://$TAILSCALE_IP:443/"
        http_reject "L3-$label-EDGE-$slug" "3" "https://$fqdn" \
          "Check the Cloudflare tunnel, DNS record, and origin response for $fqdn." \
          "520 521 522 523 524 525 526 530 502 503 504 000" \
          "https://$fqdn/"
        ;;
      tailscale)
        http_reject "L3-TAILSCALE-REACH-$slug" "3" "$fqdn via tailscale entrypoint" \
          "Check the Traefik tailscale router and the $stack/$service backend health." \
          "404 502 503 504 000" \
          -H "Host: $fqdn" "https://$TAILSCALE_IP:443/"
        http_expect "L3-TAILSCALE-ISOLATION-$slug" "3" "$fqdn via traefik websecure" \
          "Remove the websecure entrypoint attachment from the tailscale router for $fqdn." \
          "404" \
          --resolve "$fqdn:443:$TRAEFIK_IP" -H "Host: $fqdn" "https://$fqdn/"
        ;;
      internal) ;;
    esac
  done

  start_check "L3-ADMIN-ACCESS" "3" "https://$ADMIN_HOST" \
    "Confirm the Cloudflare Access application covers $ADMIN_HOST and returns a 302 or 403."
  ADMIN_HEADERS="$CURRENT_DIR/http_headers"
  if run_cmd curl -sS -k -o /dev/null -D "$ADMIN_HEADERS" --connect-timeout 5 --max-time "$HTTP_TIMEOUT" \
    -w '%{http_code}' "https://$ADMIN_HOST/"; then
    :
  fi
  ADMIN_CODE="$(trim_value "$(cat "$CURRENT_DIR/stdout")")"
  if [ "$ADMIN_CODE" = "403" ]; then
    finish_check PASS "HTTP 403 without an Access token"
  elif [ "$ADMIN_CODE" = "302" ]; then
    ADMIN_LOCATION=""
    while IFS= read -r header_line; do
      case "${header_line,,}" in
        location:*) ADMIN_LOCATION="${header_line#*: }"; break ;;
      esac
    done < "$ADMIN_HEADERS"
    if [[ "${ADMIN_LOCATION,,}" == *cloudflareaccess.com* ]]; then
      finish_check PASS "HTTP 302 to Cloudflare Access"
    else
      finish_check FAIL "HTTP 302 to unexpected location"
    fi
  else
    finish_check FAIL "HTTP ${ADMIN_CODE:-000}, expected 302 or 403"
  fi
fi

# Nextcloud /status.php answers HTTP 200 even before the instance is
# installed, so probe the JSON body and flag installed:false or a pending
# database upgrade. Unreachable instances are reported as SKIP.
for index in "${!SERVICE_NAME[@]}"; do
  stack="${SERVICE_STACK[$index]}"
  service="${SERVICE_NAME[$index]}"
  [ "$service" = "nextcloud" ] || continue
  fqdn=""
  for route in "${!ROUTE_FQDN[@]}"; do
    if [ "${ROUTE_STACK[$route]}" = "$stack" ] && [ "${ROUTE_SERVICE[$route]}" = "$service" ]; then
      fqdn="${ROUTE_FQDN[$route]}"
      break
    fi
  done
  if [ -z "$fqdn" ]; then
    start_check "L2-NEXTCLOUD-STATUS-$stack" "2" "$stack/$service status.php" "No action needed."
    finish_check SKIP "nextcloud has no routed FQDN; /status.php is not reachable from the host"
    continue
  fi
  slug="${fqdn//./-}"
  status_body="$CURRENT_DIR/status-$slug.json"
  start_check "L3-NEXTCLOUD-STATUS-$slug" "3" "https://$fqdn/status.php" \
    "Complete the Nextcloud first-run install (php occ maintenance:install), then rerun hl-verify-live."
  rm -f "$status_body"
  if [ -n "$TRAEFIK_IP" ]; then
    run_cmd curl -sS -k -o "$status_body" --connect-timeout 5 --max-time "$HTTP_TIMEOUT" \
      -w '%{http_code}' --resolve "$fqdn:443:$TRAEFIK_IP" "https://$fqdn/status.php" || true
  else
    run_cmd curl -sS -k -o "$status_body" --connect-timeout 5 --max-time "$HTTP_TIMEOUT" \
      -w '%{http_code}' "https://$fqdn/status.php" || true
  fi
  code="$(trim_value "$(cat "$CURRENT_DIR/stdout")")"
  parse_status=0
  if [ "$code" = "200" ] && [ -s "$status_body" ]; then
    "$PYTHON_BIN" -c '
import json, sys
try:
    with open(sys.argv[1]) as handle:
        data = json.load(handle)
except (OSError, ValueError):
    sys.exit(2)
if not isinstance(data, dict):
    sys.exit(2)
sys.exit(0 if data.get("installed") is True and not data.get("needsDbUpgrade") else 1)
' "$status_body" >/dev/null 2>&1 || parse_status=$?
  fi
  if [ "$code" = "000" ] || [ -z "$code" ]; then
    finish_check SKIP "status.php unreachable (HTTP ${code:-000}); installation state unknown"
  elif [ "$code" != "200" ]; then
    finish_check FAIL "status.php returned HTTP ${code:-000}, expected 200"
  elif [ ! -s "$status_body" ]; then
    finish_check FAIL "status.php returned HTTP 200 with an empty body"
  elif [ "$parse_status" -eq 0 ]; then
    finish_check PASS "installed and no pending database upgrade"
  elif [ "$parse_status" -eq 2 ]; then
    finish_check FAIL "status.php did not return JSON (HTTP ${code:-000})"
  else
    finish_check FAIL "status.php reports installed:false or needsDbUpgrade:true (HTTP ${code:-000})"
  fi
done

# Daemon listener probes run on the host and do not need the Traefik container
# IP: the internal and mesh listeners bind Docker-bridge and Tailscale
# addresses, and the webhook probe enters through the Cloudflare tunnel.
INTERNAL_CONSOLE_ADDR="${HOMELAB_VERIFY_INTERNAL_ADDR:-172.17.0.1:8443}"

http_expect "L3-INTERNAL-GUARD" "3" "http://$INTERNAL_CONSOLE_ADDR/healthz" \
  "Check HOMELAB_WEB_INTERNAL_ADDR in the homelab-d unit, then confirm the loopback-only health handler answers 403 to non-loopback peers." \
  "403" \
  "http://$INTERNAL_CONSOLE_ADDR/healthz"

if [ -z "$TAILSCALE_IP" ]; then
  start_check "L3-MESH-CONSOLE" "3" "operator console mesh listener" "No action needed."
  finish_check SKIP "node.tailscale_ip is unset; the console binds loopback only"
else
  http_expect "L3-MESH-CONSOLE" "3" "http://$TAILSCALE_IP:8443/healthz" \
    "Confirm HOMELAB_WEB_ADDR binds $TAILSCALE_IP:8443 and the guarded health handler answers 403; 000 means the mesh listener is down." \
    "403" \
    "http://$TAILSCALE_IP:8443/healthz"
fi

http_expect "L3-WEBHOOK-BYPASS" "3" "https://$ADMIN_HOST/webhooks/github" \
  "Confirm the Cloudflare Access bypass application for $ADMIN_HOST/webhooks and the admin-webhooks-router Traefik route; a 302 means Access is intercepting the bypass path." \
  "405" \
  "https://$ADMIN_HOST/webhooks/github"

log_line ""
log_line "Verification finished. Writing debrief."
exit 0
