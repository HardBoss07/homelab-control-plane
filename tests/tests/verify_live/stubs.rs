//! Command stubs and the fixture manifest for the offline live-verification run.

use anyhow::{Context, Result};
use std::path::Path;

pub const FIXTURE_SECRET: &str = "fixture-secret-value-123";

pub const MANIFEST: &str = r#"[node]
name = "fixture-node"
domain = "example.com"
tailscale_ip = "100.64.0.1"
proxy_network = "proxy-net"

[ingress]
provider = "cloudflare"
cf_api_token_key = "CF_API_TOKEN"
cf_account_id_key = "CF_ACCOUNT_ID"
cf_zone_id_key = "CF_ZONE_ID"
cf_tunnel_id_key = "CF_TUNNEL_ID"
admin_subdomain = "control"
access_emails = ["ops@example.com"]

[stacks.web_app]
source_type = "git"
repo = "https://example.com/example/app.git"
build_mode = "ghcr"
secrets = ["POSTGRES_PASSWORD", "JWT_SECRET"]

[[stacks.web_app.routes]]
subdomain = "app"
exposure = "public"
service = "frontend"
port = 3000

[[stacks.web_app.routes]]
subdomain = "app"
path_prefix = "/api"
exposure = "public"
service = "backend"
port = 8080

[[stacks.web_app.volumes]]
container_service = "db"
container_path = "/var/lib/postgresql/data"
host_subpath = "db"

[stacks.media]
source_type = "image"
image = "example/media:latest"
build_mode = "image"

[[stacks.media.routes]]
subdomain = "media"
exposure = "tailscale"
service = "jellyfin"
port = 8096

[stacks.admin_tool]
source_type = "image"
image = "example/admin:latest"
build_mode = "image"

[[stacks.admin_tool.routes]]
subdomain = "admin"
exposure = "zero-trust"
service = "portainer"
port = 9000
"#;

fn write_stub(directory: &Path, name: &str, body: &str) -> Result<()> {
    let path = directory.join(name);
    std::fs::write(&path, body).with_context(|| format!("write stub {}", path.display()))?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

pub fn write_stubs(directory: &Path) -> Result<()> {
    write_stub(
        directory,
        "sudo",
        "#!/usr/bin/env bash\nif [ \"${1:-}\" = \"-u\" ]; then shift 2; fi\nexec \"$@\"\n",
    )?;
    write_stub(
        directory,
        "stat",
        "#!/usr/bin/env bash\ntarget=\"${*: -1}\"\nif [ -e \"$target\" ]; then command -p stat -c '%a %U:%G' \"$target\"; exit $?; fi\ncase \"$target\" in\n  */letsencrypt) printf '755\\n' ;;\n  */env) printf '700 homelab:homelab\\n' ;;\n  *) printf '600 homelab:homelab\\n' ;;\nesac\n",
    )?;
    write_stub(
        directory,
        "hl-cli",
        &format!(
            "#!/usr/bin/env bash\ncase \" $* \" in\n  *\" doctor \"*)\n    printf '[PASS] vault decryption: decrypted\\n'\n    printf 'debug POSTGRES_PASSWORD={FIXTURE_SECRET}\\n'\n    exit 0 ;;\n  *\" plan \"*)\n    printf 'Traefik ingress: 0 added, 0 changed, 0 removed\\n'\n    printf 'Cloudflare DNS: 0 change(s)\\n'\n    exit 0 ;;\nesac\nprintf 'unexpected hl-cli arguments\\n' >&2\nexit 2\n"
        ),
    )?;
    write_stub(
        directory,
        "docker",
        r#"#!/usr/bin/env bash
case "${1:-}" in
  inspect)
    for arg in "$@"; do
      if [[ "$arg" == *NetworkSettings* ]]; then printf '172.18.0.2\n'; exit 0; fi
    done
    printf 'running 0\n'; exit 0 ;;
  logs)
    for arg in "$@"; do
      case "$arg" in
        *cloudflared*) printf 'Registered tunnel connection\n'; exit 0 ;;
        *traefik*) printf 'level=info msg="configuration loaded"\n'; exit 0 ;;
      esac
    done
    printf 'no logs\n'; exit 0 ;;
  ps)
    project=""
    previous=""
    for arg in "$@"; do
      if [ "$previous" = "--filter" ] && [[ "$arg" == label=com.docker.compose.project=* ]]; then
        project="${arg##*=}"
      fi
      previous="$arg"
    done
    case "$project" in
      web_app)
        printf 'frontend|running|Up 2 minutes (healthy)\n'
        printf 'backend|running|Up 2 minutes (healthy)\n'
        printf 'db|running|Up 2 minutes\n' ;;
      media) printf 'jellyfin|running|Up 2 minutes (healthy)\n' ;;
      admin_tool) printf 'portainer|running|Up 2 minutes\n' ;;
    esac
    exit 0 ;;
esac
exit 2
"#,
    )?;
    write_stub(
        directory,
        "curl",
        r#"#!/usr/bin/env bash
url=""
host=""
header_file=""
previous=""
resolved=0
for arg in "$@"; do
  case "$previous" in
    -D) header_file="$arg" ;;
    -H) [[ "$arg" == Host:* ]] && host="${arg#Host: }" ;;
  esac
  case "$arg" in
    --resolve) resolved=1 ;;
    http://*|https://*) url="$arg" ;;
  esac
  previous="$arg"
done
code=200
if [[ "$url" == *"/healthz"* && "$url" == *172.17.0.1* ]]; then
  code=403
elif [[ "$url" == *"/healthz"* && "$url" == *100.64.0.1* ]]; then
  code=403
elif [[ "$url" == *control.example.com* && "$url" == */webhooks/* ]]; then
  code=405
elif [[ "$url" == *control.example.com* ]]; then
  code=302
  [ -n "$header_file" ] && printf 'HTTP/2 302\r\nlocation: https://example.cloudflareaccess.com/auth\r\n\r\n' > "$header_file"
elif [[ "$url" == *100.64.0.1* ]]; then
  if [ "$host" = "media.example.com" ]; then code=200; else code=404; fi
elif [ "$resolved" -eq 1 ] && [ "$host" = "media.example.com" ]; then
  code=404
fi
printf '%s' "$code"
"#,
    )?;
    Ok(())
}
