#!/usr/bin/env python3
"""Internal helper invoked by hl-verify-live for manifest parsing and debrief rendering.

This helper never reads secret files. It parses the public manifest, classifies
routes, and turns the Bash command trace into a text or JSON debrief report.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

try:
    import tomllib
except ModuleNotFoundError:  # pragma: no cover - Python older than 3.11
    tomllib = None

REDACTION_PATTERNS = (
    re.compile(
        r"(?i)(?<![/\\])((?:password|passwd|secret|token|api[_-]?key|private[_-]?key)"
        r"[A-Za-z0-9_]*\s*[:=]\s*)(?!\[|\{)\S+"
    ),
    re.compile(
        r'(?i)("(?:key|[A-Za-z0-9_]*(?:private[_-]?key|password|passwd|secret|token|api[_-]?key)[A-Za-z0-9_]*)"'
        r'\s*:\s*")(?:\\.|[^"\\\r\n])*'
    ),
    re.compile(r"(?i)(authorization:\s*[A-Za-z]+\s+)\S+"),
    re.compile(r"AGE-SECRET-KEY-1[0-9A-Z]+"),
)


def redact(text: str) -> str:
    """Mask common secret-shaped values before they reach a report."""
    cleaned = text
    for pattern in REDACTION_PATTERNS:
        cleaned = pattern.sub(lambda match: f"{match.group(1)}[REDACTED]" if match.groups() else "[REDACTED]", cleaned)
    return cleaned


def full_hostname(domain: str, subdomain: str) -> str:
    """Return the route hostname using the same rule as hl-ingress."""
    subdomain = subdomain.strip()
    if "." in subdomain:
        return subdomain
    return f"{subdomain}.{domain.strip()}"


def read_manifest(path: Path) -> dict:
    """Load and lightly validate the public homelab.toml document."""
    if tomllib is None:
        raise SystemExit("verify-live: python3 3.11 or newer is required for tomllib")
    with path.open("rb") as handle:
        data = tomllib.load(handle)
    node = data.get("node") or {}
    domain = str(node.get("domain", "")).strip()
    tailscale_ip = str(node.get("tailscale_ip", "")).strip()
    if not domain or not tailscale_ip:
        raise SystemExit("verify-live: node.domain and node.tailscale_ip are required")
    return data


def emit_manifest(path: Path) -> None:
    """Write the manifest projection as tab separated records."""
    data = read_manifest(path)
    node = data.get("node") or {}
    ingress = data.get("ingress") or {}
    domain = str(node.get("domain", "")).strip()
    admin_subdomain = str(ingress.get("admin_subdomain", "") or "control").strip()

    def emit(*fields: object) -> None:
        print("\t".join(str(field).replace("\t", " ").replace("\n", " ") for field in fields))

    emit("META", "domain", domain)
    emit("META", "tailscale_ip", str(node.get("tailscale_ip", "")).strip())
    emit("META", "admin_subdomain", admin_subdomain)
    emit("META", "admin_hostname", f"{admin_subdomain}.{domain}")
    emit("META", "node_name", str(node.get("name", "")).strip())
    emit("META", "access_emails_count", len(ingress.get("access_emails") or []))
    emit("META", "backup_enabled", "true" if data.get("backup") else "false")

    stacks = data.get("stacks") or {}
    for stack_name in sorted(stacks):
        stack = stacks[stack_name] or {}
        if stack.get("secrets"):
            emit("ENVSTACK", stack_name)
        services = set()
        for route in stack.get("routes") or []:
            service = str(route.get("service", "")).strip()
            subdomain = str(route.get("subdomain", "")).strip()
            exposure = str(route.get("exposure", "")).strip()
            if service:
                services.add(service)
            if subdomain:
                emit(
                    "ROUTE",
                    stack_name,
                    exposure,
                    full_hostname(domain, subdomain),
                    service,
                    route.get("port", ""),
                )
        for volume in stack.get("volumes") or []:
            service = str(volume.get("container_service", "")).strip()
            if service:
                services.add(service)
            host_subpath = str(volume.get("host_subpath", "")).strip()
            if host_subpath:
                emit("VOLDATA", stack_name, host_subpath)
        for service in sorted(services):
            emit("SERVICE", stack_name, service)


def read_text(path: Path) -> str:
    """Read a trace file with lossy decoding and redaction."""
    try:
        return redact(path.read_text(encoding="utf-8", errors="replace"))
    except OSError:
        return ""


def read_meta(path: Path) -> dict[str, str]:
    """Read the simple key=value run metadata file."""
    meta: dict[str, str] = {}
    try:
        lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
    except OSError:
        return meta
    for line in lines:
        key, separator, value = line.partition("=")
        if separator:
            meta[key] = value
    return meta


def read_checks(checks_dir: Path) -> list[dict[str, object]]:
    """Collect every recorded check in execution order."""
    checks: list[dict[str, object]] = []
    try:
        entries = sorted(checks_dir.iterdir())
    except OSError:
        return checks
    for entry in entries:
        if not entry.is_dir():
            continue
        exit_text = read_text(entry / "exit_code").strip()
        duration_text = read_text(entry / "duration_ms").strip()
        checks.append(
            {
                "id": read_text(entry / "id").strip(),
                "layer": read_text(entry / "layer").strip(),
                "target": read_text(entry / "target").strip(),
                "command": read_text(entry / "command").strip(),
                "exit_code": int(exit_text) if exit_text.lstrip("-").isdigit() else None,
                "duration_ms": int(duration_text) if duration_text.isdigit() else 0,
                "verdict": read_text(entry / "verdict").strip() or "SKIP",
                "reason": read_text(entry / "reason").strip(),
                "hint": read_text(entry / "hint").strip(),
                "started_utc": read_text(entry / "started_utc").strip(),
                "stdout": read_text(entry / "stdout"),
                "stderr": read_text(entry / "stderr"),
            }
        )
    return checks


def truncate(value: str, limit: int) -> str:
    """Collapse whitespace and bound one table cell."""
    flattened = " ".join(value.split())
    if len(flattened) <= limit:
        return flattened
    return f"{flattened[: limit - 3]}..."


def build_report(checks_dir: Path, meta_path: Path) -> dict[str, object]:
    """Build the debrief document consumed by both output formats."""
    meta = read_meta(meta_path)
    checks = read_checks(checks_dir)
    counters = {
        layer: {"pass": 0, "fail": 0, "skip": 0}
        for layer in ("1", "2", "3")
    }
    for check in checks:
        bucket = counters.setdefault(str(check["layer"]), {"pass": 0, "fail": 0, "skip": 0})
        verdict = str(check["verdict"]).lower()
        bucket[verdict if verdict in ("pass", "fail", "skip") else "skip"] += 1
    failures = [check for check in checks if check["verdict"] == "FAIL"]
    return {
        "verdict": "FAIL" if failures else "PASS",
        "node": meta.get("node", ""),
        "root": meta.get("root", ""),
        "started_utc": meta.get("started_utc", ""),
        "ended_utc": meta.get("ended_utc", ""),
        "duration_ms": int(meta.get("duration_ms", "0") or 0),
        "log_file": meta.get("log_file", ""),
        "json_file": meta.get("json_file", ""),
        "counters": counters,
        "checks": checks,
        "failures": failures,
    }


def render_text(report: dict[str, object]) -> str:
    """Render the shareable debrief summary in plain ASCII text."""
    lines = [
        "",
        "==================== Debrief Summary ====================",
        f"Overall verdict: {report['verdict']}",
        f"Node: {report['node']}",
        f"Root: {report['root']}",
        f"Started: {report['started_utc']}",
        f"Ended:   {report['ended_utc']}",
        f"Duration: {int(report['duration_ms']) / 1000:.3f} s",
        f"Log file: {report['log_file']}",
    ]
    if report.get("json_file"):
        lines.append(f"JSON report: {report['json_file']}")
    lines.append("")
    counters = report["counters"]
    for layer in ("1", "2", "3"):
        bucket = counters.get(layer, {"pass": 0, "fail": 0, "skip": 0})
        lines.append(
            f"Layer {layer}: {bucket['pass']} pass, {bucket['fail']} fail, {bucket['skip']} skip"
        )
    lines.extend(
        [
            "",
            f"{'CHECK ID':<34} {'LAYER':<5} {'EXIT':<5} {'DURATION':<10} {'VERDICT':<7} COMMAND / TARGET",
            "-" * 118,
        ]
    )
    for check in report["checks"]:
        exit_text = "" if check["exit_code"] is None else str(check["exit_code"])
        lines.append(
            f"{truncate(str(check['id']), 34):<34} "
            f"{str(check['layer']):<5} "
            f"{exit_text:<5} "
            f"{str(check['duration_ms']) + 'ms':<10} "
            f"{str(check['verdict']):<7} "
            f"{truncate(str(check['command']) or str(check['target']), 60)}"
        )
    lines.extend(["", "Failures & Diagnostics", "-" * 118])
    failures = report["failures"]
    if not failures:
        lines.append("None.")
    for index, check in enumerate(failures, start=1):
        lines.append(f"{index}. [{check['id']}] layer {check['layer']} verdict {check['verdict']}")
        lines.append(f"   Target: {check['target']}")
        lines.append(f"   Command: {check['command']}")
        lines.append(f"   Exit: {check['exit_code']}  Duration: {check['duration_ms']} ms")
        lines.append(f"   Reason: {check['reason'] or 'check failed'}")
        lines.append(f"   Hint: {check['hint'] or 'Inspect the log for the captured command output.'}")
        stderr_text = str(check["stderr"]).strip()
        stdout_text = str(check["stdout"]).strip()
        if stderr_text:
            lines.append("   stderr:")
            lines.extend(f"     {line}" for line in stderr_text.splitlines())
        if stdout_text:
            lines.append("   stdout:")
            lines.extend(f"     {line}" for line in stdout_text.splitlines())
    lines.extend(["", "=========================================================", ""])
    return "\n".join(lines)


def main(argv: list[str]) -> int:
    """Dispatch the parse and report modes."""
    if len(argv) < 2:
        print("usage: verify-live-report.py parse <manifest>", file=sys.stderr)
        print("       verify-live-report.py report <checks-dir> <meta-file> [json-file]", file=sys.stderr)
        return 2
    mode = argv[1]
    if mode == "parse":
        if len(argv) < 3:
            print("usage: verify-live-report.py parse <manifest>", file=sys.stderr)
            return 2
        try:
            emit_manifest(Path(argv[2]))
        except (OSError, ValueError) as error:
            print(f"verify-live: cannot parse manifest: {error}", file=sys.stderr)
            return 2
        return 0
    if mode == "report":
        if len(argv) < 4:
            print("usage: verify-live-report.py report <checks-dir> <meta-file> [json-file]", file=sys.stderr)
            return 2
        json_path = Path(argv[4]) if len(argv) > 4 and argv[4] else None
        try:
            report = build_report(Path(argv[2]), Path(argv[3]))
        except (OSError, ValueError) as error:
            print(f"verify-live: cannot render debrief: {error}", file=sys.stderr)
            return 2
        if json_path is not None:
            try:
                json_path.write_text(
                    json.dumps(report, indent=2, sort_keys=True) + "\n",
                    encoding="utf-8",
                )
            except OSError as error:
                print(f"verify-live: cannot write JSON debrief: {error}", file=sys.stderr)
                return 2
        print(render_text(report))
        return 0
    print(f"verify-live: unknown report mode {mode}", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
