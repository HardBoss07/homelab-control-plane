//! Dockerfile `USER` directive parsing.

use anyhow::Result;
use hl_inspect::{parse_dockerfile_str, parse_user};

#[test]
fn dockerfile_parser_extracts_numeric_and_named_user() -> Result<()> {
    let numeric = "FROM debian\nUSER 1000:2000\nCMD [\"app\"]\n";
    let parsed = parse_user(numeric).expect("numeric user");
    assert_eq!(parsed.uid, 1000);
    assert_eq!(parsed.gid, Some(2000));

    let named = "FROM debian\nUSER www-data\n";
    let parsed = parse_user(named).expect("named user");
    assert_eq!(parsed.uid, 33);
    assert_eq!(parsed.gid, None);

    let postgres = "FROM postgres:16\nUSER postgres:postgres\n";
    let parsed = parse_user(postgres).expect("postgres user");
    assert_eq!(parsed.uid, 999);
    assert_eq!(parsed.gid, Some(999));

    assert!(parse_user("FROM alpine\nUSER mystery-user\n").is_none());
    let inspected = parse_dockerfile_str(numeric)?;
    assert_eq!(inspected.services[0].user.map(|user| user.uid), Some(1000));
    Ok(())
}

#[test]
fn dockerfile_parser_resets_user_across_stages_and_maps_root() -> Result<()> {
    let multi_stage = "FROM rust:1 AS build\nUSER 1000:1000\nRUN cargo build\nFROM debian\nCOPY --from=build /app /app\n";
    assert_eq!(parse_user(multi_stage), None);

    assert_eq!(
        parse_user("FROM debian\nUSER root\n"),
        Some(hl_inspect::ContainerUser { uid: 0, gid: None })
    );
    Ok(())
}
