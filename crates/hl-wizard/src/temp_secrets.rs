//! Encrypted temporary credential persistence for resumable init journals.

use std::collections::BTreeMap;

use hl_core::PathLayout;
use hl_secrets::{decrypt_with_identity, encrypt_with_identity, load_identity};
use zeroize::Zeroizing;

use crate::data::{FlowData, wrap_secrets};
use crate::error::{WizardError, WizardResult};
use crate::session::WizardSession;

pub(crate) fn persist(layout: &PathLayout, session: &mut WizardSession) -> WizardResult<()> {
    let FlowData::InitNode(data) = &mut session.data else {
        return Ok(());
    };
    let Ok(identity) = load_identity(layout) else {
        if !data.cloudflare_credentials.is_empty() {
            data.cloudflare_credentials_ciphertext = None;
        }
        if data.tunnel_credentials.is_some() {
            data.tunnel_credentials_ciphertext = None;
        }
        return Ok(());
    };
    if !data.cloudflare_credentials.is_empty() {
        let mut plain = BTreeMap::new();
        for (key, value) in &data.cloudflare_credentials {
            plain.insert(key.as_str(), value.as_str());
        }
        let bytes = Zeroizing::new(serde_json::to_vec(&plain)?);
        let ciphertext = encrypt_with_identity(&identity, &bytes)?;
        data.cloudflare_credentials_ciphertext = Some(armored_string(ciphertext)?);
    }
    if let Some(credentials) = data.tunnel_credentials.as_deref() {
        let ciphertext = encrypt_with_identity(&identity, credentials.as_bytes())?;
        data.tunnel_credentials_ciphertext = Some(armored_string(ciphertext)?);
    }
    Ok(())
}

pub(crate) fn restore(layout: &PathLayout, session: &mut WizardSession) {
    let Ok(identity) = load_identity(layout) else {
        return;
    };
    let FlowData::InitNode(data) = &mut session.data else {
        return;
    };
    if let Some(ciphertext) = data.cloudflare_credentials_ciphertext.as_deref() {
        let restored = decrypt_with_identity(&identity, ciphertext.as_bytes())
            .ok()
            .and_then(|plain| serde_json::from_slice::<BTreeMap<String, String>>(&plain).ok());
        match restored {
            Some(values) => data.cloudflare_credentials = wrap_secrets(values),
            None => {
                // Clear unreadable ciphertext so callers detect missing credentials and prompt again.
                data.cloudflare_credentials_ciphertext = None;
            }
        }
    }
    if let Some(ciphertext) = data.tunnel_credentials_ciphertext.as_deref() {
        let restored = decrypt_with_identity(&identity, ciphertext.as_bytes())
            .ok()
            .and_then(|plain| String::from_utf8(plain.to_vec()).ok())
            .map(Zeroizing::new);
        match restored {
            Some(credentials) => data.tunnel_credentials = Some(credentials),
            None => {
                // Clear unreadable ciphertext so callers detect missing credentials and prompt again.
                data.tunnel_credentials_ciphertext = None;
            }
        }
    }
}

fn armored_string(bytes: Vec<u8>) -> WizardResult<String> {
    String::from_utf8(bytes).map_err(|error| {
        WizardError::Validation(format!("encrypted credentials are not UTF-8: {error}"))
    })
}
