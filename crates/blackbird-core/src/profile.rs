//! Connection profiles and the config file (plan E1.6).
//!
//! Profiles live in `~/.config/blackbird/desktop/config.toml`. Passwords never do: they are kept in
//! the OS keyring (Secret Service / Keychain / Credential Manager) through [`SecretStore`].

use std::path::{Path, PathBuf};
use std::time::Duration;

use rtorrent_rpc::tls::Fingerprint;
use rtorrent_rpc::{Client, Endpoint, Protocol};
use serde::{Deserialize, Serialize};

/// Which wire protocol a profile uses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProtocolPreference {
    /// Probe for JSON-RPC (rtorrent 0.15.2+) and fall back to XML-RPC.
    #[default]
    Auto,
    Xml,
    Json,
}

/// How to reach one rtorrent daemon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    /// `unix:///path`, `scgi://host:port` or `http(s)://host/RPC2`.
    pub url: String,
    /// HTTP basic-auth user; the password is in the keyring under this profile's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default)]
    pub protocol: ProtocolPreference,
    /// The daemon's files are on this machine, so Blackbird may open folders, move files to
    /// the trash and check free space locally.
    #[serde(default)]
    pub local_filesystem: bool,
    /// An explicitly accepted HTTPS certificate (SHA-256, `AB:CD:…`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_fingerprint: Option<String>,
    /// Directories (as the daemon sees them) Blackbird may delete or move data under on a
    /// remote daemon (plan E6.5). Empty: remote data deletion is refused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub download_roots: Vec<String>,
    /// Connect when the app starts, beside the default profile (E25.1): the desktop app
    /// keeps every such server connected and shows them in its source list.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub connect_at_launch: bool,
    /// SCGI over SSH: the agent key to use (its public key, as `ssh-add -L` prints it).
    /// Empty: whatever `~/.ssh/config` and the agent offer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_key: Option<String>,
    /// Where a remote daemon's folders are mounted on this machine (E25.3), so Open folder,
    /// Show in folder and deleting to the trash work on its torrents.
    #[serde(default, rename = "path_map", skip_serializing_if = "Vec::is_empty")]
    pub path_map: Vec<PathMap>,
}

/// A remote folder (as the daemon sees it) and where it is mounted here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathMap {
    pub remote: String,
    pub local: String,
}

/// Turns the daemon's paths into this machine's (E25.3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalPaths {
    /// The daemon runs here: its paths are ours.
    pub same_machine: bool,
    pub map: Vec<PathMap>,
}

impl LocalPaths {
    /// Whether any of the daemon's paths can be reached here.
    pub fn any(&self) -> bool {
        self.same_machine || !self.map.is_empty()
    }

    /// `daemon` as a local path: itself on the same machine, else through the longest
    /// matching mapping. `None` when no mapping covers it.
    pub fn to_local(&self, daemon: &str) -> Option<std::path::PathBuf> {
        if self.same_machine {
            return Some(daemon.into());
        }
        let under = |prefix: &str| {
            let prefix = prefix.trim_end_matches('/');
            (daemon == prefix || daemon.starts_with(&format!("{prefix}/")))
                .then(|| &daemon[prefix.len()..])
        };
        self.map
            .iter()
            .filter_map(|m| under(&m.remote).map(|rest| (m.remote.len(), &m.local, rest)))
            .max_by_key(|(len, _, _)| *len)
            .map(|(_, local, rest)| format!("{}{rest}", local.trim_end_matches('/')).into())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("invalid URL for profile {profile:?}: {source}")]
    Url {
        profile: String,
        source: rtorrent_rpc::Error,
    },
    #[error("invalid certificate fingerprint for profile {profile:?}: {source}")]
    Fingerprint {
        profile: String,
        source: rtorrent_rpc::Error,
    },
}

impl Profile {
    pub fn new(name: impl Into<String>, url: impl Into<String>) -> Self {
        Profile {
            name: name.into(),
            url: url.into(),
            user: None,
            protocol: ProtocolPreference::Auto,
            local_filesystem: false,
            tls_fingerprint: None,
            download_roots: Vec::new(),
            connect_at_launch: false,
            ssh_key: None,
            path_map: Vec::new(),
        }
    }

    /// How the daemon's paths reach this machine.
    pub fn local_paths(&self) -> LocalPaths {
        LocalPaths {
            same_machine: self.local_filesystem,
            map: self.path_map.clone(),
        }
    }

    pub fn endpoint(&self) -> Result<Endpoint, ProfileError> {
        self.url.parse().map_err(|source| ProfileError::Url {
            profile: self.name.clone(),
            source,
        })
    }

    /// A client for this profile. With [`ProtocolPreference::Auto`] it starts on XML-RPC;
    /// call [`Client::detect_protocol`] (as [`crate::connect`] does) to upgrade.
    pub fn client(
        &self,
        password: Option<&str>,
        timeout: Option<Duration>,
    ) -> Result<Client, ProfileError> {
        let mut b = Client::builder(self.endpoint()?);
        if let Some(t) = timeout {
            b = b
                .timeout(t)
                .multicall_timeout(t.max(rtorrent_rpc::DEFAULT_MULTICALL_TIMEOUT));
        }
        if let Some(user) = &self.user {
            b = b.basic_auth(user.clone(), password.unwrap_or_default());
        }
        if let Some(key) = &self.ssh_key {
            b = b.ssh_identity(key.clone());
        }
        if let Some(fp) = &self.tls_fingerprint {
            let fp: Fingerprint = fp.parse().map_err(|source| ProfileError::Fingerprint {
                profile: self.name.clone(),
                source,
            })?;
            b = b.pin_certificate(fp);
        }
        b = b.protocol(match self.protocol {
            ProtocolPreference::Json => Protocol::Json,
            _ => Protocol::Xml,
        });
        Ok(b.build())
    }
}

/// The whole config file. Later milestones add sections (columns, theme, polling…);
/// unknown sections are ignored when reading.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_profile: Option<String>,
    #[serde(default, rename = "profile")]
    pub profiles: Vec<Profile>,
    /// Key binding overrides: action name → keystroke, e.g. `Resume = "ctrl-shift-s"`
    /// (plan E3.3). An empty keystroke unbinds nothing; unknown actions are ignored.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub keys: std::collections::BTreeMap<String, String>,
    /// Default save path per category (plan E5.2), used when adding torrents (E6.1).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub category_paths: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("reading {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("parsing {path}: {source}")]
    Parse {
        path: PathBuf,
        source: Box<toml::de::Error>,
    },
    #[error("writing {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("profile names must be unique and non-empty; {0:?} is not")]
    BadName(String),
}

impl Config {
    /// `$XDG_CONFIG_HOME/blackbird/desktop/config.toml` (or the platform equivalent).
    pub fn default_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(crate::legacy::NAME)
            .join("desktop")
            .join("config.toml")
    }

    /// Read a config file; a missing file is an empty config.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
            Err(source) => {
                return Err(ConfigError::Read {
                    path: path.into(),
                    source,
                });
            }
        };
        let cfg: Config = toml::from_str(&text).map_err(|e| ConfigError::Parse {
            path: path.into(),
            source: Box::new(e),
        })?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Write atomically (temp file + rename) so a crash never leaves a half-written config.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        self.validate()?;
        let write_err = |source| ConfigError::Write {
            path: path.into(),
            source,
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(write_err)?;
        }
        let text = toml::to_string_pretty(self).expect("config always serializes");
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text).map_err(write_err)?;
        std::fs::rename(&tmp, path).map_err(write_err)
    }

    fn validate(&self) -> Result<(), ConfigError> {
        let mut seen = std::collections::HashSet::new();
        for p in &self.profiles {
            if p.name.trim().is_empty() || !seen.insert(p.name.as_str()) {
                return Err(ConfigError::BadName(p.name.clone()));
            }
        }
        Ok(())
    }

    pub fn profile(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.name == name)
    }

    /// The named default, else the first profile.
    pub fn active_profile(&self) -> Option<&Profile> {
        self.default_profile
            .as_deref()
            .and_then(|n| self.profile(n))
            .or(self.profiles.first())
    }

    /// Insert or replace by name.
    pub fn upsert(&mut self, profile: Profile) {
        match self.profiles.iter_mut().find(|p| p.name == profile.name) {
            Some(p) => *p = profile,
            None => self.profiles.push(profile),
        }
    }

    pub fn remove(&mut self, name: &str) -> Option<Profile> {
        let i = self.profiles.iter().position(|p| p.name == name)?;
        if self.default_profile.as_deref() == Some(name) {
            self.default_profile = None;
        }
        Some(self.profiles.remove(i))
    }
}

#[derive(Debug, thiserror::Error)]
#[error("keyring: {0}")]
pub struct SecretError(pub String);

/// Where profile passwords are stored.
pub trait SecretStore: Send + Sync {
    fn get(&self, profile: &str) -> Result<Option<String>, SecretError>;
    fn set(&self, profile: &str, password: &str) -> Result<(), SecretError>;
    fn delete(&self, profile: &str) -> Result<(), SecretError>;
}

/// The OS keyring, service name `blackbird`, one entry per profile. An entry saved under the
/// old service name, `rstorrent`, is copied to the new one the first time it is read (E33.1).
pub struct KeyringStore;

const SERVICE: &str = crate::legacy::NAME;
const OLD_SERVICE: &str = crate::legacy::OLD_NAME;

fn read(service: &str, profile: &str) -> Result<Option<String>, SecretError> {
    let entry = keyring::Entry::new(service, profile).map_err(|e| SecretError(e.to_string()))?;
    match entry.get_password() {
        Ok(p) => Ok(Some(p)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(SecretError(e.to_string())),
    }
}

impl SecretStore for KeyringStore {
    fn get(&self, profile: &str) -> Result<Option<String>, SecretError> {
        if let Some(password) = read(SERVICE, profile)? {
            return Ok(Some(password));
        }
        let Some(password) = read(OLD_SERVICE, profile)? else {
            return Ok(None);
        };
        match self.set(profile, &password) {
            Ok(()) => tracing::warn!(
                "copied the password for profile {profile:?} from keyring service {OLD_SERVICE:?} to {SERVICE:?}"
            ),
            Err(e) => tracing::warn!(
                "using the password for profile {profile:?} from keyring service {OLD_SERVICE:?}; copying it to {SERVICE:?} failed: {e}"
            ),
        }
        Ok(Some(password))
    }

    fn set(&self, profile: &str, password: &str) -> Result<(), SecretError> {
        keyring::Entry::new(SERVICE, profile)
            .and_then(|e| e.set_password(password))
            .map_err(|e| SecretError(e.to_string()))
    }

    /// Deletes the entry under both names, so a removed profile's old password can't come back.
    fn delete(&self, profile: &str) -> Result<(), SecretError> {
        for service in [SERVICE, OLD_SERVICE] {
            let entry =
                keyring::Entry::new(service, profile).map_err(|e| SecretError(e.to_string()))?;
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => {}
                Err(e) => return Err(SecretError(e.to_string())),
            }
        }
        Ok(())
    }
}

/// An in-memory store for tests and for the `BLACKBIRD_PASSWORD` override.
#[derive(Default)]
pub struct MemoryStore(std::sync::Mutex<std::collections::HashMap<String, String>>);

impl SecretStore for MemoryStore {
    fn get(&self, profile: &str) -> Result<Option<String>, SecretError> {
        Ok(self.0.lock().unwrap().get(profile).cloned())
    }

    fn set(&self, profile: &str, password: &str) -> Result<(), SecretError> {
        self.0
            .lock()
            .unwrap()
            .insert(profile.into(), password.into());
        Ok(())
    }

    fn delete(&self, profile: &str) -> Result<(), SecretError> {
        self.0.lock().unwrap().remove(profile);
        Ok(())
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn local_paths_map_the_longest_prefix() {
        let lp = LocalPaths {
            same_machine: false,
            map: vec![
                PathMap {
                    remote: "/mnt/data".into(),
                    local: "/Volumes/data".into(),
                },
                PathMap {
                    remote: "/mnt/data/tv/".into(),
                    local: "/media/tv".into(),
                },
            ],
        };
        assert_eq!(
            lp.to_local("/mnt/data/iso/a.iso"),
            Some("/Volumes/data/iso/a.iso".into())
        );
        assert_eq!(lp.to_local("/mnt/data/tv/x"), Some("/media/tv/x".into()));
        assert_eq!(lp.to_local("/mnt/data"), Some("/Volumes/data".into()));
        assert_eq!(
            lp.to_local("/mnt/database"),
            None,
            "a prefix is a whole folder"
        );
        assert_eq!(lp.to_local("/srv/x"), None);
        let here = LocalPaths {
            same_machine: true,
            map: vec![],
        };
        assert_eq!(here.to_local("/srv/x"), Some("/srv/x".into()));
    }

    use super::*;

    #[test]
    fn config_round_trip_and_atomic_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/config.toml");
        assert_eq!(Config::load(&path).unwrap(), Config::default());
        let mut cfg = Config::default();
        cfg.upsert(Profile {
            local_filesystem: true,
            ..Profile::new("desktop", "unix:///run/rtorrent/rpc.socket")
        });
        cfg.upsert(Profile {
            user: Some("me".into()),
            protocol: ProtocolPreference::Xml,
            ..Profile::new("seedbox", "https://box.example/RPC2")
        });
        cfg.default_profile = Some("seedbox".into());
        cfg.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[[profile]]") && !text.contains("password"));
        assert!(!path.with_extension("toml.tmp").exists());
        let back = Config::load(&path).unwrap();
        assert_eq!(back, cfg);
        assert_eq!(back.active_profile().unwrap().name, "seedbox");
    }

    #[test]
    fn rejects_duplicate_names_and_tolerates_unknown_sections() {
        let mut cfg = Config::default();
        cfg.profiles.push(Profile::new("a", "scgi://h:1"));
        cfg.profiles.push(Profile::new("a", "scgi://h:2"));
        assert!(matches!(
            cfg.save(Path::new("/nonexistent/x.toml")),
            Err(ConfigError::BadName(_))
        ));
        let parsed: Config = toml::from_str(
            "[appearance]\ntheme = \"navy\"\n[[profile]]\nname = \"x\"\nurl = \"scgi://h:1\"\n",
        )
        .unwrap();
        assert_eq!(parsed.profiles[0].protocol, ProtocolPreference::Auto);
    }

    #[test]
    fn profile_builds_clients() {
        let p = Profile {
            tls_fingerprint: Some("zz".into()),
            ..Profile::new("x", "https://h/RPC2")
        };
        assert!(matches!(
            p.client(None, None),
            Err(ProfileError::Fingerprint { .. })
        ));
        assert!(matches!(
            Profile::new("y", "ftp://h").client(None, None),
            Err(ProfileError::Url { .. })
        ));
        let c = Profile {
            protocol: ProtocolPreference::Json,
            ..Profile::new("z", "scgi://h:1")
        }
        .client(None, None)
        .unwrap();
        assert_eq!(c.protocol(), Protocol::Json);
    }

    #[test]
    fn memory_store() {
        let s = MemoryStore::default();
        assert_eq!(s.get("a").unwrap(), None);
        s.set("a", "pw").unwrap();
        assert_eq!(s.get("a").unwrap().as_deref(), Some("pw"));
        s.delete("a").unwrap();
        assert_eq!(s.get("a").unwrap(), None);
    }
}
