//! Shared HTTP client, hashed downloads with progress, concurrency limit.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use futures::StreamExt;
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha1::Digest;
use tokio::io::AsyncWriteExt;
use tokio::sync::Semaphore;

use super::config::part_path;
use super::error::{IoContext, LauncherError, Result};

pub const USER_AGENT: &str = concat!("100korun/b1-launcher/", env!("CARGO_PKG_VERSION"));
pub const MAX_PARALLEL_DOWNLOADS: usize = 16;
const RETRIES: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hash {
    Sha1(String),
    Sha256(String),
}

impl Hash {
    fn expected(&self) -> &str {
        match self {
            Self::Sha1(h) | Self::Sha256(h) => h,
        }
    }

    fn hasher(&self) -> Hasher {
        match self {
            Self::Sha1(_) => Hasher::Sha1(sha1::Sha1::new()),
            Self::Sha256(_) => Hasher::Sha256(sha2::Sha256::new()),
        }
    }
}

pub enum Hasher {
    Sha1(sha1::Sha1),
    Sha256(sha2::Sha256),
    Sha512(sha2::Sha512),
}

impl Hasher {
    pub fn update(&mut self, data: &[u8]) {
        match self {
            Self::Sha1(h) => h.update(data),
            Self::Sha256(h) => h.update(data),
            Self::Sha512(h) => h.update(data),
        }
    }

    pub fn finish_hex(self) -> String {
        match self {
            Self::Sha1(h) => to_hex(&h.finalize()),
            Self::Sha256(h) => to_hex(&h.finalize()),
            Self::Sha512(h) => to_hex(&h.finalize()),
        }
    }
}

pub fn to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// SHA-1 of a file, synchronously (call from `spawn_blocking`).
pub fn sha1_file_sync(path: &Path) -> Result<String> {
    hash_file_sync(path, Hasher::Sha1(sha1::Sha1::new()))
}

/// Hashes a file synchronously (call from `spawn_blocking`).
fn hash_file_sync(path: &Path, mut hasher: Hasher) -> Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).ctx(path)?;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).ctx(path)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finish_hex())
}

#[cfg(test)]
pub async fn sha1_file(path: &Path) -> Result<String> {
    let path = path.to_path_buf();
    run_blocking(move || hash_file_sync(&path, Hasher::Sha1(sha1::Sha1::new()))).await
}

pub async fn sha512_file(path: &Path) -> Result<String> {
    let path = path.to_path_buf();
    run_blocking(move || hash_file_sync(&path, Hasher::Sha512(sha2::Sha512::new()))).await
}

/// Runs blocking work on tokio's blocking pool.
pub async fn run_blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| {
        LauncherError::Other(crate::tr!(
            "Фоновая задача упала: {e}",
            "A background task crashed: {e}"
        ))
    })?
}

/// One file to fetch.
#[derive(Debug, Clone)]
pub struct DownloadItem {
    pub url: String,
    pub path: PathBuf,
    pub hash: Option<Hash>,
    pub size: Option<u64>,
}

impl DownloadItem {
    pub fn new(url: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self {
            url: url.into(),
            path: path.into(),
            hash: None,
            size: None,
        }
    }

    pub fn sha1(mut self, sha1: Option<&str>) -> Self {
        self.hash = sha1
            .filter(|s| !s.is_empty())
            .map(|s| Hash::Sha1(s.to_ascii_lowercase()));
        self
    }

    pub fn size(mut self, size: Option<u64>) -> Self {
        self.size = size.filter(|s| *s > 0);
        self
    }

    /// Whether `actual` bytes is an acceptable length. With a known hash the
    /// hash alone decides: some modpacks declare sizes that are slightly off.
    fn size_ok(&self, actual: u64) -> bool {
        self.hash.is_some() || self.size.is_none_or(|s| s == actual)
    }
}

#[derive(Clone)]
pub struct Net {
    client: reqwest::Client,
    semaphore: Arc<Semaphore>,
    /// Limits concurrent hash checks of existing files (disk-bound work).
    verify: Arc<Semaphore>,
    /// One lock per destination so two tasks never write the same `.part`.
    path_locks: Arc<std::sync::Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>>,
}

impl Net {
    pub fn new() -> Result<Self> {
        // Never follow a redirect away from HTTPS.
        let redirects = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.url().scheme() != "https" {
                attempt.error("redirect to a non-HTTPS address")
            } else if attempt.previous().len() >= 10 {
                attempt.error("too many redirects")
            } else {
                attempt.follow()
            }
        });
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(60))
            .redirect(redirects)
            .build()?;
        Ok(Self {
            client,
            semaphore: Arc::new(Semaphore::new(MAX_PARALLEL_DOWNLOADS)),
            verify: Arc::new(Semaphore::new(MAX_PARALLEL_DOWNLOADS)),
            path_locks: Arc::default(),
        })
    }

    fn path_lock(&self, path: &Path) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = match self.path_locks.lock() {
            Ok(l) => l,
            Err(poisoned) => poisoned.into_inner(),
        };
        // Drop locks nobody holds any more so the map stays small.
        if locks.len() > 4096 {
            locks.retain(|_, l| Arc::strong_count(l) > 1);
        }
        locks.entry(path.to_path_buf()).or_default().clone()
    }

    pub async fn get_json<T: DeserializeOwned>(&self, url: &str) -> Result<T> {
        let bytes = self.get_bytes(url).await?;
        serde_json::from_slice(&bytes).map_err(|e| LauncherError::parse(url, e))
    }

    pub async fn get_bytes(&self, url: &str) -> Result<Vec<u8>> {
        let _permit = self.permit().await?;
        let resp = self.client.get(url).send().await?.error_for_status()?;
        Ok(resp.bytes().await?.to_vec())
    }

    pub async fn post_json<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        url: &str,
        body: &B,
    ) -> Result<T> {
        let _permit = self.permit().await?;
        let resp = self
            .client
            .post(url)
            .json(body)
            .send()
            .await?
            .error_for_status()?;
        let bytes = resp.bytes().await?;
        serde_json::from_slice(&bytes).map_err(|e| LauncherError::parse(url, e))
    }

    async fn permit(&self) -> Result<tokio::sync::SemaphorePermit<'_>> {
        self.semaphore
            .acquire()
            .await
            .map_err(|_| LauncherError::Cancelled)
    }

    /// Returns `true` when `item.path` already exists with the expected hash/size.
    pub async fn is_valid(item: &DownloadItem) -> Result<bool> {
        let meta = match tokio::fs::metadata(&item.path).await {
            Ok(meta) if meta.is_file() => meta,
            _ => return Ok(false),
        };
        if !item.size_ok(meta.len()) {
            return Ok(false);
        }
        match &item.hash {
            Some(hash) => {
                let path = item.path.clone();
                let hasher = hash.hasher();
                let actual = run_blocking(move || hash_file_sync(&path, hasher)).await?;
                Ok(actual.eq_ignore_ascii_case(hash.expected()))
            }
            // Without a hash an existing non-empty file is trusted.
            None => Ok(meta.len() > 0),
        }
    }

    /// Downloads one file unless a valid copy already exists. `on_bytes` gets
    /// the number of bytes received in each chunk.
    pub async fn download(
        &self,
        item: &DownloadItem,
        on_bytes: &(dyn Fn(u64) + Sync),
    ) -> Result<()> {
        let lock = self.path_lock(&item.path);
        let _guard = lock.lock().await;
        let valid = {
            let _permit = self
                .verify
                .acquire()
                .await
                .map_err(|_| LauncherError::Cancelled)?;
            Self::is_valid(item).await?
        };
        if valid {
            return Ok(());
        }
        let mut last_err = None;
        for attempt in 0..RETRIES {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(500 * u64::from(attempt))).await;
            }
            match self.download_once(item, on_bytes).await {
                Ok(()) => return Ok(()),
                // A 4xx will not fix itself.
                Err(
                    e @ LauncherError::Http {
                        status: 400..=499, ..
                    },
                ) => return Err(e),
                Err(e) => last_err = Some(e),
            }
        }
        Err(last_err.unwrap_or(LauncherError::Cancelled))
    }

    async fn download_once(
        &self,
        item: &DownloadItem,
        on_bytes: &(dyn Fn(u64) + Sync),
    ) -> Result<()> {
        let _permit = self.permit().await?;
        if let Some(parent) = item.path.parent() {
            tokio::fs::create_dir_all(parent).await.ctx(parent)?;
        }
        let tmp = part_path(&item.path);
        let resp = self
            .client
            .get(&item.url)
            .send()
            .await?
            .error_for_status()?;
        let mut file = tokio::fs::File::create(&tmp).await.ctx(&tmp)?;
        let mut hasher = item.hash.as_ref().map(Hash::hasher);
        let mut stream = resp.bytes_stream();
        let mut written = 0u64;
        let result: Result<()> = async {
            while let Some(chunk) = stream.next().await {
                let chunk = chunk?;
                if let Some(h) = hasher.as_mut() {
                    h.update(&chunk);
                }
                file.write_all(&chunk).await.ctx(&tmp)?;
                written += chunk.len() as u64;
                on_bytes(chunk.len() as u64);
            }
            file.flush().await.ctx(&tmp)?;
            Ok(())
        }
        .await;
        drop(file);
        if let Err(e) = result {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(e);
        }
        let size_ok = item.size_ok(written);
        let hash_ok = match (hasher, &item.hash) {
            (Some(h), Some(expected)) => h.finish_hex().eq_ignore_ascii_case(expected.expected()),
            _ => true,
        };
        if !size_ok || !hash_ok {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(LauncherError::HashMismatch(
                item.path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            ));
        }
        tokio::fs::rename(&tmp, &item.path).await.ctx(&item.path)
    }

    /// Downloads many files concurrently. `on_progress(done_mb, total_mb)`
    /// reports megabytes (MiB), counting files that are already present.
    /// Stops at the first error.
    pub async fn download_all(
        &self,
        items: Vec<DownloadItem>,
        on_progress: impl Fn(u64, u64) + Send + Sync + 'static,
    ) -> Result<()> {
        const MIB: u64 = 1024 * 1024;
        let total_bytes: u64 = items.iter().filter_map(|i| i.size).sum();
        let total = total_bytes.div_ceil(MIB).max(1);
        let done = Arc::new(AtomicU64::new(0));
        let last = Arc::new(AtomicU64::new(0));
        let on_progress = Arc::new(on_progress);
        on_progress(0, total);
        let report = {
            let done = done.clone();
            let on_progress = on_progress.clone();
            Arc::new(move |bytes: u64| {
                let now = (done.fetch_add(bytes, Ordering::Relaxed) + bytes) / MIB;
                // Once per megabyte, not per network chunk.
                if last.fetch_max(now, Ordering::Relaxed) < now {
                    on_progress(now.min(total), total);
                }
            })
        };
        let mut set = tokio::task::JoinSet::new();
        for item in items {
            let net = self.clone();
            let report = report.clone();
            set.spawn(async move {
                let got = AtomicU64::new(0);
                net.download(&item, &|n| {
                    got.fetch_add(n, Ordering::Relaxed);
                    report(n);
                })
                .await?;
                // Files that were already valid count as done too; a retried
                // download may have reported more than its size.
                let size = item.size.unwrap_or(0);
                let got = got.load(Ordering::Relaxed);
                if size > got {
                    report(size - got);
                }
                Ok::<(), LauncherError>(())
            });
        }
        while let Some(joined) = set.join_next().await {
            let result = joined
                .map_err(|e| {
                    LauncherError::Other(crate::tr!(
                        "Загрузка прервана: {e}",
                        "Download interrupted: {e}"
                    ))
                })
                .and_then(|r| r);
            if let Err(e) = result {
                set.abort_all();
                return Err(e);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex() {
        assert_eq!(to_hex(&[0x00, 0xab, 0x10]), "00ab10");
    }

    #[tokio::test]
    async fn hashes_and_validation() {
        let dir = std::env::temp_dir().join(format!("b1-net-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        std::fs::write(&path, b"hello").unwrap();
        let sha1 = sha1_file(&path).await.unwrap();
        assert_eq!(sha1, "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d");

        let item = DownloadItem::new("http://invalid", &path)
            .sha1(Some(&sha1))
            .size(Some(5));
        assert!(Net::is_valid(&item).await.unwrap());
        let bad = DownloadItem::new("http://invalid", &path).sha1(Some("00"));
        assert!(!Net::is_valid(&bad).await.unwrap());
        let wrong_size = DownloadItem::new("http://invalid", &path).size(Some(6));
        assert!(!Net::is_valid(&wrong_size).await.unwrap());
        // A matching hash outweighs a wrong declared size.
        let wrong_size_good_hash = wrong_size.sha1(Some(&sha1));
        assert!(Net::is_valid(&wrong_size_good_hash).await.unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
