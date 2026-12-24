//! The user's Always hide / Never hide lists, kept encrypted on disk.
//!
//! One list, one file. The entry text is user text, so the file is encrypted with a key that
//! lives in the OS keychain: a list of `(term, kind, replacement, always)` rows.
//!
//! Encryption is ChaCha20-Poly1305 with a random 96-bit nonce per save. The file layout is
//! `nonce || ciphertext`. A destination mismatch (wrong key, damaged file) yields an error,
//! never a panic.

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// One row of the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListEntry {
    /// The exact text to find, as the user typed it.
    pub text: String,
    /// The engine's kind, for the Always hide label.
    #[serde(default = "default_kind")]
    pub kind: String,
    /// Optional text shown instead of the original.
    #[serde(default)]
    pub replacement: String,
    /// True: always hide. False: never hide.
    #[serde(default)]
    pub always: bool,
}

fn default_kind() -> String {
    "OTHER".into()
}

impl ListEntry {
    pub fn always(text: impl Into<String>) -> ListEntry {
        ListEntry { text: text.into(), kind: "OTHER".into(), replacement: String::new(), always: true }
    }

    pub fn never(text: impl Into<String>) -> ListEntry {
        ListEntry { always: false, ..ListEntry::always(text) }
    }

    pub fn is_valid(&self) -> bool {
        self.text.trim().chars().count() >= 2
    }
}

/// The whole list, in memory.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    #[serde(default)]
    pub entries: Vec<ListEntry>,
}

impl List {
    /// The Always hide rows, ready for `detect`'s `always_hide`.
    pub fn always_hide(&self) -> Vec<ListEntry> {
        self.entries.iter().filter(|e| e.always && e.is_valid()).cloned().collect()
    }

    /// The Never hide rows, ready for `detect`'s `never_hide`.
    pub fn never_hide(&self) -> Vec<ListEntry> {
        self.entries.iter().filter(|e| !e.always && e.is_valid()).cloned().collect()
    }

    /// Adds or replaces the row with the same text and side.
    pub fn upsert(&mut self, entry: ListEntry) {
        let at = self
            .entries
            .iter()
            .position(|e| e.always == entry.always && e.text.eq_ignore_ascii_case(&entry.text));
        match at {
            Some(i) => self.entries[i] = entry,
            None => self.entries.push(entry),
        }
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.entries.len() {
            self.entries.remove(index);
        }
    }
}

/// Encrypts `plaintext` with `key`, a fresh nonce, into `nonce || ciphertext`.
pub fn encrypt(key: &[u8; 32], plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let mut nonce = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce), plaintext)
        .map_err(|_| "encryption failed".to_string())?;
    let mut out = Vec::with_capacity(12 + ciphertext.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Decrypts `nonce || ciphertext` with `key`.
pub fn decrypt(key: &[u8; 32], blob: &[u8]) -> Result<Vec<u8>, String> {
    if blob.len() < 12 {
        return Err("file is damaged".into());
    }
    let (nonce, ciphertext) = blob.split_at(12);
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    cipher
        .decrypt(Nonce::from_slice(nonce), ciphertext)
        .map_err(|_| "the file could not be read".to_string())
}

/// A source of the 32-byte key. The real app uses the OS keychain; tests use memory.
pub trait KeySource {
    fn get(&self) -> Result<[u8; 32], String>;
    fn keys(&self) -> Result<Vec<[u8; 32]>, String> { Ok(vec![self.get()?]) }
    fn replace(&self, _keys: &[[u8; 32]]) -> Result<(), String> {
        Err("key rotation unavailable".into())
    }
    fn get_or_create(&self) -> Result<[u8; 32], String>;
    fn delete(&self) -> Result<(), String>;
}

const KEYRING_SERVICE: &str = "confide";
const KEYRING_USER: &str = "list-key";

/// Keeps the key in the OS keychain.
pub struct KeychainKey;

impl KeySource for KeychainKey {
    fn get(&self) -> Result<[u8; 32], String> {
        Ok(self.keys()?[0])
    }

    fn keys(&self) -> Result<Vec<[u8; 32]>, String> {
        let encoded = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
            .and_then(|entry| entry.get_password())
            .map_err(|_| "the key could not be read".to_string())?;
        decode_keys(&encoded)
    }

    fn replace(&self, keys: &[[u8; 32]]) -> Result<(), String> {
        let encoded = keys.iter().map(encode_hex).collect::<Vec<_>>().join(":");
        keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
            .and_then(|entry| entry.set_password(&encoded))
            .map_err(|_| "the key could not be saved".to_string())
    }

    fn get_or_create(&self) -> Result<[u8; 32], String> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
            .map_err(|_| "no keychain".to_string())?;
        match entry.get_password() {
            Ok(encoded) => Ok(decode_keys(&encoded)?[0]),
            Err(keyring::Error::NoEntry) => {
                let mut key = [0u8; 32];
                rand::rngs::OsRng.fill_bytes(&mut key);
                entry
                    .set_password(&encode_hex(&key))
                    .map_err(|_| "the key could not be saved".to_string())?;
                Ok(key)
            }
            Err(_) => Err("the key could not be read".to_string()),
        }
    }

    fn delete(&self) -> Result<(), String> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
            .map_err(|_| "no keychain".to_string())?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err("the key could not be removed".to_string()),
        }
    }
}

fn encode_hex(key: &[u8; 32]) -> String {
    let mut s = String::with_capacity(64);
    for b in key {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn decode_key(hex: &str) -> Result<[u8; 32], String> {
    let hex = hex.trim();
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("the key is damaged".into());
    }
    let mut key = [0u8; 32];
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|_| "the key is damaged")?;
    }
    Ok(key)
}

fn decode_keys(encoded: &str) -> Result<Vec<[u8; 32]>, String> {
    encoded.splitn(2, ':').map(decode_key).collect()
}

// The two-key credential is only needed across the atomic file replacement.
// A restart on either side of the rename can authenticate the current file.
fn open_list(source: &dyn KeySource, blob: &[u8]) -> Result<([u8; 32], Vec<u8>), String> {
    if blob.len() < 28 { return Err("the list is damaged".into()); }
    for key in source.keys()? {
        if let Ok(plain) = decrypt(&key, blob) {
            serde_json::from_slice::<List>(&plain).map_err(|_| "the list is damaged")?;
            return Ok((key, plain));
        }
    }
    Err("the list could not be read".into())
}

// Lock a stable sibling, since the list inode changes on each save.
fn lock_list(path: &Path) -> Result<std::fs::File, String> {
    let dir = path.parent().ok_or("invalid path")?;
    let mut builder = std::fs::DirBuilder::new();
    let mut options = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        builder.mode(0o700);
        options.mode(0o600);
    }
    builder.recursive(true).create(dir).map_err(|_| "cannot create directory")?;
    let file = options.read(true).write(true).create(true).truncate(false)
        .open(dir.join(".confide-list.lock")).map_err(|_| "cannot open lock")?;
    file.try_lock().map_err(|_| "list busy")?;
    Ok(file)
}

pub fn rotate(source: &dyn KeySource, path: &Path) -> Result<(), String> {
    let _lock = lock_list(path)?;
    let blob = std::fs::read(path).map_err(|_| "cannot read list")?;
    let (old, plain) = open_list(source, &blob)?;
    let mut new = [0; 32];
    rand::rngs::OsRng.try_fill_bytes(&mut new).map_err(|_| "no randomness")?;
    let next = encrypt(&new, &plain)?;
    source.replace(&[old, new])?;
    if source.keys()? != [old, new] { return Err("key verification failed".into()); }
    write_private(path, &next).map_err(|_| "cannot replace list")?;
    #[cfg(unix)]
    std::fs::File::open(path.parent().unwrap()).and_then(|dir| dir.sync_all())
        .map_err(|_| "cannot sync directory")?;
    let saved = std::fs::read(path).map_err(|_| "cannot verify list")?;
    if decrypt(&new, &saved)? != plain { return Err("list verification failed".into()); }
    source.replace(&[new])?;
    if source.keys()? != [new] { return Err("key verification failed".into()); }
    Ok(())
}

/// Reads the list from `path`, or an empty list if it does not exist.
pub fn load(source: &dyn KeySource, path: &Path) -> Result<List, String> {
    let blob = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(List::default()),
        Err(_) => return Err("the list could not be read".into()),
    };
    let (_, plain) = open_list(source, &blob)?;
    serde_json::from_slice(&plain).map_err(|_| "the list is damaged".into())
}

/// Writes the list to `path` encrypted, replacing any previous file.
pub fn save(source: &dyn KeySource, path: &Path, list: &List) -> Result<(), String> {
    let _lock = lock_list(path)?;
    // Never mint a replacement key for an existing list or overwrite unreadable data.
    let key = if path.try_exists().map_err(|_| "the list could not be read")? {
        let old = std::fs::read(path).map_err(|_| "the list could not be read")?;
        open_list(source, &old)?.0
    } else {
        source.get_or_create()?
    };
    let json = serde_json::to_vec(list).map_err(|_| "the list could not be saved".to_string())?;
    let blob = encrypt(&key, &json)?;
    write_private(path, blob).map_err(|_| "the list could not be saved".to_string())
}

/// Stage in the destination directory so a failed write preserves the previous file.
pub(crate) fn write_private(path: &Path, data: impl AsRef<[u8]>) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(data.as_ref())?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

/// Deletes the encrypted file and the keychain key.
pub fn wipe(source: &dyn KeySource, path: &Path) -> Result<(), String> {
    let _lock = lock_list(path)?;
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err("the file could not be removed".into()),
    }
    source.delete()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct MemoryKey(RefCell<Option<[u8; 32]>>);

    impl KeySource for MemoryKey {
        fn get(&self) -> Result<[u8; 32], String> {
            self.0.borrow().ok_or_else(|| "missing key".into())
        }

        fn get_or_create(&self) -> Result<[u8; 32], String> {
            let mut slot = self.0.borrow_mut();
            if slot.is_none() {
                let mut key = [0u8; 32];
                rand::rngs::OsRng.fill_bytes(&mut key);
                *slot = Some(key);
            }
            Ok(slot.unwrap())
        }
        fn delete(&self) -> Result<(), String> {
            *self.0.borrow_mut() = None;
            Ok(())
        }
    }

    #[derive(Default)]
    struct Rotating(RefCell<Vec<[u8; 32]>>, std::cell::Cell<usize>);

    impl KeySource for Rotating {
        fn keys(&self) -> Result<Vec<[u8; 32]>, String> { Ok(self.0.borrow().clone()) }
        fn get(&self) -> Result<[u8; 32], String> { Ok(self.keys()?[0]) }
        fn get_or_create(&self) -> Result<[u8; 32], String> { self.get() }
        fn delete(&self) -> Result<(), String> { self.0.borrow_mut().clear(); Ok(()) }
        fn replace(&self, keys: &[[u8; 32]]) -> Result<(), String> {
            if keys.len() == self.1.get() { return Err("interrupted".into()); }
            *self.0.borrow_mut() = keys.to_vec();
            Ok(())
        }
    }

    #[test]
    fn rotation_survives_interruption_and_retires_old_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("list.enc");
        let source = Rotating::default();
        let old = rand::random::<[u8; 32]>();
        source.replace(&[old]).unwrap();
        let list = List { entries: vec![ListEntry::always("Тест")] };
        save(&source, &path, &list).unwrap();
        let original = std::fs::read(&path).unwrap();
        let lock = lock_list(&path).unwrap();
        assert!(rotate(&source, &path).is_err());
        drop(lock);
        source.1.set(2);
        assert!(rotate(&source, &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        source.1.set(1);
        assert!(rotate(&source, &path).is_err());
        assert_eq!(load(&source, &path).unwrap(), list);
        let staged = source.keys().unwrap();
        assert_eq!(staged.len(), 2);
        assert!(open_list(&source, &original).is_ok());
        source.1.set(0);
        rotate(&source, &path).unwrap();
        assert_eq!(source.keys().unwrap().len(), 1);
        for key in staged { assert!(decrypt(&key, &std::fs::read(&path).unwrap()).is_err()); }
        assert_eq!(load(&source, &path).unwrap(), list);
        save(&source, &path, &list).unwrap();
        assert_eq!(load(&source, &path).unwrap(), list);
        assert!(decode_keys("bad:bad").is_err());
        assert_eq!(decode_keys(&format!("{}:{}", encode_hex(&old), encode_hex(&old))).unwrap().len(), 2);
    }

    #[test]
    fn legacy_interop_and_reencryption() {
        // Python cryptography ChaCha20Poly1305(bytes(range(32))), nonce bytes(range(12)),
        // no AAD, UTF-8 {"entries":[{"text":"Legacy"}]} without optional fields.
        let blob = [
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 242, 217, 109, 110, 93, 101, 204, 37,
            196, 161, 5, 168, 227, 63, 122, 6, 177, 4, 144, 221, 115, 56, 200, 222, 135,
            244, 86, 231, 8, 157, 219, 74, 134, 254, 147, 170, 246, 173, 35, 172, 233,
            31, 78, 228, 215, 246, 212,
        ];
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old.enc");
        let new = dir.path().join("new.enc");
        let first = MemoryKey(RefCell::new(Some(std::array::from_fn(|i| i as u8))));
        let second = MemoryKey(RefCell::new(None));
        std::fs::write(&old, blob).unwrap();
        let mut list = load(&first, &old).unwrap();
        assert_eq!(list.entries, vec![ListEntry::never("Legacy")]);
        list.upsert(ListEntry::always("Канарейка 🐦"));
        save(&first, &old, &list).unwrap();
        save(&second, &new, &load(&first, &old).unwrap()).unwrap();
        assert_eq!(load(&second, &new).unwrap(), list);
        assert!(load(&first, &new).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3);
        #[cfg(unix)]
        for path in [old, new] {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn failed_access_preserves_list_and_missing_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("list.enc");
        let source = MemoryKey(RefCell::new(None));
        save(&source, &path, &List::default()).unwrap();
        let original = std::fs::read(&path).unwrap();
        let missing = MemoryKey(RefCell::new(None));
        assert!(load(&missing, &path).is_err());
        assert!(save(&missing, &path, &List::default()).is_err());
        assert!(missing.0.borrow().is_none());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let short = &original[..original.len() - 1];
        std::fs::write(&path, short).unwrap();
        assert!(load(&source, &path).is_err());
        assert!(save(&source, &path, &List::default()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), short);
        assert!(decode_key(&format!("{}a", "€".repeat(21))).is_err());
        let conflict = dir.path().join("folder");
        std::fs::create_dir(&conflict).unwrap();
        assert!(write_private(&conflict, b"test").is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3);
    }

    #[test]
    fn round_trips_through_encryption() {
        let key = MemoryKey(RefCell::new(None));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("list.enc");
        let mut list = List::default();
        list.upsert(ListEntry { text: "Marina".into(), kind: "PERSON".into(), replacement: "M.".into(), always: true });
        list.upsert(ListEntry::never("Boris"));
        save(&key, &path, &list).unwrap();
        // The ciphertext must not leak the entry text.
        let raw = std::fs::read(&path).unwrap();
        assert!(!raw.windows(6).any(|w| w == b"Marina"));
        let loaded = load(&key, &path).unwrap();
        assert_eq!(loaded, list);
    }

    #[test]
    fn saves_are_not_deterministic() {
        let key = MemoryKey(RefCell::new(None));
        let a = encrypt(&key.get_or_create().unwrap(), b"same").unwrap();
        let b = encrypt(&key.get_or_create().unwrap(), b"same").unwrap();
        assert_ne!(a, b, "a fresh nonce per save");
    }

    #[test]
    fn wrong_key_fails_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("list.enc");
        let key = MemoryKey(RefCell::new(None));
        save(&key, &path, &List { entries: vec![ListEntry::always("Marina")] }).unwrap();
        let other = MemoryKey(RefCell::new(Some([7u8; 32])));
        assert!(load(&other, &path).is_err());
    }

    #[test]
    fn missing_file_is_empty() {
        let key = MemoryKey(RefCell::new(None));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("list.enc");
        assert_eq!(load(&key, &path).unwrap(), List::default());
    }

    #[test]
    fn truncated_list_is_not_an_empty_list() {
        let key = MemoryKey(RefCell::new(None));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("list.enc");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, []).unwrap();
        assert!(load(&key, &path).is_err());
        assert!(key.0.borrow().is_none());
    }

    #[test]
    fn wipe_removes_file_and_key() {
        let key = MemoryKey(RefCell::new(None));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("list.enc");
        save(&key, &path, &List { entries: vec![ListEntry::always("Marina")] }).unwrap();
        assert!(path.exists());
        wipe(&key, &path).unwrap();
        assert!(!path.exists());
        assert!(key.0.borrow().is_none());
    }

    #[test]
    fn splits_always_and_never() {
        let mut list = List::default();
        list.upsert(ListEntry::always("Marina"));
        list.upsert(ListEntry::never("Boris"));
        assert_eq!(list.always_hide().len(), 1);
        assert_eq!(list.never_hide().len(), 1);
        assert_eq!(list.never_hide()[0].text, "Boris");
    }

    #[test]
    fn upsert_replaces_same_term_and_side() {
        let mut list = List::default();
        list.upsert(ListEntry::always("Marina"));
        list.upsert(ListEntry { replacement: "M.".into(), ..ListEntry::always("marina") });
        assert_eq!(list.entries.len(), 1);
        assert_eq!(list.entries[0].replacement, "M.");
    }

    #[test]
    fn short_terms_are_not_sent() {
        let mut list = List::default();
        list.upsert(ListEntry::always("M"));
        assert!(!list.entries[0].is_valid());
        assert!(list.always_hide().is_empty());
    }

    #[test]
    fn hex_round_trips() {
        let key = [42u8; 32];
        assert_eq!(decode_key(&encode_hex(&key)).unwrap(), key);
    }
}
