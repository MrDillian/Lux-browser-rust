//! Only the single embedded toolbar gets this per-controller capability.
use std::cell::Cell;

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Ready,
    New,
    Home,
    Back,
    Forward,
    Reload,
    Star,
    Theme,
    Downloads,
    Poll,
    Go(String),
    Select(usize),
    Close(usize),
    Pause(usize),
    Resume(usize),
    Cancel(usize),
    Review(usize),
}

impl Command {
    fn parse(s: &str) -> Option<Self> {
        if s.len() > 8192 || s.chars().any(char::is_control) {
            return None;
        }
        Some(match s {
            "ready" => Self::Ready,
            "new" => Self::New,
            "home" => Self::Home,
            "back" => Self::Back,
            "forward" => Self::Forward,
            "reload" => Self::Reload,
            "star" => Self::Star,
            "theme" => Self::Theme,
            "downloads" => Self::Downloads,
            "poll" => Self::Poll,
            _ => {
                let (op, arg) = s.split_once(' ')?;
                if op == "go" && !arg.trim().is_empty() {
                    return Some(Self::Go(arg.into()));
                }
                let id = integer(arg)?;
                match op {
                    "select" => Self::Select(id),
                    "close" => Self::Close(id),
                    "pause" => Self::Pause(id),
                    "resume" => Self::Resume(id),
                    "cancel" => Self::Cancel(id),
                    "review" => Self::Review(id),
                    _ => return None,
                }
            }
        })
    }
}
fn integer(s: &str) -> Option<usize> {
    if s.len() > 1 && s.starts_with('0') || !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

pub struct Gate {
    key: String,
    last: Cell<usize>,
}
impl Gate {
    pub fn new() -> Result<Self, getrandom::Error> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes)?;
        Ok(Self {
            key: bytes.iter().map(|b| format!("{b:02x}")).collect(),
            last: Cell::new(0),
        })
    }
    pub fn html(&self) -> String {
        include_str!("toolbar.html").replace("__LUX_NONCE__", &self.key)
    }
    pub fn accept(&self, source: &str, msg: &str) -> Option<Command> {
        if source != "about:blank" || msg.len() > 8280 {
            return None;
        }
        let (key, rest) = msg.split_once(':')?;
        if key != self.key {
            return None;
        }
        let (seq, body) = rest.split_once(':')?;
        let seq = integer(seq)?;
        if seq <= self.last.get() || seq > 9_007_199_254_740_991 {
            return None;
        }
        let cmd = Command::parse(body)?;
        if (self.last.get() == 0) != (cmd == Command::Ready) {
            return None;
        }
        self.last.set(seq);
        Some(cmd)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bound_to_document_and_instance() {
        let gate = Gate::new().unwrap();
        let msg = format!("{}:1:ready", gate.key);
        for src in [
            "",
            "about:blank#x",
            "about:blank?x",
            "https://example.org",
            "file:///test",
            "data:text/html,test",
        ] {
            assert_eq!(gate.accept(src, &msg), None);
        }
        assert_eq!(Gate::new().unwrap().accept("about:blank", &msg), None);
        assert_eq!(gate.accept("about:blank", &msg), Some(Command::Ready));
        assert_eq!(gate.accept("about:blank", &msg), None);
        assert_eq!(
            gate.accept("about:blank", &format!("{}:2:ready", gate.key)),
            None
        );
        assert_eq!(
            gate.accept("about:blank", &format!("{}:3:close 2", gate.key)),
            Some(Command::Close(2))
        );
        let html = gate.html();
        assert!(!html.contains("__LUX_NONCE__") && !html.contains("unsafe-inline"));
    }
    #[test]
    fn allowlist() {
        for raw in [
            "new extra",
            "close -1",
            "select +1",
            "cancel 0 1",
            "review",
            "review x",
            "go  ",
            "poll\n",
            "go x\0y",
            "close 0001",
            "open",
            "resume 99999999999999999999999999",
        ] {
            assert_eq!(Command::parse(raw), None);
        }
        assert_eq!(Command::parse(&format!("go {}", "x".repeat(8192))), None);
        assert_eq!(Command::parse("review 7"), Some(Command::Review(7)));
        assert_eq!(
            Command::parse("go https://example.org:8080/a"),
            Some(Command::Go("https://example.org:8080/a".into()))
        );
    }
}
