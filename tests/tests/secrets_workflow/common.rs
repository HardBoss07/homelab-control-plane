use hl_secrets::VaultData;

pub const NOW: u64 = 1_700_000_000;

pub fn mutate_code(code: &str) -> String {
    let mut characters: Vec<char> = code.chars().collect();
    if let Some(first) = characters.first_mut() {
        *first = if *first == '0' { '1' } else { '0' };
    }
    characters.into_iter().collect()
}

pub fn sample_vault() -> VaultData {
    let mut vault = VaultData::new();
    vault.set_admin("cf_api_token", "admin-token");
    vault.set_stack_secret("web_app", "DATABASE_URL", "postgres://user:pass@db/app");
    vault.set_stack_secret("web_app", "JWT_SECRET", "jwt-value");
    vault.set_stack_secret("other", "OTHER_SECRET", "other-value");
    vault
}
