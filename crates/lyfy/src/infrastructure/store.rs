use crate::domain::config::{Config, absolute, identifier, is_digest};
use crate::domain::state::{Snapshot, Tree, digest};
use crate::infrastructure::filesystem::{Root, hash_file};
use anyhow::{Context, Result, ensure};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs::{File, OpenOptions},
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub fn timestamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock before epoch")
        .as_nanos()
}

pub fn private_dir(path: &Path) -> Result<()> {
    absolute(path)?;
    let root = Root::open(Path::new("/"))?;
    if root.metadata(path)?.is_none() {
        root.mkdir(path, 0o700, None)?;
    }
    let metadata = std::fs::symlink_metadata(path)?;
    // SAFETY: geteuid has no pointer arguments or side effects.
    ensure!(
        metadata.is_dir()
            && metadata.uid() == unsafe { libc::geteuid() }
            && metadata.mode() & 0o077 == 0,
        "private directory must be owned by current user and mode 0700: {}",
        path.display()
    );
    Ok(())
}

pub struct Lock {
    _file: File,
}
impl Lock {
    pub fn acquire(directory: &Path) -> Result<Self> {
        private_dir(directory)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(directory.join("lock"))?;
        // SAFETY: valid descriptor; the lock is held until File is dropped.
        ensure!(
            unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0,
            "another lyfy process holds the repository/state lock"
        );
        Ok(Self { _file: file })
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // A concurrent fork can inherit the open description until exec. Unlock
        // explicitly so that child cannot extend this operation's lock lifetime.
        // SAFETY: the descriptor remains valid until this Drop returns.
        unsafe { libc::flock(self._file.as_raw_fd(), libc::LOCK_UN) };
    }
}

pub fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    write_bytes(path, &serde_json::to_vec_pretty(value)?)
}

pub fn write_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    private_dir(path.parent().context("missing parent")?)?;
    Root::open(Path::new("/"))?.put(path, Some(bytes), None, 0o600, None)
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let bytes = Root::open(Path::new("/"))?.read(path, 64 * 1024 * 1024)?;
    serde_json::from_slice(&bytes).with_context(|| format!("invalid JSON in {}", path.display()))
}

pub struct Store {
    pub path: PathBuf,
    pub(crate) git: Option<crate::infrastructure::git::Repository>,
    pub(crate) age: Option<crate::infrastructure::encryption::Age>,
    pub(crate) remote: Option<std::rc::Rc<crate::infrastructure::s3::S3>>,
    pub(crate) disk: Option<std::rc::Rc<crate::infrastructure::yandex::Disk>>,
    pub history: crate::domain::storage::History,
    pub retain: usize,
    pub temporary: Option<tempfile::TempDir>,
}

