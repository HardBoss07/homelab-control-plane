//! Wipe planning against a realistic tree and idempotent partial setups.

use anyhow::Result;
use hl_cli::wipe::{
    self, ManagedProject, PreservedKind, StackOrigin, WipeOptions, build_plan, execute,
};
use hl_core::PathLayout;
use homelab_tests::TestEnv;
use tempfile::TempDir;

use super::common::{MANIFEST, MockHost, populated_tree};

#[test]
fn plan_lists_targets_and_preserves_deploy() -> Result<()> {
    let env = TestEnv::new()?;
    populated_tree(env.layout().root())?;
    let root = env.layout().root().to_path_buf();
    let host = MockHost {
        managed: vec![ManagedProject {
            project: "custom".to_owned(),
            files: vec![root.join("runtime/stacks/custom/compose.yml")],
        }],
        attachments: vec![
            "traefik".to_owned(),
            "cloudflared".to_owned(),
            "nextcloud-app-1".to_owned(),
        ],
        containers: [("nextcloud".to_owned(), vec!["nextcloud-app-1".to_owned()])].into(),
        ..MockHost::default()
    };

    let plan = build_plan(env.layout(), &WipeOptions::default(), &host)?;

    assert_eq!(plan.confirmation_phrase, "WIPE node-a");
    assert!(plan.preserved_items.iter().any(|item| {
        item.kind == PreservedKind::DeployDir
            && item.path.as_deref() == Some(root.join("deploy").as_path())
    }));
    assert!(
        plan.preserved_items.iter().any(|item| {
            item.kind == PreservedKind::UserGroup && item.label.contains("homelab")
        })
    );
    for name in [
        "config", "secrets", "runtime", "sources", "data", "logs", "staging", "backups",
    ] {
        let path = root.join(name);
        assert!(
            plan.paths_to_delete.contains(&path),
            "missing {name} in {:?}",
            plan.paths_to_delete
        );
    }
    assert!(!plan.paths_to_delete.contains(&root));
    assert!(
        !plan
            .paths_to_delete
            .iter()
            .any(|path| path.starts_with(root.join("deploy")))
    );

    let projects = plan
        .docker_stacks
        .iter()
        .map(|stack| (stack.project.as_str(), stack.origin))
        .collect::<Vec<_>>();
    assert!(projects.contains(&("nextcloud", StackOrigin::Manifest)));
    assert!(projects.contains(&("core-ingress", StackOrigin::CoreIngress)));
    assert!(projects.contains(&("custom", StackOrigin::Labeled)));
    let nextcloud = plan
        .docker_stacks
        .iter()
        .find(|stack| stack.project == "nextcloud")
        .expect("nextcloud plan entry");
    assert_eq!(nextcloud.containers, vec!["nextcloud-app-1".to_owned()]);

    assert!(plan.network.remove);
    assert!(
        plan.external_warnings
            .iter()
            .any(|warning| warning.contains("Cloudflare"))
    );
    assert!(
        plan.external_warnings
            .iter()
            .any(|warning| warning.contains("RESTIC_REPOSITORY"))
    );
    assert!(!plan.include_volumes);
    Ok(())
}

#[test]
fn network_is_kept_with_reason_when_unrelated_container_attached() -> Result<()> {
    let env = TestEnv::new()?;
    populated_tree(env.layout().root())?;
    let host = MockHost {
        attachments: vec!["traefik".to_owned(), "unrelated-db".to_owned()],
        ..MockHost::default()
    };

    let plan = build_plan(env.layout(), &WipeOptions::default(), &host)?;

    assert!(!plan.network.remove);
    assert_eq!(plan.network.attachments, vec!["unrelated-db".to_owned()]);
    assert!(plan.network.reason.contains("unrelated-db"));
    Ok(())
}

#[test]
fn prefix_named_unrelated_container_keeps_network() -> Result<()> {
    let env = TestEnv::new()?;
    populated_tree(env.layout().root())?;
    let host = MockHost {
        attachments: vec!["nextcloud-other".to_owned(), "nextcloud_debug".to_owned()],
        containers: [("nextcloud".to_owned(), vec!["nextcloud-app-1".to_owned()])].into(),
        ..MockHost::default()
    };

    let plan = build_plan(env.layout(), &WipeOptions::default(), &host)?;

    assert!(!plan.network.remove);
    assert_eq!(
        plan.network.attachments,
        vec!["nextcloud-other".to_owned(), "nextcloud_debug".to_owned()]
    );
    Ok(())
}

#[test]
fn plan_is_idempotent_for_a_partial_setup() -> Result<()> {
    let temp = TempDir::new()?;
    let layout = PathLayout::new(temp.path());
    std::fs::create_dir_all(layout.config_dir())?;
    std::fs::write(layout.manifest_path(), MANIFEST)?;
    std::fs::create_dir_all(temp.path().join("deploy/core-ingress"))?;

    let mut host = MockHost::default();
    let plan = build_plan(&layout, &WipeOptions::default(), &host)?;
    assert!(plan.paths_to_delete.contains(&layout.config_dir()));
    assert!(!plan.paths_to_delete.contains(&layout.secrets_dir()));

    let options = WipeOptions {
        confirm: Some(plan.confirmation_phrase.clone()),
        acknowledged: true,
        ..WipeOptions::default()
    };
    let report = execute(&plan, &options, &mut host)?;
    assert!(report.failures.is_empty(), "{:?}", report.failures);
    assert!(!layout.config_dir().exists());
    assert!(temp.path().join("deploy/core-ingress").exists());

    let second = build_plan(&layout, &WipeOptions::default(), &host)?;
    assert!(second.is_empty());
    let options = WipeOptions {
        confirm: Some(second.confirmation_phrase.clone()),
        acknowledged: true,
        ..WipeOptions::default()
    };
    let report = execute(&second, &options, &mut host)?;
    assert!(report.failures.is_empty(), "{:?}", report.failures);
    Ok(())
}

#[test]
fn include_volumes_only_passes_dash_v_when_requested() -> Result<()> {
    let env = TestEnv::new()?;
    populated_tree(env.layout().root())?;
    let mut host = MockHost::default();

    let plan = build_plan(env.layout(), &WipeOptions::default(), &host)?;
    assert!(!plan.include_volumes);
    let options = WipeOptions {
        confirm: Some(plan.confirmation_phrase.clone()),
        acknowledged: true,
        ..WipeOptions::default()
    };
    execute(&plan, &options, &mut host)?;
    assert!(host.volume_flags.iter().all(|flag| !flag));

    host.volume_flags.clear();
    let options = WipeOptions {
        include_volumes: true,
        ..options
    };
    let plan = build_plan(env.layout(), &options, &host)?;
    assert!(plan.include_volumes);
    let options = WipeOptions {
        confirm: Some(plan.confirmation_phrase.clone()),
        ..options
    };
    execute(&plan, &options, &mut host)?;
    assert!(!host.volume_flags.is_empty());
    assert!(host.volume_flags.iter().all(|flag| *flag));
    Ok(())
}

#[tokio::test]
async fn dry_run_makes_no_mutations() -> Result<()> {
    let env = TestEnv::new()?;
    populated_tree(env.layout().root())?;
    let root = env.layout().root().to_path_buf();
    let mut host = MockHost::default();
    let mut prompt = super::common::TestPrompt::interactive();
    let options = WipeOptions {
        dry_run: true,
        ..WipeOptions::default()
    };

    let report = wipe::run(env.layout(), &mut prompt, options, &mut host).await?;

    assert!(report.dry_run);
    assert!(host.mutations.is_empty());
    assert!(root.join("config/homelab.toml").exists());
    assert!(root.join("data/core-ingress/letsencrypt").exists());
    assert!(prompt.messages.iter().any(|line| line.contains("Dry run")));
    Ok(())
}
