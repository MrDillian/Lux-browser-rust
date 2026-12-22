//! One in-memory Brave engine shared by every tab on the UI thread.
use adblock::{
    Engine,
    lists::{FilterSet, ParseOptions, RuleTypes},
    request::Request,
};

pub struct Network(Engine);

pub const BUNDLED: [&str; 2] = [
    include_str!("../lists/easylist.txt"),
    include_str!("../lists/easyprivacy.txt"),
];

impl Network {
    pub fn bundled() -> Self {
        Self::from_lists(BUNDLED)
    }
    pub fn from_lists(lists: [&str; 2]) -> Self {
        let mut set = FilterSet::new(false);
        for list in lists {
            let opts = ParseOptions {
                rule_types: RuleTypes::NetworkOnly,
                ..Default::default()
            };
            set.add_filter_list(list.into(), opts);
        }
        Self(Engine::new_with_filter_set(set))
    }
    /// Verify representative rules before installing a downloaded pair.
    pub fn healthy(&self) -> bool {
        let site = "https://example.org/";
        self.blocks(
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            site,
            "script",
            "GET",
        ) && self.blocks(
            "https://www.google-analytics.com/analytics.js",
            site,
            "script",
            "GET",
        ) && !self.blocks("https://example.org/main.js", site, "script", "GET")
            && !self.blocks(
                "https://www.youtube.com/youtubei/v1/player?prettyPrint=false",
                "https://www.youtube.com/",
                "xmlhttprequest",
                "POST",
            )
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
        assert!(engine.healthy());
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

    #[test]
    fn youtube_ad_requests_are_distinct_from_playback() {
        let engine = super::Network::bundled();
        let site = "https://www.youtube.com/watch?v=test";
        for (path, block) in [
            ("/pagead/interaction/", true),
            ("/api/stats/ads?ver=2", true),
            ("/youtubei/v1/player/ad_break?key=test", true),
            ("/youtubei/v1/player?prettyPrint=false", false),
            ("/youtubei/v1/next", false),
        ] {
            assert_eq!(
                engine.blocks(
                    &format!("https://www.youtube.com{path}"),
                    site,
                    "xmlhttprequest",
                    "POST"
                ),
                block,
                "{path}"
            );
        }
        assert!(!engine.blocks(
            "https://r1.googlevideo.com/videoplayback?id=sample",
            site,
            "media",
            "GET"
        ));
    }
}
