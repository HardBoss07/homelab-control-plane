//! Shell hook tokenization with command-position tracking past wrappers.

/// Splits a shell hook into unquoted command words, ignoring comments and
/// text inside single or double quotes so data strings do not alter routing.
pub(super) fn command_tokens(hook: &str) -> Vec<(String, bool)> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut chars = hook.chars().peekable();
    let mut quote: Option<char> = None;
    let mut state = TokenState::at_command();
    while let Some(character) = chars.next() {
        match quote {
            Some(active) => {
                if character == active {
                    quote = None;
                } else if character == '\\' && active == '"' {
                    let _ = chars.next();
                }
            }
            None => match character {
                '\'' | '"' => {
                    state.flush(&mut tokens, &mut current);
                    quote = Some(character);
                }
                '#' => {
                    state.flush(&mut tokens, &mut current);
                    while let Some(next) = chars.peek() {
                        if *next == '\n' {
                            break;
                        }
                        chars.next();
                    }
                }
                '\\' => {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                }
                ';' | '|' | '&' | '(' | ')' | '`' | '\n' => {
                    state.flush(&mut tokens, &mut current);
                    state = TokenState::at_command();
                }
                value if value.is_whitespace() => {
                    state.flush(&mut tokens, &mut current);
                }
                value => current.push(value),
            },
        }
    }
    state.flush(&mut tokens, &mut current);
    tokens
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wrapper {
    Sudo,
    Env,
    Command,
    Exec,
    Nohup,
}

struct TokenState {
    at_command: bool,
    wrapper: Option<Wrapper>,
    flags_done: bool,
    skip_value: bool,
}

impl TokenState {
    const fn at_command() -> Self {
        Self {
            at_command: true,
            wrapper: None,
            flags_done: false,
            skip_value: false,
        }
    }

    fn flush(&mut self, tokens: &mut Vec<(String, bool)>, current: &mut String) {
        if current.is_empty() {
            return;
        }
        let token = std::mem::take(current);
        let command = self.classify(&token);
        tokens.push((token, command));
    }

    fn classify(&mut self, token: &str) -> bool {
        if !self.at_command {
            return false;
        }
        if self.skip_value {
            self.skip_value = false;
            return false;
        }
        if is_env_assignment(token) {
            return false;
        }
        if let Some(wrapper) = self.wrapper {
            if !self.flags_done {
                if token == "--" {
                    self.flags_done = true;
                    return false;
                }
                if token.starts_with('-') {
                    if wrapper == Wrapper::Command && matches!(token, "-v" | "-V") {
                        self.at_command = false;
                        return false;
                    }
                    if takes_separate_value(wrapper, token) {
                        self.skip_value = true;
                    }
                    return false;
                }
                self.flags_done = true;
            }
            if let Some(next) = wrapper_kind(token) {
                self.wrapper = Some(next);
                self.flags_done = false;
                return false;
            }
            self.at_command = false;
            self.wrapper = None;
            return true;
        }
        if let Some(wrapper) = wrapper_kind(token) {
            self.wrapper = Some(wrapper);
            return false;
        }
        self.at_command = false;
        true
    }
}

fn wrapper_kind(token: &str) -> Option<Wrapper> {
    match token.rsplit('/').next().unwrap_or(token) {
        "sudo" => Some(Wrapper::Sudo),
        "env" => Some(Wrapper::Env),
        "command" => Some(Wrapper::Command),
        "exec" => Some(Wrapper::Exec),
        "nohup" => Some(Wrapper::Nohup),
        _ => None,
    }
}

fn takes_separate_value(wrapper: Wrapper, token: &str) -> bool {
    let flags: &[&str] = match wrapper {
        Wrapper::Sudo => &[
            "-u",
            "-g",
            "-C",
            "-D",
            "-h",
            "-p",
            "-r",
            "-t",
            "-T",
            "-U",
            "-R",
            "-c",
            "--user",
            "--group",
            "--host",
            "--prompt",
            "--chdir",
            "--role",
            "--type",
            "--other-user",
        ],
        Wrapper::Env => &["-u", "-C", "-S", "--unset", "--chdir", "--split-string"],
        Wrapper::Exec => &["-a"],
        Wrapper::Command | Wrapper::Nohup => &[],
    };
    flags.contains(&token)
}

fn is_env_assignment(token: &str) -> bool {
    let Some((name, _)) = token.split_once('=') else {
        return false;
    };
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}
