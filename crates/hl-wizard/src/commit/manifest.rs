use std::collections::BTreeMap;

use hl_core::{
    BackupConfig, BuildMode, DEFAULT_CF_ACCOUNT_ID_KEY, DEFAULT_CF_API_TOKEN_KEY,
    DEFAULT_CF_TUNNEL_ID_KEY, DEFAULT_CF_ZONE_ID_KEY, DEFAULT_RECONCILE_INTERVAL_SECS,
    IngressConfig, Manifest, NodeConfig, PROXY_NETWORK, RouteConfig, SourceType, StackBackupConfig,
    StackConfig, UpdatePolicy,
};

use crate::data::{AddStackData, NodeInitData};
use crate::error::{WizardError, WizardResult};

pub fn build_init_manifest(data: &NodeInitData) -> WizardResult<Manifest> {
    let node = NodeConfig {
        name: require(&data.node_name, "node name")?.to_owned(),
        domain: require(&data.root_domain, "root domain")?.to_owned(),
        tailscale_ip: require(&data.tailscale_ip, "Tailscale IP")?.to_owned(),
        proxy_network: PROXY_NETWORK.to_owned(),
        proxy_cidr: None,
    };

    let backup = data.restic_repository.as_ref().map(|_| BackupConfig {
        enabled: true,
        repository_key: "RESTIC_REPOSITORY".to_owned(),
        password_key: "RESTIC_PASSWORD".to_owned(),
        schedule: "0 3 * * *".to_owned(),
        keep_daily: 7,
        keep_weekly: 4,
        keep_monthly: 6,
    });

    let manifest = Manifest {
        node,
        ingress: IngressConfig {
            provider: "cloudflare".to_owned(),
            cf_api_token_key: DEFAULT_CF_API_TOKEN_KEY.to_owned(),
            cf_account_id_key: DEFAULT_CF_ACCOUNT_ID_KEY.to_owned(),
            cf_zone_id_key: DEFAULT_CF_ZONE_ID_KEY.to_owned(),
            cf_tunnel_id_key: DEFAULT_CF_TUNNEL_ID_KEY.to_owned(),
            admin_subdomain: "control".into(),
            reconcile_interval_secs: DEFAULT_RECONCILE_INTERVAL_SECS,
            access_emails: data.access_emails.clone(),
        },
        backup,
        stacks: BTreeMap::new(),
    };
    manifest.validate()?;
    Ok(manifest)
}

pub fn build_stack_config(data: &AddStackData) -> WizardResult<StackConfig> {
    let source_type = data
        .source_type
        .ok_or_else(|| WizardError::Validation("source type is missing".into()))?;
    let location = require(&data.location, "source location")?.to_owned();
    let build_mode = data
        .build_mode
        .ok_or_else(|| WizardError::Validation("build mode is missing".into()))?;

    let service = data
        .selected_services
        .first()
        .ok_or_else(|| WizardError::Validation("no service was selected".into()))?
        .clone();

    let (repo, preset, image) = match source_type {
        SourceType::Git => (Some(location), None, None),
        SourceType::Preset => {
            let image = data.inspected.as_ref().and_then(|inspected| {
                inspected
                    .services
                    .iter()
                    .find(|candidate| candidate.name == service)
                    .or_else(|| inspected.services.first())
                    .and_then(|candidate| candidate.image.clone())
            });
            (None, Some(location), image)
        }
        SourceType::Image => (None, None, Some(location)),
    };

    let exposure = data
        .exposure
        .ok_or_else(|| WizardError::Validation("exposure tier is missing".into()))?;
    let port = data
        .published_port
        .ok_or_else(|| WizardError::Validation("published port is missing".into()))?;
    let route = RouteConfig {
        subdomain: data.subdomain.clone().unwrap_or_default(),
        path_prefix: None,
        priority: None,
        exposure,
        service,
        port,
    };

    let stack = StackConfig {
        source_type,
        repo,
        branch: data.branch.clone(),
        preset,
        image,
        build_mode,
        auto_deploy: data.auto_deploy.unwrap_or(false),
        bypass_under_attack: false,
        secrets: data.secrets.keys().cloned().collect(),
        volumes: data.volumes.clone(),
        routes: vec![route],
        backup: data.backup_hook.as_ref().map(|hook| StackBackupConfig {
            pre_hook: Some(hook.clone()),
        }),
        update: UpdatePolicy::default(),
    };

    validate_build_mode(&stack)?;
    validate_stack(&stack)?;
    Ok(stack)
}

fn validate_build_mode(stack: &StackConfig) -> WizardResult<()> {
    if stack.source_type == SourceType::Image && stack.build_mode != BuildMode::Image {
        return Err(WizardError::Validation(
            "image sources must use the image build mode".into(),
        ));
    }
    if stack.source_type == SourceType::Git && stack.build_mode == BuildMode::Image {
        return Err(WizardError::Validation(
            "Git sources cannot use the image build mode".into(),
        ));
    }
    Ok(())
}

fn validate_stack(stack: &StackConfig) -> WizardResult<()> {
    if matches!(stack.build_mode, BuildMode::Image)
        && stack.image.as_deref().unwrap_or("").is_empty()
    {
        return Err(WizardError::Validation(
            "image build mode requires an image reference".into(),
        ));
    }
    Ok(())
}

fn require<'a>(value: &'a Option<String>, field: &str) -> WizardResult<&'a str> {
    value
        .as_deref()
        .filter(|text| !text.trim().is_empty())
        .ok_or_else(|| WizardError::Validation(format!("{field} is missing")))
}
