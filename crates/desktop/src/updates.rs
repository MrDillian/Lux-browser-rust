//! One atomic list pair per profile. No remote scripts or serialized engines.
use super::{Action, Outcome, Proxy};
use lux_filter::network::{BUNDLED, Network};
use reqwest::blocking::Client;
use std::{
    fs,
    io::Read,
    path::Path,
    sync::{Arc, RwLock},
    time::{Duration, SystemTime},
};

pub type Live = Arc<RwLock<Network>>;
const DAY: Duration = Duration::from_secs(86400);
const RETRY: Duration = Duration::from_secs(3600);
const MAX: u64 = 8 * 1024 * 1024;
type Pair = [String; 2];

fn versions(lists: [&str; 2]) -> Outcome<[u64; 2]> {
    let mut result = [0; 2];
    for (i, title) in ["! Title: EasyList", "! Title: EasyPrivacy"]
        .iter()
        .enumerate()
    {
        let text = lists[i];
        if !(500_000..=MAX as usize).contains(&text.len())
            || !text.starts_with("[Adblock Plus ")
            || !text.lines().take(12).any(|l| l == *title)
            || text.lines().take(15000).count() < 15000
        {
            return Err("Invalid filter list".into());
        }
        let v = text
            .lines()
            .take(12)
            .find_map(|l| l.strip_prefix("! Version: "))
            .ok_or("Missing list version")?;
        if v.len() != 12 || !v.bytes().all(|c| c.is_ascii_digit()) {
            return Err("Invalid version".into());
        }
        result[i] = v.parse()?;
    }
    Ok(result)
}
fn compile(pair: &Pair, floor: [u64; 2]) -> Outcome<(Network, [u64; 2])> {
    let strings = pair.each_ref().map(String::as_str);
    let v = versions(strings)?;
    if v.iter().zip(floor).any(|(new, old)| *new < old) {
        return Err("Outdated list".into());
    }
    let engine = Network::from_lists(strings);
    if !engine.healthy() {
        return Err("Filter checks failed".into());
    }
    Ok((engine, v))
}
fn cached(path: &Path, floor: [u64; 2]) -> Outcome<(Network, [u64; 2], Duration)> {
    let f = fs::File::open(path)?;
    let meta = f.metadata()?;
    if meta.len() > MAX * 3 {
        return Err("Cache too large".into());
    }
    let pair: Pair = serde_json::from_slice(&fs::read(path)?)?;
    let (engine, versions) = compile(&pair, floor)?;
    let age = SystemTime::now()
        .duration_since(meta.modified()?)
        .unwrap_or(DAY);
    Ok((engine, versions, DAY.saturating_sub(age)))
}
fn install(path: &Path, pair: &Pair, floor: [u64; 2]) -> Outcome<(Network, [u64; 2])> {
    let checked = compile(pair, floor)?;
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or("No cache directory")?)?;
    serde_json::to_writer(&mut tmp, pair)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(checked)
}
fn fetch() -> Outcome<Pair> {
    let client = Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(35))
        .user_agent(concat!("Lux/", env!("CARGO_PKG_VERSION")))
        .build()?;
    let mut pair = Pair::default();
    for (i, name) in ["easylist", "easyprivacy"].iter().enumerate() {
        let response = client
            .get(format!("https://easylist.to/easylist/{name}.txt"))
            .send()?;
        if response.status() != reqwest::StatusCode::OK {
            return Err("List unavailable".into());
        }
        response.take(MAX + 1).read_to_string(&mut pair[i])?;
    }
    Ok(pair)
}

pub fn start(root: &Path, proxy: Proxy) -> Outcome<(Live, String)> {
    let path = root.join("filters.json");
    let base = versions(BUNDLED)?;
    let (engine, mut current, mut wait) =
        cached(&path, base).unwrap_or_else(|_| (Network::bundled(), base, Duration::ZERO));
    let live = Arc::new(RwLock::new(engine));
    let active = live.clone();
    let status = |v: [u64; 2]| format!("EasyList {} · EasyPrivacy {}", v[0], v[1]);
    let initial = status(current);
    std::thread::Builder::new()
        .name("filter-updates".into())
        .spawn(move || {
            loop {
                std::thread::sleep(wait);
                let message = match fetch().and_then(|pair| install(&path, &pair, current)) {
                    Ok((engine, v)) => {
                        let old = std::mem::replace(
                            &mut *active.write().unwrap_or_else(|p| p.into_inner()),
                            engine,
                        );
                        drop(old);
                        current = v;
                        wait = DAY;
                        format!("{} · Checked successfully", status(v))
                    }
                    Err(_) => {
                        wait = RETRY;
                        format!("{} · Update failed, retrying in one hour", status(current))
                    }
                };
                if proxy.send_event(Action::Filters(message)).is_err() {
                    break;
                }
            }
        })?;
    Ok((live, initial))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_bad_pair_without_overwriting_cache() -> Outcome<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("filters.json");
        let v = versions(BUNDLED)?;
        let mut pair = BUNDLED.map(str::to_owned);
        install(&path, &pair, v)?;
        let before = fs::read(&path)?;
        assert!(install(&path, &pair, [v[0] + 1, v[1]]).is_err());
        pair.swap(0, 1);
        assert!(install(&path, &pair, v).is_err());
        pair[0] = "<html>offline</html>".into();
        assert!(install(&path, &pair, v).is_err());
        assert_eq!(fs::read(&path)?, before);
        let (_, got, delay) = cached(&path, v)?;
        assert_eq!(got, v);
        assert!(delay > Duration::ZERO && delay <= DAY);
        Ok(())
    }
    #[test]
    #[ignore = "contacts the two official list URLs"]
    fn check_upstream() -> Outcome<()> {
        let pair = fetch()?;
        let (_, v) = compile(&pair, versions(BUNDLED)?)?;
        println!("Validated live list versions {v:?}");
        Ok(())
    }
}
