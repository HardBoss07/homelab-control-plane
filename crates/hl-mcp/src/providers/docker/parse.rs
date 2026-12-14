//! Parsing helpers for Docker CLI output.

pub(super) type PsLine<'a> = (&'a str, &'a str, &'a str, &'a str, &'a str);

pub(super) fn parse_ps_line(line: &str) -> Option<PsLine<'_>> {
    let mut fields = line.splitn(5, '|');
    let id = fields.next()?.trim();
    let names = fields.next()?.trim();
    let state = fields.next()?.trim();
    let status = fields.next()?.trim();
    let project = fields.next()?.trim();
    if id.is_empty() || names.is_empty() || project.is_empty() {
        return None;
    }
    let name = names.split(',').next().unwrap_or(names).trim();
    Some((id, name, state, status, project))
}

pub(super) fn parse_stats_output(text: &str) -> Vec<(String, (f64, u64))> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.splitn(3, '|');
            let id = fields.next()?.trim().to_owned();
            let cpu = parse_cpu_percent(fields.next()?).unwrap_or(0.0);
            let memory = parse_memory_bytes(fields.next()?);
            Some((id, (cpu, memory)))
        })
        .collect()
}

/// Parses a Docker CPU percentage such as `12.34%`.
#[must_use]
pub fn parse_cpu_percent(text: &str) -> Option<f64> {
    text.trim().trim_end_matches('%').parse::<f64>().ok()
}

/// Parses the first half of a Docker memory pair such as `12.5MiB / 2GiB`.
#[must_use]
pub fn parse_memory_bytes(text: &str) -> u64 {
    let usage = text.split('/').next().unwrap_or(text).trim();
    let split = usage
        .find(|character: char| !character.is_ascii_digit() && character != '.')
        .unwrap_or(usage.len());
    let Ok(number) = usage[..split].parse::<f64>() else {
        return 0;
    };
    let factor = match usage[split..].trim() {
        "kB" | "KB" => 1_000.0,
        "KiB" => 1_024.0,
        "MB" => 1_000_000.0,
        "MiB" => 1_048_576.0,
        "GB" => 1_000_000_000.0,
        "GiB" => 1_073_741_824.0,
        "TB" => 1_000_000_000_000.0,
        "TiB" => 1_099_511_627_776.0,
        _ => 1.0,
    };
    (number * factor).round() as u64
}

pub(super) fn health_from_status(status: &str) -> Option<String> {
    ["healthy", "unhealthy", "starting"]
        .into_iter()
        .find(|label| status.contains(&format!("({label})")))
        .map(str::to_owned)
}
