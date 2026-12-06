//! Single-writer scoped navigation storage, including replacement/durability uncertainty.
use super::model::*;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    fmt::Write as _,
    fs::{self, File, OpenOptions, TryLockError},
    io::ErrorKind,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fault {
    #[default]
    None,
    BeforeRename,
    AfterRename,
    BeforeCleanup,
}

/// Pure-Rust FIPS 180-4 SHA-256 hex digest for deterministic, filesystem-safe scope directories.
pub(super) fn sha256_hex(input: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((input.len() + 9).div_ceil(64) * 64);
    padded.extend_from_slice(input);
    padded.push(0x80);
    while (padded.len() + 8) % 64 != 0 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

/// Deterministic isolated directory for `(data_root, scope)`:
/// `<data_root>/scopes/<sha256_hex(scope)>`.
pub fn scope_directory(data_root: &Path, scope: &str) -> Result<PathBuf> {
    ensure!(
        !data_root.as_os_str().is_empty(),
        "navigation data root must not be empty"
    );
    let validated = NavigationScope::new(scope)?;
    Ok(data_root
        .join("scopes")
        .join(sha256_hex(validated.as_str().as_bytes())))
}

pub(super) fn build_failure(
    scope: &str,
    storage_dir: &Path,
    kind: NavigationFailureKind,
    message: impl Into<String>,
) -> NavigationError {
    NavigationError::new(NavigationRecoveryFailure {
        kind,
        scope: scope.to_owned(),
        storage_dir: storage_dir.to_owned(),
        history_path: storage_dir.join("nav.json"),
        pending_path: storage_dir.join("nav.pending.json"),
        original_files_preserved: true,
        message: message.into(),
    })
}

pub(super) struct Store {
    pub root: PathBuf,
    pub scope: String,
    _lock: File,
}

impl Store {
    pub fn open_scoped(
        data_root: &Path,
        scope: &NavigationScope,
    ) -> std::result::Result<Self, NavigationError> {
        let scope_str = scope.as_str();
        let dir = scope_directory(data_root, scope_str).map_err(|error| {
            build_failure(
                scope_str,
                data_root,
                NavigationFailureKind::InvalidScopeOrTarget,
                error.to_string(),
            )
        })?;
        fs::create_dir_all(&dir).map_err(|error| {
            build_failure(
                scope_str,
                &dir,
                NavigationFailureKind::IoError {
                    file: NavigationStorageFile::Directory,
                },
                error.to_string(),
            )
        })?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join("nav.lock"))
            .map_err(|error| {
                build_failure(
                    scope_str,
                    &dir,
                    NavigationFailureKind::IoError {
                        file: NavigationStorageFile::Lock,
                    },
                    error.to_string(),
                )
            })?;
        match lock.try_lock() {
            Ok(()) => Ok(Self {
                root: dir,
                scope: scope_str.to_owned(),
                _lock: lock,
            }),
            Err(TryLockError::WouldBlock) => Err(build_failure(
                scope_str,
                &dir,
                NavigationFailureKind::ScopeLocked,
                "history scope already has an active writer",
            )),
            Err(TryLockError::Error(error)) => Err(build_failure(
                scope_str,
                &dir,
                NavigationFailureKind::IoError {
                    file: NavigationStorageFile::Lock,
                },
                error.to_string(),
            )),
        }
    }

    pub(super) fn failure(
        &self,
        kind: NavigationFailureKind,
        message: impl Into<String>,
    ) -> NavigationError {
        build_failure(&self.scope, &self.root, kind, message)
    }

    fn sync_dir(&self) -> Result<()> {
        File::open(&self.root)?
            .sync_all()
            .context("directory durability unknown")
    }

    fn replace(&self, name: &str, data: &impl Serialize) -> Result<()> {
        let tmp = self.root.join(format!("{name}.tmp"));
        let mut file = File::create(&tmp)?;
        serde_json::to_writer_pretty(&mut file, data)?;
        file.sync_all()?;
        fs::rename(tmp, self.root.join(name))?;
        self.sync_dir()
    }

    pub fn history(&self, expected_scope: &str) -> std::result::Result<History, NavigationError> {
        let path = self.root.join("nav.json");
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(History {
                    version: SUPPORTED_HISTORY_VERSION,
                    history_id: expected_scope.into(),
                    revision: 0,
                    last_commit_id: None,
                    cursor: None,
                    entries: vec![],
                });
            }
            Err(error) => {
                return Err(self.failure(
                    NavigationFailureKind::IoError {
                        file: NavigationStorageFile::History,
                    },
                    error.to_string(),
                ));
            }
        };
        let raw: serde_json::Value = serde_json::from_slice(&bytes).map_err(|error| {
            self.failure(
                NavigationFailureKind::UnreadableData {
                    file: NavigationStorageFile::History,
                },
                error.to_string(),
            )
        })?;
        // Classify format version before strict struct deserialization so newer
        // schemas with additional fields still surface UnsupportedFormatVersion.
        let version = match raw.get("version").and_then(serde_json::Value::as_u64) {
            Some(v) => u32::try_from(v).unwrap_or(u32::MAX),
            None => {
                return Err(self.failure(
                    NavigationFailureKind::UnreadableData {
                        file: NavigationStorageFile::History,
                    },
                    "missing or non-integer history version",
                ));
            }
        };
        if version != SUPPORTED_HISTORY_VERSION {
            return Err(self.failure(
                NavigationFailureKind::UnsupportedFormatVersion {
                    found: version,
                    supported: SUPPORTED_HISTORY_VERSION,
                },
                format!("unsupported history format version {version}"),
            ));
        }
        let history: History = serde_json::from_value(raw).map_err(|error| {
            self.failure(
                NavigationFailureKind::UnreadableData {
                    file: NavigationStorageFile::History,
                },
                error.to_string(),
            )
        })?;
        history
            .validate_for_scope(expected_scope)
            .map_err(|(kind, message)| self.failure(kind, message))?;
        Ok(history)
    }

    pub fn pending(&self) -> std::result::Result<Option<Pending>, NavigationError> {
        let path = self.root.join("nav.pending.json");
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(self.failure(
                    NavigationFailureKind::IoError {
                        file: NavigationStorageFile::Pending,
                    },
                    error.to_string(),
                ));
            }
        };
        let pending = serde_json::from_slice(&bytes).map_err(|error| {
            self.failure(
                NavigationFailureKind::UnreadableData {
                    file: NavigationStorageFile::Pending,
                },
                error.to_string(),
            )
        })?;
        Ok(Some(pending))
    }

    pub fn save_pending(&self, p: &Pending) -> Result<()> {
        self.replace("nav.pending.json", p)
    }

    pub fn clear_pending(&self) -> Result<()> {
        match fs::remove_file(self.root.join("nav.pending.json")) {
            Ok(()) => self.sync_dir(),
            Err(e) if e.kind() == ErrorKind::NotFound => self.sync_dir(),
            Err(e) => Err(e.into()),
        }
    }

    pub fn commit(&self, p: &Pending, fault: Fault) -> Result<()> {
        let applied = p.applied.as_ref().context("execution receipt required")?;
        ensure!(
            applied.transaction == p.transaction
                && applied.target == p.transaction.target
                && !applied.context.is_empty(),
            "invalid execution receipt"
        );
        let h = &p.candidate;
        let tmp = self.root.join("nav.json.tmp");
        let mut f = File::create(&tmp)?;
        serde_json::to_writer_pretty(&mut f, h)?;
        f.sync_all()?;
        ensure!(
            fault != Fault::BeforeRename,
            "injected pre-replacement failure"
        );
        fs::rename(tmp, self.root.join("nav.json"))?;
        ensure!(
            fault != Fault::AfterRename,
            "replacement-durability-unknown (injected directory sync failure)"
        );
        self.sync_dir()
    }

    pub fn confirm_visible(&self) -> Result<()> {
        File::open(self.root.join("nav.json"))?.sync_all()?;
        self.sync_dir()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_fips_180_4_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn scope_directory_separates_case_punctuation_and_rejects_invalid_scopes() {
        let root = Path::new("/tmp/tekes-nav-root");
        let upper = scope_directory(root, "WorkspaceA").unwrap();
        let lower = scope_directory(root, "workspacea").unwrap();
        let slash = scope_directory(root, "a/b").unwrap();
        let underscore = scope_directory(root, "a_b").unwrap();
        let traversal = scope_directory(root, "../escape").unwrap();
        assert_ne!(upper, lower);
        assert_ne!(slash, underscore);
        assert!(traversal.starts_with(root.join("scopes")));
        assert_eq!(upper, scope_directory(root, "WorkspaceA").unwrap());

        assert!(scope_directory(Path::new(""), "valid").is_err());
        assert!(scope_directory(root, "").is_err());
        assert!(scope_directory(root, " padded").is_err());
        assert!(scope_directory(root, "padded ").is_err());
        assert!(scope_directory(root, "bad\nline").is_err());
        assert!(scope_directory(root, &"x".repeat(MAX_SCOPE_BYTES + 1)).is_err());
    }
}
