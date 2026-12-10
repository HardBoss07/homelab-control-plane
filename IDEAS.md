# IDEAS.md - Roadmap and Future Enhancements

This document tracks planned features beyond v1.0, organized by release phase.

---

## Phase 1.x - Web Console and Operator Experience

1. **Web Control Plane UI (`hl-web`):**
   - Optional web frontend served by `homelab-d` on the `tailscale` entrypoint (`control.example.com`).
   - Built on top of `homelab-d`'s REST API and `hl-wizard`'s JSON state machine so users can onboard services, inspect container health, view live logs, and trigger rollbacks from a browser using the exact same validation rules as `hl-cli`.
2. **Interactive Diff Preview (`hl-cli plan`):**
   - Terraform-style execution plan preview before applying manual edits to `homelab.toml`, showing exact Traefik router additions/removals, Cloudflare DNS mutations, and container recreations.
3. **One-Command Rollback with Health Gate (`hl-cli rollback`):**
   - Automatic post-deploy health check watcher: if a newly deployed container fails its Docker `HEALTHCHECK` or enters a crash loop within 60 seconds, `homelab-d` automatically rolls back to the previous image digest recorded in `runtime/state.db` and sends a notification.
4. **Curated Community Preset Registry:**
   - Extend `config/presets/` with signed, versioned presets for popular self-hosted applications (Nextcloud, Jellyfin, Immich, Vaultwarden, Forgejo, Home Assistant, Paperless-ngx) including recommended volume mounts, health checks, and database dump hooks.

---

## Phase 2.0 - Multi-Node Federation and Advanced Security

5. **Multi-Node Cluster Support over Tailscale:**
   - Allow a primary control-plane node (`homelab-d`) to manage lightweight worker agents (`homelab-agent`) across multiple machines connected over Tailscale.
   - Schedule heavyweight stacks (such as media transcoding or local AI inference) onto dedicated GPU/high-CPU nodes while routing ingress seamlessly through the edge node.
6. **Hardware Security Key (WebAuthn / FIDO2) Support:**
   - Supplement RFC 6238 TOTP with YubiKey / FIDO2 passkey authentication for unlocking `vault.age` and approving high-privilege actions in the Web UI and CLI.
7. **Automated Secret Rotation:**
   - Built-in rotation workflows (`hl-cli secret rotate <stack>`) that generate new database passwords and JWT secrets, update `vault.age`, re-materialize `.env`, and perform coordinated rolling restarts of dependent containers.
8. **Drift and Resource Alerting:**
   - Native webhook notifications (Discord, Matrix, ntfy, Gotify, Slack) triggered by drift self-healing events, failed backups, disk space thresholds, or container OOM kills.

---

## Phase 3.0 - Extended Runtimes and Sandboxing

9. **Rootless Podman and Quadlet Driver:**
   - Implement a `PodmanRuntime` adapter behind `hl-docker`'s `ContainerRuntime` trait for rootless container execution without a privileged Docker daemon.
10. **Expanded MCP Agent Capabilities:**
    - Add sandboxed diagnostic tools to `hl-mcp` so AI assistants can run read-only network diagnostics (`dig`, curl health endpoints, inspect Traefik router matching) and propose `homelab.toml` diffs without ever accessing `vault.age`.
