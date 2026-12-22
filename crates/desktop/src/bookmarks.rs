use super::{Action, Outcome, Proxy};
use std::path::{Path, PathBuf};
use tokio::sync::watch;

pub struct Bookmarks {
    pub urls: Vec<String>,
    tx: Option<watch::Sender<Vec<String>>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

async fn save(path: &Path, urls: &[String]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    tokio::fs::write(&tmp, serde_json::to_vec_pretty(urls)?).await?;
    tokio::fs::rename(tmp, path).await
}

impl Bookmarks {
    pub fn open(path: PathBuf, proxy: Proxy) -> Outcome<Self> {
        let urls: Vec<String> = if path.try_exists()? {
            serde_json::from_slice(&std::fs::read(&path)?)?
        } else {
            vec![]
        };
        let (tx, mut rx) = watch::channel(urls.clone());
        let rt = tokio::runtime::Builder::new_current_thread().build()?;
        let worker = std::thread::spawn(move || {
            rt.block_on(async move {
                while rx.changed().await.is_ok() {
                    let snapshot = rx.borrow_and_update().clone();
                    if let Err(e) = save(&path, &snapshot).await {
                        let _ =
                            proxy.send_event(Action::Notice(format!("Bookmarks not saved: {e}")));
                    }
                }
            })
        });
        Ok(Self {
            urls,
            tx: Some(tx),
            worker: Some(worker),
        })
    }
    pub fn toggle(&mut self, url: String) -> Outcome<()> {
        if let Some(i) = self.urls.iter().position(|v| v == &url) {
            self.urls.remove(i);
        } else {
            self.urls.push(url);
        }
        self.tx
            .as_ref()
            .ok_or("Storage closed")?
            .send(self.urls.clone())?;
        Ok(())
    }
    pub fn finish(&mut self) {
        self.tx.take();
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            eprintln!("Bookmark worker failed");
        }
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn replace_snapshot() -> std::io::Result<()> {
        let path = std::env::temp_dir().join(format!("lux-test-{}.json", std::process::id()));
        super::save(&path, &["https://example.org/".into()]).await?;
        super::save(&path, &[]).await?;
        assert_eq!(tokio::fs::read_to_string(&path).await?, "[]");
        tokio::fs::remove_file(path).await
    }
}
