//! Subscription URLs live in the Windows Credential Manager, never in
//! `state.json`.
//!
//! The keyring entry name is the subscription id, the service name is fixed.

use anyhow::{Context, Result};

/// Service name shown in the Credential Manager UI.
const SERVICE: &str = "com.slapick.vpn";

fn entry(subscription_id: &str) -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, subscription_id)
        .with_context(|| format!("cannot open credential entry for {subscription_id}"))
}

/// Stores (or replaces) the URL of a subscription.
pub fn set_url(subscription_id: &str, url: &str) -> Result<()> {
    entry(subscription_id)?
        .set_password(url)
        .context("cannot write the subscription URL to the Credential Manager")
}

/// Reads the URL of a subscription.
///
/// A missing entry is reported as `Ok(None)`: the user may have removed it
/// through the Windows UI, which must not crash the app.
pub fn get_url(subscription_id: &str) -> Result<Option<String>> {
    match entry(subscription_id)?.get_password() {
        Ok(url) if !url.trim().is_empty() => Ok(Some(url)),
        Ok(_) => Ok(None),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(err) => Err(anyhow::Error::new(err))
            .context("cannot read the subscription URL from the Credential Manager"),
    }
}

/// Removes the stored URL. Missing entries are ignored.
pub fn delete_url(subscription_id: &str) -> Result<()> {
    match entry(subscription_id)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(err) => Err(anyhow::Error::new(err))
            .context("cannot delete the subscription URL from the Credential Manager"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The Credential Manager is a machine-wide resource; the test only checks
    // that a round-trip works and cleans up after itself.
    #[test]
    fn roundtrip() {
        let id = format!("test-{}", uuid::Uuid::new_v4());
        set_url(&id, "https://example.com/sub?token=1").unwrap();
        assert_eq!(
            get_url(&id).unwrap().as_deref(),
            Some("https://example.com/sub?token=1")
        );
        delete_url(&id).unwrap();
        assert_eq!(get_url(&id).unwrap(), None);
    }
}
