//! Best-effort kill switch built on Windows Firewall.
//!
//! This is deliberately a *thin* wrapper around `netsh advfirewall`: the MVP
//! does not ship a kernel driver or a WFP callout. Consequences (documented in
//! the README):
//!
//! * the block rule is global (all profiles, all applications) except for the
//!   sing-box binary and the loopback addresses;
//! * it needs an elevated process, otherwise Windows refuses the change;
//! * rules survive a crash, which is the point - but also means a leftover rule
//!   can block the machine if the client never runs again. The client removes
//!   stale rules on start-up.

use std::path::Path;

use tokio::process::Command;

use crate::backend::{BackendError, Result};

/// Name of the outbound block rule.
pub const BLOCK_RULE: &str = "VpnClient KillSwitch (block)";
/// Name of the exception rule for the core binary.
pub const ALLOW_RULE: &str = "VpnClient KillSwitch (allow core)";

async fn netsh(args: &[String]) -> Result<String> {
    let output = Command::new("netsh")
        .args(args)
        .output()
        .await
        .map_err(|err| BackendError::Firewall(format!("cannot run netsh: {err}")))?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    if output.status.success() {
        Ok(stdout)
    } else {
        Err(BackendError::Firewall(format!(
            "netsh {} failed: {}",
            args.join(" "),
            if stderr.trim().is_empty() {
                stdout.trim().to_string()
            } else {
                stderr.trim().to_string()
            }
        )))
    }
}

fn rule_args(action: &str, name: &str, extra: &[&str]) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "advfirewall".into(),
        "firewall".into(),
        action.into(),
        "rule".into(),
        format!("name={name}"),
        "dir=out".into(),
        "enable=yes".into(),
        "profile=any".into(),
    ];
    args.extend(extra.iter().map(|value| (*value).to_string()));
    args
}

/// Enables the kill switch: block all outbound traffic except the core binary.
///
/// Must run elevated. Returns [`BackendError::Firewall`] otherwise.
pub async fn enable(core_binary: &Path) -> Result<()> {
    // Remove stale rules first: `netsh add` silently allows duplicates and a
    // second identical rule is harmless but confusing in the firewall UI.
    let _ = disable().await;

    let block = rule_args("add", BLOCK_RULE, &["action=block"]);
    netsh(&block).await?;

    let binary = core_binary.to_string_lossy().to_string();
    let allow = rule_args(
        "add",
        ALLOW_RULE,
        &["action=allow", &format!("program={binary}")],
    );
    netsh(&allow).await?;
    Ok(())
}

/// Removes every kill switch rule. Never fails when the rules are absent.
pub async fn disable() -> Result<()> {
    for name in [BLOCK_RULE, ALLOW_RULE] {
        let args = vec![
            "advfirewall".to_string(),
            "firewall".to_string(),
            "delete".to_string(),
            "rule".to_string(),
            format!("name={name}"),
        ];
        let _ = netsh(&args).await;
    }
    Ok(())
}

/// Whether the block rule currently exists.
pub async fn is_enabled() -> bool {
    let args = vec![
        "advfirewall".to_string(),
        "firewall".to_string(),
        "show".to_string(),
        "rule".to_string(),
        format!("name={BLOCK_RULE}"),
    ];
    matches!(netsh(&args).await, Ok(stdout) if stdout.contains(BLOCK_RULE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_arguments_are_well_formed() {
        let args = rule_args("add", BLOCK_RULE, &["action=block"]);
        assert_eq!(args[0], "advfirewall");
        assert!(args.contains(&"dir=out".to_string()));
        assert!(args.contains(&"profile=any".to_string()));
        assert!(args.contains(&"action=block".to_string()));
        assert!(args.contains(&format!("name={BLOCK_RULE}")));
    }
}
