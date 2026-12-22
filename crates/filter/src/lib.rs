//! Whole-host rules. The most specific domain wins.
pub mod network;
use lux_core::Policy;
use std::collections::HashMap;
use url::{Host, Url};

#[derive(Default)]
pub struct Rules(HashMap<String, bool>);
impl Rules {
    /// Read one domain per line. Prefix a domain with @@ to allow it.
    /// A parse failure reports the first unsupported line, starting at one.
    pub fn parse(text: &str) -> Result<Self, usize> {
        let mut rules = Self::default();
        for (i, line) in text.lines().enumerate() {
            let rule = line.trim();
            if rule.is_empty() || rule.starts_with(['!', '#']) {
                continue;
            }
            let allow = rule.starts_with("@@");
            let name = rule.strip_prefix("@@").unwrap_or(rule);
            let name = name.strip_prefix("||").unwrap_or(name);
            let name = name.strip_suffix('^').unwrap_or(name).trim_end_matches('.');
            let Ok(Host::Domain(domain)) = Host::parse(name) else {
                return Err(i + 1);
            };
            if domain.split('.').any(|label| {
                label.is_empty()
                    || label.starts_with('-')
                    || label.ends_with('-')
                    || !label
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-')
            }) {
                return Err(i + 1);
            }
            rules.0.insert(domain, allow);
        }
        Ok(rules)
    }
}
impl Policy for Rules {
    fn allows(&self, url: &Url) -> bool {
        let Some(domain) = url.domain() else {
            return true;
        };
        let mut part = domain.trim_end_matches('.');
        loop {
            if let Some(allow) = self.0.get(part) {
                return *allow;
            }
            let Some((_, tail)) = part.split_once('.') else {
                return true;
            };
            part = tail;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boundaries() {
        let r = Rules::parse(
            "! note\n||Example.org^\n@@||ok.example.org^\nfoo.ok.example.org\n例子.测试",
        )
        .unwrap();
        for (host, expected) in [
            ("example.org", false),
            ("m.example.org.", false),
            ("notexample.org", true),
            ("example.org.test", true),
            ("ok.example.org", true),
            ("a.ok.example.org", true),
            ("foo.ok.example.org", false),
            ("xn--fsqu00a.xn--0zwm56d", false),
        ] {
            assert_eq!(
                r.allows(&Url::parse(&format!("https://{host}/")).unwrap()),
                expected,
                "{host}"
            );
        }
    }
    #[test]
    fn malformed() {
        for bad in ["||", "a..b", "foo/bar", "*.test", "example.org^$script"] {
            assert_eq!(Rules::parse(&format!("# list\n{bad}")).err(), Some(2));
        }
    }
}
