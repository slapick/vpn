//! Parser for the `subscription-userinfo` response header.
//!
//! Format defined by the v2rayN / Clash ecosystem:
//! `upload=1234; download=5678; total=1024; expire=1767225600`.

use crate::model::SubscriptionUserInfo;

/// Parses the header value into counters.
///
/// Unknown keys are ignored, malformed numbers are skipped instead of failing
/// the whole subscription: the header is decoration, not core data.
pub fn parse(value: &str) -> SubscriptionUserInfo {
    let mut info = SubscriptionUserInfo::default();
    for part in value.split(';') {
        let Some((key, raw)) = part.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        match key.as_str() {
            "upload" => info.upload = raw.parse().ok(),
            "download" => info.download = raw.parse().ok(),
            "total" => info.total = raw.parse().ok(),
            "expire" => info.expire = raw.parse().ok(),
            _ => {}
        }
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_fields() {
        let info = parse("upload=1024; download=2048; total=4096; expire=1767225600");
        assert_eq!(info.upload, Some(1024));
        assert_eq!(info.download, Some(2048));
        assert_eq!(info.total, Some(4096));
        assert_eq!(info.expire, Some(1_767_225_600));
        assert_eq!(info.used(), Some(3072));
        assert_eq!(info.remaining(), Some(1024));
    }

    #[test]
    fn tolerates_garbage() {
        let info = parse("upload=abc; total=; expire=oops; whatever=1");
        assert!(info.is_empty());
    }

    #[test]
    fn unlimited_quota() {
        let info = parse("upload=1; download=2; total=0");
        assert_eq!(info.remaining(), None);
    }
}
