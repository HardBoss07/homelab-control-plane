use std::collections::VecDeque;

use anyhow::{Result, bail};
use hl_secrets::VaultIdentity;
use hl_wizard::{WizardEngine, WizardEvent};
use homelab_tests::TestEnv;
use zeroize::Zeroizing;

pub enum Reply {
    Text(String),
    Password(String),
    Select(usize),
    Multi(Vec<usize>),
    Confirm(bool),
}

pub struct ScriptedPrompt {
    responses: VecDeque<Reply>,
    messages: Vec<String>,
    text_calls: Vec<(String, Option<String>)>,
    confirm_labels: Vec<String>,
    interactive: bool,
}

impl Default for ScriptedPrompt {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl ScriptedPrompt {
    pub fn new(responses: Vec<Reply>) -> Self {
        Self {
            responses: responses.into(),
            messages: Vec::new(),
            text_calls: Vec::new(),
            confirm_labels: Vec::new(),
            interactive: true,
        }
    }

    pub fn new_non_interactive(responses: Vec<Reply>) -> Self {
        let mut prompt = Self::new(responses);
        prompt.interactive = false;
        prompt
    }

    fn next(&mut self) -> Result<Reply> {
        self.responses
            .pop_front()
            .ok_or_else(|| anyhow::anyhow!("scripted prompt ran out of responses"))
    }

    pub fn messages(&self) -> String {
        self.messages.join("\n")
    }

    pub fn default_for(&self, label_prefix: &str) -> Option<String> {
        self.text_calls
            .iter()
            .find(|(label, _)| label.starts_with(label_prefix))
            .and_then(|(_, default)| default.clone())
    }

    pub fn confirm_labels(&self) -> &[String] {
        &self.confirm_labels
    }
}

impl hl_cli::prompts::Prompt for ScriptedPrompt {
    fn is_interactive(&self) -> bool {
        self.interactive
    }

    fn text(&mut self, label: &str, default: Option<&str>) -> Result<String> {
        self.text_calls
            .push((label.to_owned(), default.map(str::to_owned)));
        match self.next()? {
            Reply::Text(value) => Ok(value),
            _ => bail!("expected text for {label}"),
        }
    }

    fn prefilled_text(&mut self, label: &str, initial: &str) -> Result<String> {
        self.text_calls
            .push((label.to_owned(), Some(initial.to_owned())));
        match self.next()? {
            Reply::Text(value) => Ok(value),
            _ => bail!("expected text for {label}"),
        }
    }

    fn password(&mut self, label: &str) -> Result<Zeroizing<String>> {
        match self.next()? {
            Reply::Password(value) => Ok(Zeroizing::new(value)),
            _ => bail!("expected password for {label}"),
        }
    }

    fn select(&mut self, label: &str, options: &[String]) -> Result<usize> {
        let index = match self.next()? {
            Reply::Select(index) => index,
            _ => bail!("expected select for {label}"),
        };
        if index >= options.len() {
            bail!("scripted index {index} is outside {label}");
        }
        Ok(index)
    }

    fn multi_select(&mut self, label: &str, options: &[String]) -> Result<Vec<usize>> {
        let indexes = match self.next()? {
            Reply::Multi(indexes) => indexes,
            _ => bail!("expected multi-select for {label}"),
        };
        if indexes.iter().any(|index| *index >= options.len()) {
            bail!("scripted multi-select is outside {label}");
        }
        Ok(indexes)
    }

    fn confirm(&mut self, label: &str) -> Result<bool> {
        self.confirm_labels.push(label.to_owned());
        match self.next()? {
            Reply::Confirm(value) => Ok(value),
            _ => bail!("expected confirm for {label}"),
        }
    }

    fn message(&mut self, text: &str) -> Result<()> {
        self.messages.push(text.to_owned());
        Ok(())
    }
}

pub fn add_script() -> ScriptedPrompt {
    ScriptedPrompt::new(vec![
        Reply::Select(1),
        Reply::Select(1),
        Reply::Text("media".into()),
        Reply::Multi(vec![0]),
        Reply::Select(0),
        Reply::Confirm(true),
        Reply::Select(2),
        Reply::Text("media".into()),
        Reply::Confirm(true),
        Reply::Text(String::new()),
        Reply::Confirm(true),
        Reply::Multi(vec![0]),
        Reply::Text(String::new()),
        Reply::Text(String::new()),
        Reply::Confirm(true),
        Reply::Confirm(false),
        Reply::Confirm(true),
        Reply::Confirm(false),
    ])
}

pub fn initialized() -> Result<(TestEnv, VaultIdentity)> {
    // The fixture seeds fake Cloudflare credentials so command flows reach
    // the sync path. Disable remote sync first so no test ever issues a
    // live Cloudflare API request.
    hl_cli::commands::ingress_sync::disable_remote_sync();
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    let mut engine = WizardEngine::start_init(layout.clone(), "init-test", 1_700_000_000)?;
    let events = [
        WizardEvent::HostPrerequisitesVerified { verified: true },
        WizardEvent::MasterKeyConfirmed { confirmed: true },
        WizardEvent::NodeIdentity {
            name: "node-01".into(),
        },
        WizardEvent::RootDomain {
            domain: "example.com".into(),
        },
        WizardEvent::TailscaleIp {
            ip: "100.64.0.10".into(),
        },
        WizardEvent::CloudflareCredentials {
            secrets: std::collections::BTreeMap::from([
                ("CF_API_TOKEN".to_owned(), "token".to_owned()),
                ("CF_ACCOUNT_ID".to_owned(), "account".to_owned()),
                ("CF_ZONE_ID".to_owned(), "zone".to_owned()),
            ]),
            verified: true,
        },
        WizardEvent::TunnelConfigured {
            tunnel_id: "tunnel-123".to_owned(),
            credentials_json: zeroize::Zeroizing::new(
                r#"{"AccountTag":"account","TunnelSecret":"secret","TunnelID":"tunnel-123"}"#
                    .to_owned(),
            ),
        },
        WizardEvent::TotpEnrollment {
            seed: vec![7_u8; 20],
            verification_code: hl_secrets::TotpSeed::from_slice(&[7_u8; 20])?.generate_code(
                hl_wizard::TOTP_ISSUER,
                hl_wizard::TOTP_ACCOUNT,
                1_700_000_000,
            )?,
            unix_time: 1_700_000_000,
        },
        WizardEvent::AdminCredentials {
            secrets: std::collections::BTreeMap::from([(
                "RESTIC_PASSWORD".to_owned(),
                "restic-pass".to_owned(),
            )]),
            restic_repository: Some("local:/repo".to_owned()),
        },
        WizardEvent::AccessEmails {
            emails: vec!["ops@example.com".to_owned()],
        },
    ];
    for event in events {
        engine.apply(event, None)?;
    }
    engine.commit(&identity)?;
    Ok((env, identity))
}
