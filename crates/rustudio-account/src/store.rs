//! System keyring entries for the signed-in session and saved accounts.
//! Legacy publishing-key entries remain accessible for older clients.

use crate::{Error, Result};

/// The keyring's error type (keyring-core's on every platform).
pub(crate) type KeyringError = keyring::Error;

/// Android: the `keyring` crate has no store here (its `Entry::new` answers
/// NoDefaultStore), so entries go through keyring-core with
/// android-native-keyring-store: secrets in a SharedPreferences file of the
/// app's own, encrypted with a key the Android Keystore holds. The store is
/// installed as keyring-core's default on first use; it needs the
/// application context ndk-context carries, which android-activity sets
/// before `android_main`.
#[cfg(target_os = "android")]
mod keyring {
    pub use keyring_core::Error;

    pub struct Entry(keyring_core::Entry);

    fn init() -> keyring_core::Result<()> {
        static STORE: std::sync::OnceLock<std::result::Result<(), String>> = std::sync::OnceLock::new();
        let r = STORE.get_or_init(|| {
            android_native_keyring_store::Store::new()
                .map(|store| keyring_core::set_default_store(store))
                .map_err(|e| e.to_string())
        });
        match r {
            Ok(()) => Ok(()),
            Err(e) => Err(Error::Invalid("Android keystore".to_string(), e.clone())),
        }
    }

    impl Entry {
        pub fn new(service: &str, user: &str) -> keyring_core::Result<Self> {
            init()?;
            keyring_core::Entry::new(service, user).map(Self)
        }

        pub fn get_secret(&self) -> keyring_core::Result<Vec<u8>> {
            self.0.get_secret()
        }

        pub fn set_secret(&self, secret: &[u8]) -> keyring_core::Result<()> {
            self.0.set_secret(secret)
        }

        pub fn get_password(&self) -> keyring_core::Result<String> {
            self.0.get_password()
        }

        pub fn set_password(&self, password: &str) -> keyring_core::Result<()> {
            self.0.set_password(password)
        }

        pub fn delete_credential(&self) -> keyring_core::Result<()> {
            self.0.delete_credential()
        }
    }
}

const SERVICE: &str = "rustudio";
const API_KEY_USER: &str = "roblox-open-cloud-api-key";
/// Left behind by OAuth sign-in before the cookie session; removed on sight.
const OLD_OAUTH_USER: &str = "roblox-oauth-tokens";

fn entry(user: &str) -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, user)
        .map_err(|e| Error(format!("system keyring unavailable: {e}")))
}

/// The secret stored for `user` under service `rustudio`, if any. Raw
/// bytes, so Windows (which stores a password as UTF-16) fits twice as much.
#[cfg(not(test))]
pub(crate) fn load(user: &str) -> Result<Option<Vec<u8>>> {
    match entry(user) {
        Ok(e) => match e.get_secret() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => fallback_load(user),
            Err(e) => match fallback_load(user)? {
                Some(v) => Ok(Some(v)),
                None => Err(e.into()),
            },
        },
        Err(e) => match fallback_load(user)? {
            Some(v) => Ok(Some(v)),
            None => Err(e),
        },
    }
}

#[cfg(not(test))]
pub(crate) fn save(user: &str, secret: &[u8]) -> Result<()> {
    let keyring_result = match entry(user) {
        Ok(e) => e.set_secret(secret).map_err(|e| Error::from(e)),
        Err(e) => Err(e),
    };
    match keyring_result {
        Ok(()) => Ok(()),
        // The system keyring couldn't hold it (Android's Keystore store is the
        // one that fails: a device with no unlocked keystore, or a build whose
        // store won't initialise). A session Roblox just accepted must not be
        // lost at the next launch, so it goes to a file only this app's uid can
        // read instead. The keyring stays first whenever it works.
        Err(e) => fallback_save(user, secret).map_err(|_| e),
    }
}

#[cfg(not(test))]
pub(crate) fn delete(user: &str) -> Result<()> {
    fallback_delete(user);
    match entry(user)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

// ---------------------------------------------------------------- fallback

/// Where a secret goes when the system keyring can't hold it: the app's own
/// config folder, which on Android is the app's private storage (its sandbox
/// is what protects it) and on a desktop is `~/.config/rustudio/credentials`.
fn fallback_dir() -> std::path::PathBuf {
    if let Ok(p) = std::env::var("RUSTUDIO_CREDENTIALS_DIR") {
        if !p.is_empty() {
            return std::path::PathBuf::from(p);
        }
    }
    dirs::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("rustudio")
        .join("credentials")
}

fn fallback_path(user: &str) -> std::path::PathBuf {
    let safe: String = user
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    fallback_dir().join(if safe.is_empty() { "entry".to_string() } else { safe })
}

fn fallback_load(user: &str) -> Result<Option<Vec<u8>>> {
    match std::fs::read(fallback_path(user)) {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error(format!("the saved session file can't be read: {e}"))),
    }
}

fn fallback_save(user: &str, secret: &[u8]) -> Result<()> {
    let dir = fallback_dir();
    std::fs::create_dir_all(&dir).map_err(|e| Error(format!("the session folder can't be made: {e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let path = fallback_path(user);
    std::fs::write(&path, secret).map_err(|e| Error(format!("the session file can't be written: {e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn fallback_delete(user: &str) {
    let _ = std::fs::remove_file(fallback_path(user));
}

#[cfg(test)]
thread_local! {
    /// Tests keep the entries in memory (per test thread) instead of the
    /// person's keyring.
    static MEMORY: std::cell::RefCell<std::collections::HashMap<String, Vec<u8>>> =
        Default::default();
}

#[cfg(test)]
pub(crate) fn load(user: &str) -> Result<Option<Vec<u8>>> {
    Ok(MEMORY.with(|m| m.borrow().get(user).cloned()))
}

#[cfg(test)]
pub(crate) fn save(user: &str, secret: &[u8]) -> Result<()> {
    MEMORY.with(|m| m.borrow_mut().insert(user.to_string(), secret.to_vec()));
    Ok(())
}

#[cfg(test)]
pub(crate) fn delete(user: &str) -> Result<()> {
    MEMORY.with(|m| m.borrow_mut().remove(user));
    Ok(())
}

pub struct PublishKeyStore;

impl PublishKeyStore {
    fn entry(user: &str) -> Result<keyring::Entry> {
        entry(user)
    }

    pub fn save(key: &str) -> Result<()> {
        Self::entry(API_KEY_USER)?.set_password(key.trim())?;
        Ok(())
    }

    /// The saved publishing key, if any.
    pub fn load() -> Result<Option<String>> {
        match Self::entry(API_KEY_USER)?.get_password() {
            Ok(s) => Ok(Some(s).filter(|k| !k.trim().is_empty())),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn clear() -> Result<()> {
        match Self::entry(API_KEY_USER)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// Deletes the OAuth tokens an older rustudio saved.
    pub fn forget_oauth_tokens() {
        if let Ok(e) = Self::entry(OLD_OAUTH_USER) {
            let _ = e.delete_credential();
        }
    }
}
