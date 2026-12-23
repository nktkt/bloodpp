//! The front end and Blood share a stable staging directory. Only the owner
//! of an exclusive per-input lease can update the mirror or invoke Blood there.
use crate::{atomic_output, project::Unit};
use anyhow::{Context, Result, ensure};
use bloodpp::Generated;
use clap::Args;
use std::{
    collections::BTreeSet,
    fs::{self, File},
    hash::{DefaultHasher, Hash, Hasher},
    io::ErrorKind,
    path::{Path, PathBuf},
};

#[derive(Args, Clone, Debug, Default)]
pub struct Options {
    /// Use a disposable compilation directory
    #[arg(long, global = true, env = "BLOODPP_NO_CACHE")]
    pub no_cache: bool,
    /// Store the .bloodpp directory under PATH instead of beside the input
    #[arg(long, global = true, env = "BLOODPP_CACHE_DIR", value_name = "PATH")]
    pub cache_dir: Option<PathBuf>,
    /// Report front-end translations, cache hits and file updates to stderr
    #[arg(long, global = true)]
    pub cache_stats: bool,
}

fn fingerprint(value: impl Hash) -> u64 {
    let mut hash = DefaultHasher::new();
    value.hash(&mut hash);
    hash.finish()
}

fn directory(path: &Path) -> Result<()> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            ensure!(
                fs::symlink_metadata(path)?.is_dir(),
                "not a cache directory: {}",
                path.display()
            );
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

struct Lease {
    _file: File,
    root: PathBuf,
}

impl Lease {
    fn acquire(input: &Path, options: &Options, create: bool) -> Result<Option<Self>> {
        let canonical = input
            .canonicalize()
            .with_context(|| format!("cannot open {}", input.display()))?;
        let default = if canonical.is_file() {
            canonical.parent().unwrap()
        } else {
            &canonical
        };
        let base = options.cache_dir.as_deref().unwrap_or(default);
        if create {
            fs::create_dir_all(base)?;
        }
        let mut dir = base.to_owned();
        for name in [".bloodpp", "cache-v2"] {
            dir.push(name);
            if !create && !dir.try_exists()? {
                return Ok(None);
            }
            directory(&dir)?;
        }
        let id = format!("{:016x}", fingerprint(&canonical));
        let root = dir.join(&id);
        let lock = dir.join(format!("{id}.lock"));
        ensure!(
            !lock.is_symlink(),
            "refusing symlink in cache: {}",
            lock.display()
        );
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock)?;
        file.lock()?;
        if !root.try_exists()? && !create {
            return Ok(None);
        }
        let owner = root.join("input");
        if !root.try_exists()? {
            let temp = tempfile::tempdir_in(&dir)?;
            fs::write(
                temp.path().join("input"),
                canonical.as_os_str().as_encoded_bytes(),
            )?;
            fs::rename(temp.path(), &root)?;
        }
        ensure!(
            fs::symlink_metadata(&root)?.is_dir()
                && !owner.is_symlink()
                && fs::read(&owner).ok().as_deref()
                    == Some(canonical.as_os_str().as_encoded_bytes()),
            "refusing unrecognized cache directory: {}",
            root.display()
        );
        Ok(Some(Self { _file: file, root }))
    }
}

pub fn clean(input: &Path, options: &Options) -> Result<()> {
    if let Some(lease) = Lease::acquire(input, options, false)? {
        fs::remove_dir_all(&lease.root)?;
        println!("Cleared cache for {}", input.display());
    } else {
        println!("No cache for {}", input.display());
    }
    Ok(())
}

pub struct Store {
    pub path: PathBuf,
    entries: Option<PathBuf>,
    _lease: Option<Lease>,
    _temporary: Option<tempfile::TempDir>,
    active: BTreeSet<PathBuf>,
    hits: usize,
    misses: usize,
}

impl Store {
    pub fn open(input: &Path, compiler: &Path, options: &Options) -> Result<Self> {
        if options.no_cache {
            return Self::temporary();
        }
        let lease = match Lease::acquire(input, options, true) {
            Ok(lease) => lease.unwrap(),
            Err(err)
                if options.cache_dir.is_none()
                    && err.downcast_ref::<std::io::Error>().is_some_and(|e| {
                        matches!(
                            e.kind(),
                            ErrorKind::ReadOnlyFilesystem | ErrorKind::PermissionDenied
                        )
                    }) =>
            {
                if options.cache_stats {
                    eprintln!("cache: {err}, using temporary directory");
                }
                return Self::temporary();
            }
            Err(err) => return Err(err).context("cannot open incremental cache. Try --no-cache"),
        };
        let store = lease.root.join("data");
        let stamp = store.join("toolchain");
        let binary = compiler
            .canonicalize()
            .unwrap_or_else(|_| compiler.to_owned());
        let meta = fs::metadata(&binary)
            .ok()
            .and_then(|m| Some((m.len(), m.modified().ok()?)));
        let identity = format!("{} {:?} {:?}", env!("CARGO_PKG_VERSION"), binary, meta);
        directory(&store)?;
        if fs::read_to_string(&stamp).ok().as_deref() != Some(&identity) {
            fs::remove_dir_all(&store)?;
            directory(&store)?;
            atomic_output(&stamp, identity.as_bytes())?;
        }
        let path = store.join("project");
        let entries = store.join("translations");
        directory(&path)?;
        directory(&entries)?;
        Ok(Self {
            path,
            entries: Some(entries),
            _lease: Some(lease),
            _temporary: None,
            active: BTreeSet::new(),
            hits: 0,
            misses: 0,
        })
    }

    pub fn temporary() -> Result<Self> {
        let temp = tempfile::Builder::new().prefix("bloodpp-").tempdir()?;
        let path = temp.path().join("project");
        directory(&path)?;
        Ok(Self {
            path,
            entries: None,
            _lease: None,
            _temporary: Some(temp),
            active: BTreeSet::new(),
            hits: 0,
            misses: 0,
        })
    }

    pub fn translate(&mut self, path: &Path, text: String) -> Result<Unit> {
        let Some(entries) = &self.entries else {
            self.misses += 1;
            return Unit::parse(path, text);
        };
        let file = entries.join(format!(
            "{:016x}.entry",
            fingerprint(path.canonicalize().unwrap_or_else(|_| path.to_owned()))
        ));
        self.active.insert(file.clone());
        if !file.is_symlink()
            && let Ok(bytes) = fs::read(&file)
            && let Some(generated) = decode(&bytes, &text)
        {
            self.hits += 1;
            return Ok(Unit {
                path: path.to_owned(),
                source: text,
                generated,
            });
        }
        self.misses += 1;
        let unit = Unit::parse(path, text)?;
        let mut payload = serde_json::to_vec(&(&unit.source, &unit.generated))?;
        payload.extend(fingerprint(&payload).to_le_bytes());
        atomic_output(&file, &payload)?;
        Ok(unit)
    }

    /// Do this after the full project was read. Partial loads (for instance
    /// a syntax error halfway through the tree) must not evict valid entries.
    pub fn prune(&self) -> Result<()> {
        if let Some(entries) = &self.entries {
            for entry in fs::read_dir(entries)? {
                let entry = entry?;
                let path = entry.path();
                if path.extension().is_some_and(|ext| ext == "entry")
                    && !self.active.contains(&path)
                    && !entry.file_type()?.is_dir()
                {
                    fs::remove_file(path)?;
                }
            }
        }
        Ok(())
    }

    pub fn report(&self, written: usize, removed: usize) {
        let mode = if self.entries.is_some() {
            "incremental"
        } else {
            "temporary"
        };
        eprintln!(
            "cache: {mode} compiled={} reused={} written={written} removed={removed}",
            self.misses, self.hits
        );
    }
}

// Do not trust mtimes or file lengths. Even an edit within a single clock
// tick must invalidate an entry. A torn or damaged entry is simply a miss.
fn decode(bytes: &[u8], source: &str) -> Option<Generated> {
    let (data, checksum) = bytes.split_at_checked(bytes.len().checked_sub(8)?)?;
    if checksum != fingerprint(data).to_le_bytes() {
        return None;
    }
    let (previous, generated): (String, Generated) = serde_json::from_slice(data).ok()?;
    (previous == source).then_some(generated)
}
