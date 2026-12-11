use std::collections::VecDeque;

use anyhow::{Result, bail};
use hl_cli::commands::init;
use hl_secrets::VaultIdentity;
use homelab_tests::TestEnv;
use zeroize::Zeroizing;

pub enum Reply {
    Text(String),
    Password(String),
    Select(usize),
    Multi(Vec<usize>),
    Confirm(bool),
}

#[derive(Default)]
pub struct ScriptedPrompt {
    responses: VecDeque<Reply>,
    messages: Vec<String>,
}

impl ScriptedPrompt {
    pub fn new(responses: Vec<Reply>) -> Self {
        Self {
            responses: responses.into(),
            messages: Vec::new(),
        }
    }

    fn next(&mut self) -> Result<Reply> {
        self.responses
            .pop_front()
            .ok_or_else(|| anyhow::anyhow!("scripted prompt ran out of responses"))
    }

    pub fn messages(&self) -> String {
        self.messages.join("\n")
    }
}

impl hl_cli::prompts::Prompt for ScriptedPrompt {
    fn text(&mut self, label: &str, _default: Option<&str>) -> Result<String> {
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

pub fn init_script() -> ScriptedPrompt {
    ScriptedPrompt::new(vec![
        Reply::Text("node-01".into()),
        Reply::Text("example.com".into()),
        Reply::Text("100.64.0.10".into()),
        Reply::Confirm(true),
        Reply::Text("local:/repo".into()),
        Reply::Password("restic-pass".into()),
    ])
}

pub fn add_script() -> ScriptedPrompt {
    ScriptedPrompt::new(vec![
        Reply::Select(1),
        Reply::Text("media".into()),
        Reply::Text("jellyfin".into()),
        Reply::Multi(vec![0]),
        Reply::Select(0),
        Reply::Select(2),
        Reply::Text("media".into()),
        Reply::Confirm(false),
        Reply::Multi(vec![0]),
        Reply::Text(String::new()),
        Reply::Confirm(true),
    ])
}

pub fn initialized() -> Result<(TestEnv, VaultIdentity)> {
    let env = TestEnv::new()?;
    let mut prompt = init_script();
    init::run(env.layout(), &mut prompt)?;
    let identity = hl_cli::identity::load_identity(env.layout())?;
    Ok((env, identity))
}
