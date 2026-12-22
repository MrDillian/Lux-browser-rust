//! One in-memory Brave engine shared by every tab on the UI thread.
use adblock::{
    Engine,
    lists::{FilterSet, ParseOptions, RuleTypes},
    request::Request,
};

pub struct Network(Engine);

impl Network {
    pub fn bundled() -> Self {
        let mut set = FilterSet::new(false);
        for list in [
            include_str!("../lists/easylist.txt"),
            include_str!("../lists/easyprivacy.txt"),
        ] {
            let opts = ParseOptions {
                rule_types: RuleTypes::NetworkOnly,
                ..Default::default()
            };
            set.add_filter_list(list.into(), opts);
        }
        Self(Engine::new_with_filter_set(set))
    }
    pub fn blocks(&self, target: &str, source: &str, kind: &str, method: &str) -> bool {
        Request::new(target, source, kind, method)
            .is_ok_and(|r| self.0.check_network_request(&r).should_block())
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn embedded_lists_block_ads_and_beacons() {
        let engine = super::Network::bundled();
        for (resource, kind, blocked) in [
            (
                "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
                "script",
                true,
            ),
            (
                "https://www.google-analytics.com/analytics.js",
                "script",
                true,
            ),
            (
                "https://www.google-analytics.com/g/collect?v=2",
                "xmlhttprequest",
                true,
            ),
            ("https://example.org/article.css", "stylesheet", false),
            ("https://example.org/logo.png", "image", false),
        ] {
            assert_eq!(
                engine.blocks(resource, "https://example.org/", kind, "GET"),
                blocked,
                "{resource}"
            );
        }
    }
}
