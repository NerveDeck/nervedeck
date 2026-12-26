//! The Lucide icons (lucide.dev, ISC licence), one per line of `lucide.txt`: the name, a tab, the SVG in
//! `currentColor`. From lucide-static 1.94.0, and the ones Lucide has removed since: saved profiles use the
//! names, so an update adds and replaces lines but never takes one out.

use std::sync::LazyLock;

static ALL: LazyLock<Vec<(&str, &str)>> = LazyLock::new(|| include_str!("../lucide.txt").lines().filter_map(|line| line.split_once('\t')).collect());

pub fn svg(name: &str) -> Option<&'static str> {
    ALL.binary_search_by_key(&name, |(n, _)| *n).ok().map(|i| ALL[i].1)
}

/// Every name, sorted.
pub fn names() -> impl Iterator<Item = &'static str> {
    ALL.iter().map(|(name, _)| *name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_found_also_the_ones_lucide_removed() {
        assert!(ALL.len() > 2500 && ALL.windows(2).all(|w| w[0].0 < w[1].0));
        for name in ["mic", "chrome", "codepen", "codesandbox", "dribbble", "facebook", "figma", "framer", "github", "gitlab", "instagram",
            "linkedin", "pocket", "rail-symbol", "slack", "trello", "twitch", "twitter", "youtube"] {
            assert!(svg(name).is_some_and(|s| s.starts_with("<svg") && s.contains("currentColor")), "{name}");
        }
        assert!(svg("no-such-icon").is_none());
    }
}
