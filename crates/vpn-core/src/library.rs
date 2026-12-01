//! Merging of outbounds coming from several subscriptions.
//!
//! Providers happily use the same display name ("Germany", "Auto", "рџљЂ"), so
//! the merge step is responsible for producing a flat, uniquely tagged list
//! that the generator can consume without surprises.

use std::collections::HashSet;

use crate::model::Outbound;

/// Result of merging several subscriptions.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MergeOutcome {
    /// Outbounds with unique tags.
    pub outbounds: Vec<Outbound>,
    /// Renames applied to resolve collisions: `(original, final)`.
    pub renames: Vec<(String, String)>,
}

impl MergeOutcome {
    /// Looks up an outbound by tag.
    pub fn get(&self, tag: &str) -> Option<&Outbound> {
        self.outbounds.iter().find(|outbound| outbound.tag == tag)
    }
}

/// Merges outbounds from several subscriptions.
///
/// `sources` is `(subscription_id, subscription_name, outbounds)`, ordered by
/// the subscription list so that the resulting order is stable between runs.
pub fn merge_outbounds<I>(sources: I) -> MergeOutcome
where
    I: IntoIterator<Item = (String, String, Vec<Outbound>)>,
{
    let mut outcome = MergeOutcome::default();
    let mut used: HashSet<String> = HashSet::new();

    for (subscription_id, subscription_name, outbounds) in sources {
        for (index, mut outbound) in outbounds.into_iter().enumerate() {
            let original_name = outbound
                .display_name
                .clone()
                .unwrap_or_else(|| outbound.tag.clone());
            let base_tag = sanitize_tag(&outbound.tag)
                .filter(|tag| !tag.is_empty())
                .unwrap_or_else(|| format!("{}-{}", outbound.kind, index + 1));

            let mut candidate = base_tag.clone();
            if used.contains(&candidate.to_ascii_lowercase()) {
                let prefixed = format!("{} - {}", subscription_name.trim(), base_tag);
                candidate = prefixed;
            }
            let mut suffix = 1;
            while used.contains(&candidate.to_ascii_lowercase()) {
                suffix += 1;
                candidate = format!("{base_tag} ({suffix})");
            }
            if candidate != outbound.tag {
                outcome
                    .renames
                    .push((outbound.tag.clone(), candidate.clone()));
            }
            used.insert(candidate.to_ascii_lowercase());
            outbound.tag = candidate;
            outbound.display_name = Some(original_name);
            outbound.subscription_id = Some(subscription_id.clone());
            outcome.outbounds.push(outbound);
        }
    }

    outcome
}

/// Resolves which outbound the proxy selector should use by default.
///
/// Falls back to the first available outbound when the stored selection is
/// missing or points at a node that no longer exists.
pub fn resolve_default<'a>(
    outbounds: &'a [Outbound],
    selected: Option<&str>,
) -> Option<&'a Outbound> {
    if let Some(tag) = selected {
        if let Some(found) = outbounds.iter().find(|outbound| outbound.tag == tag) {
            return Some(found);
        }
    }
    outbounds.first()
}

/// Keeps tag characters that are safe in JSON and in the sing-box Clash API
/// (which is used to switch nodes at runtime).
fn sanitize_tag(tag: &str) -> Option<String> {
    let cleaned: String = tag
        .trim()
        .chars()
        .map(|c| match c {
            '\n' | '\r' | '\t' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim().to_string();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Outbound;

    fn node(tag: &str, host: &str) -> Outbound {
        Outbound::new(tag, "vless").with_endpoint(host, 443)
    }

    #[test]
    fn keeps_order_and_sets_subscription() {
        let merged = merge_outbounds(vec![
            (
                "s1".to_string(),
                "Sub A".to_string(),
                vec![node("A", "a.example")],
            ),
            (
                "s2".to_string(),
                "Sub B".to_string(),
                vec![node("B", "b.example")],
            ),
        ]);
        assert_eq!(merged.outbounds.len(), 2);
        assert_eq!(merged.outbounds[0].subscription_id.as_deref(), Some("s1"));
        assert_eq!(merged.outbounds[1].tag, "B");
        assert!(merged.renames.is_empty());
    }

    #[test]
    fn resolves_name_collisions() {
        let merged = merge_outbounds(vec![
            (
                "s1".to_string(),
                "Provider A".to_string(),
                vec![node("Germany", "a.example")],
            ),
            (
                "s2".to_string(),
                "Provider B".to_string(),
                vec![node("Germany", "b.example")],
            ),
            (
                "s2".to_string(),
                "Provider B".to_string(),
                vec![node("Germany", "c.example")],
            ),
        ]);
        let tags: Vec<&str> = merged.outbounds.iter().map(|o| o.tag.as_str()).collect();
        assert_eq!(tags[0], "Germany");
        assert_eq!(tags[1], "Provider B - Germany");
        // Third occurrence falls back to a numeric suffix; the prefixed form is
        // already taken, so the counter continues from 2.
        assert_eq!(tags[2], "Germany (2)");
    }

    #[test]
    fn default_selection_falls_back() {
        let nodes = vec![node("first", "a.example")];
        assert_eq!(resolve_default(&nodes, Some("first")).unwrap().tag, "first");
        assert_eq!(resolve_default(&nodes, Some("gone")).unwrap().tag, "first");
        assert!(resolve_default(&[], Some("x")).is_none());
    }
}
