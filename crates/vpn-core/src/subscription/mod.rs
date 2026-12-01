//! Subscription parsing: native sing-box JSON, base64 share links and the
//! `subscription-userinfo` header.

pub mod links;
pub mod singbox;
pub mod userinfo;

use crate::{
    error::{CoreError, Result},
    model::{Outbound, SubscriptionFormat, SubscriptionUserInfo},
};

/// Result of parsing a subscription body.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedSubscription {
    /// Detected payload format.
    pub format: SubscriptionFormat,
    /// Parsed proxy outbounds.
    pub outbounds: Vec<Outbound>,
    /// Counters from the `subscription-userinfo` header, when present.
    pub userinfo: Option<SubscriptionUserInfo>,
    /// Non-fatal problems (skipped links, unsupported options, ...).
    pub warnings: Vec<String>,
}

impl ParsedSubscription {
    /// `true` when the body produced no usable outbound.
    pub fn is_empty(&self) -> bool {
        self.outbounds.is_empty()
    }
}

/// Parses a subscription body without any HTTP metadata.
pub fn parse(body: &str) -> Result<ParsedSubscription> {
    parse_with_userinfo(body, None)
}

/// Parses a subscription body, attaching counters parsed elsewhere.
///
/// Detection order:
/// 1. JSON object/array -> [`SubscriptionFormat::SingBoxJson`];
/// 2. base64 text that decodes to share links -> [`SubscriptionFormat::Base64Links`];
/// 3. plain text containing share links -> [`SubscriptionFormat::Base64Links`]
///    (some providers serve the list unencoded).
pub fn parse_with_userinfo(
    body: &str,
    userinfo: Option<SubscriptionUserInfo>,
) -> Result<ParsedSubscription> {
    let trimmed = body.trim().trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err(CoreError::EmptySubscription);
    }

    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        // A JSON body is only accepted when it really parses as sing-box; a
        // broken JSON must not silently fall through to the link parser.
        let parsed = singbox::parse(trimmed)?;
        return Ok(ParsedSubscription {
            format: SubscriptionFormat::SingBoxJson,
            outbounds: parsed.outbounds,
            userinfo,
            warnings: parsed.warnings,
        });
    }

    if let Ok(decoded) = links::decode_base64_text(trimmed) {
        if decoded.contains("://") {
            let (outbounds, warnings) = links::parse_links(&decoded);
            if !outbounds.is_empty() {
                return Ok(ParsedSubscription {
                    format: SubscriptionFormat::Base64Links,
                    outbounds,
                    userinfo,
                    warnings,
                });
            }
        }
    }

    let (outbounds, warnings) = links::parse_links(trimmed);
    if outbounds.is_empty() {
        return Err(CoreError::UnsupportedFormat(
            "payload is neither sing-box JSON nor a base64 share-link list".into(),
        ));
    }
    Ok(ParsedSubscription {
        format: SubscriptionFormat::Base64Links,
        outbounds,
        userinfo,
        warnings,
    })
}

/// Returns a non-secret hint (`scheme://host`) for a subscription URL.
pub fn url_hint(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url.trim()).ok()?;
    let host = parsed.host_str()?;
    Some(format!("{}://{}", parsed.scheme(), host))
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};

    const LINKS: &str = "\
vless://11111111-2222-3333-4444-555555555555@edge.example.com:443?type=ws&path=%2Fws&security=tls&sni=edge.example.com#Amsterdam%20%231
trojan://secr3t@trojan.example.com:443?sni=trojan.example.com#Trojan%20DE
ss://YWVzLTI1Ni1nY206cGFzc3dvcmQ=@ss.example.com:8388#SS%20node
hysteria2://letmein@hy2.example.com:8443?sni=hy2.example.com&insecure=1#HY2
";

    #[test]
    fn detects_base64_list() {
        let body = STANDARD.encode(LINKS);
        let parsed = parse(&body).unwrap();
        assert_eq!(parsed.format, SubscriptionFormat::Base64Links);
        assert_eq!(parsed.outbounds.len(), 4);
        assert_eq!(parsed.outbounds[0].tag, "Amsterdam #1");
    }

    #[test]
    fn detects_plain_list() {
        let parsed = parse(LINKS).unwrap();
        assert_eq!(parsed.outbounds.len(), 4);
    }

    #[test]
    fn detects_native_json() {
        let body = r#"{"outbounds":[{"type":"vless","tag":"native","server":"a.example","server_port":443,"uuid":"u"}]}"#;
        let parsed = parse(body).unwrap();
        assert_eq!(parsed.format, SubscriptionFormat::SingBoxJson);
        assert_eq!(parsed.outbounds.len(), 1);
        assert_eq!(parsed.outbounds[0].tag, "native");
    }

    #[test]
    fn rejects_garbage() {
        assert!(matches!(
            parse("not a subscription"),
            Err(CoreError::UnsupportedFormat(_))
        ));
    }

    #[test]
    fn empty_body_is_rejected() {
        assert!(matches!(parse("   "), Err(CoreError::EmptySubscription)));
    }

    #[test]
    fn url_hint_hides_token() {
        let hint = url_hint("https://sub.example.com/api/v1/client/sub?token=secret").unwrap();
        assert_eq!(hint, "https://sub.example.com");
    }
}
