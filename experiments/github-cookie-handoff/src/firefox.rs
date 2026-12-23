//! Firefox's cookies: the persistent ones in `cookies.sqlite`, and the session
//! ones, which Firefox never writes there, in its session store.

use std::path::{Path, PathBuf};

use crate::cookie::{Cookie, SameSite, split_host};

/// Where Firefox keeps its profiles and `profiles.ini`.
pub fn root() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let candidates = if cfg!(target_os = "macos") {
        vec![home.join("Library/Application Support/Firefox")]
    } else {
        vec![
            home.join(".mozilla/firefox"),
            home.join(".config/mozilla/firefox"),
        ]
    };
    candidates
        .into_iter()
        .find(|p| p.join("profiles.ini").is_file())
}

#[derive(Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub path: PathBuf,
    /// The profile an installation of Firefox opens (`[Install…] Default=`),
    /// or failing that the one marked `Default=1`.
    pub default: bool,
}

/// The profiles `profiles.ini` in `root` lists.
pub fn profiles(root: &Path) -> std::io::Result<Vec<Profile>> {
    let text = std::fs::read_to_string(root.join("profiles.ini"))?;
    Ok(parse_profiles(root, &text))
}

fn parse_profiles(root: &Path, text: &str) -> Vec<Profile> {
    struct Section {
        name: String,
        keys: Vec<(String, String)>,
    }
    let mut sections: Vec<Section> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            sections.push(Section {
                name: name.to_string(),
                keys: Vec::new(),
            });
        } else if let Some((k, v)) = line.split_once('=')
            && let Some(section) = sections.last_mut()
        {
            section
                .keys
                .push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    let get = |s: &Section, key: &str| {
        s.keys
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };
    let resolve = |path: &str, relative: bool| {
        if relative {
            root.join(path)
        } else {
            PathBuf::from(path)
        }
    };
    let install_default: Option<PathBuf> = sections
        .iter()
        .filter(|s| s.name.starts_with("Install"))
        .find_map(|s| get(s, "Default"))
        .map(|p| resolve(&p, !Path::new(&p).is_absolute()));
    let mut profiles: Vec<Profile> = sections
        .iter()
        .filter(|s| s.name.starts_with("Profile"))
        .filter_map(|s| {
            let path = get(s, "Path")?;
            let relative = get(s, "IsRelative").as_deref() != Some("0");
            Some(Profile {
                name: get(s, "Name").unwrap_or_else(|| path.clone()),
                path: resolve(&path, relative),
                default: false,
            })
        })
        .collect();
    let chosen = match &install_default {
        Some(path) => profiles.iter().position(|p| &p.path == path),
        None => None,
    }
    .or_else(|| {
        sections
            .iter()
            .filter(|s| s.name.starts_with("Profile"))
            .filter(|s| get(s, "Path").is_some())
            .position(|s| get(s, "Default").as_deref() == Some("1"))
    })
    .or(if profiles.is_empty() { None } else { Some(0) });
    if let Some(i) = chosen {
        profiles[i].default = true;
    }
    profiles
}

/// Which of Firefox's cookie jars: the default one, or a container's
/// (Multi-Account Containers), by its `userContextId`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Jar {
    Default,
    Container(u32),
}

impl Jar {
    /// From `originAttributes` as `cookies.sqlite` stores it: empty for the
    /// default jar, else `^key=value&key=value`. A partitioned cookie (one set
    /// in a frame under another site) or one of a private window is in none we
    /// copy.
    fn from_suffix(suffix: &str) -> Option<Jar> {
        let pairs = suffix.strip_prefix('^').unwrap_or(suffix);
        let mut jar = Jar::Default;
        for pair in pairs.split('&').filter(|p| !p.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            match k {
                "userContextId" => jar = Jar::Container(v.parse().ok()?),
                "privateBrowsingId" if v != "0" => return None,
                "partitionKey" | "firstPartyDomain" | "geckoViewSessionContextId"
                    if !v.is_empty() =>
                {
                    return None;
                }
                _ => {}
            }
        }
        Some(if jar == Jar::Container(0) {
            Jar::Default
        } else {
            jar
        })
    }

    fn from_object(attrs: Option<&serde_json::Value>) -> Option<Jar> {
        let Some(attrs) = attrs.and_then(|a| a.as_object()) else {
            return Some(Jar::Default);
        };
        let s = |k: &str| attrs.get(k).and_then(|v| v.as_str()).unwrap_or("");
        let n = |k: &str| attrs.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
        if n("privateBrowsingId") != 0
            || !s("partitionKey").is_empty()
            || !s("firstPartyDomain").is_empty()
        {
            return None;
        }
        Some(match n("userContextId") {
            0 => Jar::Default,
            id => Jar::Container(id as u32),
        })
    }

    pub fn describe(self) -> String {
        match self {
            Jar::Default => "default".into(),
            Jar::Container(id) => format!("container {id}"),
        }
    }
}

/// A cookie and the jar it's in.
pub type JarCookie = (Jar, Cookie);

/// The persistent cookies in `profile`'s `cookies.sqlite`. Firefox holds the
/// file while it runs, and its latest writes are in the write-ahead log, so
/// both are copied to `scratch` and the copy read.
pub fn persistent_cookies(profile: &Path, scratch: &Path) -> Result<Vec<JarCookie>, String> {
    let source = profile.join("cookies.sqlite");
    if !source.is_file() {
        return Err(format!("no cookies.sqlite in {}", profile.display()));
    }
    let copy = scratch.join("cookies.sqlite");
    std::fs::copy(&source, &copy).map_err(|e| format!("copying {}: {e}", source.display()))?;
    let wal = profile.join("cookies.sqlite-wal");
    if wal.is_file() {
        std::fs::copy(&wal, scratch.join("cookies.sqlite-wal"))
            .map_err(|e| format!("copying {}: {e}", wal.display()))?;
    }
    read_cookies_sqlite(&copy)
}

pub fn read_cookies_sqlite(path: &Path) -> Result<Vec<JarCookie>, String> {
    let db = rusqlite::Connection::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut statement = db
        .prepare(
            "SELECT originAttributes, name, value, host, path, expiry, lastAccessed, \
             creationTime, isSecure, isHttpOnly, sameSite FROM moz_cookies",
        )
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let rows = statement
        .query_map([], |row| {
            let suffix: String = row.get(0)?;
            let host: String = row.get(3)?;
            let (domain, host_only) = split_host(&host);
            let expiry: i64 = row.get(5)?;
            Ok((
                suffix,
                Cookie {
                    name: row.get(1)?,
                    value: row.get(2)?,
                    domain,
                    host_only,
                    path: row.get(4)?,
                    secure: row.get::<_, i64>(8)? != 0,
                    http_only: row.get::<_, i64>(9)? != 0,
                    same_site: SameSite::from_firefox(row.get(10)?),
                    expiry_ms: Some(expiry_to_ms(expiry)),
                    // Firefox keeps these in microseconds.
                    last_access_ms: row.get::<_, i64>(6)? / 1000,
                    creation_ms: row.get::<_, i64>(7)? / 1000,
                },
            ))
        })
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let mut cookies = Vec::new();
    for row in rows {
        let (suffix, cookie) = row.map_err(|e| format!("{}: {e}", path.display()))?;
        if let Some(jar) = Jar::from_suffix(&suffix) {
            cookies.push((jar, cookie));
        }
    }
    Ok(cookies)
}

/// `moz_cookies.expiry` was in seconds and is in milliseconds in newer
/// versions. No cookie expires after the year 5000, which is 10^11 seconds.
fn expiry_to_ms(expiry: i64) -> i64 {
    if expiry > 100_000_000_000 {
        expiry
    } else {
        expiry.saturating_mul(1000)
    }
}

/// The session store Firefox wrote last: `sessionstore-backups/recovery.jsonlz4`
/// while it runs, `sessionstore.jsonlz4` once it has closed.
pub fn session_store(profile: &Path) -> Option<PathBuf> {
    [
        profile.join("sessionstore-backups/recovery.jsonlz4"),
        profile.join("sessionstore.jsonlz4"),
    ]
    .into_iter()
    .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
    .max_by_key(|(modified, _)| *modified)
    .map(|(_, p)| p)
}

/// The session cookies in a session store file.
pub fn session_cookies(path: &Path) -> Result<Vec<JarCookie>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let json = decode_mozlz4(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let store: serde_json::Value =
        serde_json::from_slice(&json).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(cookies_in_store(&store))
}

/// Mozilla's LZ4 framing: `mozLz40\0`, the decompressed size as a 32-bit
/// little-endian number, then one LZ4 block.
pub fn decode_mozlz4(bytes: &[u8]) -> Result<Vec<u8>, String> {
    const MAGIC: &[u8] = b"mozLz40\0";
    if bytes.len() < 12 || &bytes[..8] != MAGIC {
        return Err("not a mozLz4 file".into());
    }
    let size = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    lz4_flex::block::decompress(&bytes[12..], size).map_err(|e| format!("LZ4: {e}"))
}

fn cookies_in_store(store: &serde_json::Value) -> Vec<JarCookie> {
    let now = crate::cookie::now_ms();
    let Some(list) = store.get("cookies").and_then(|c| c.as_array()) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|c| {
            let s = |k: &str| c.get(k).and_then(|v| v.as_str()).map(str::to_string);
            let b = |k: &str| c.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
            let jar = Jar::from_object(c.get("originAttributes"))?;
            let (domain, host_only) = split_host(&s("host")?);
            Some((
                jar,
                Cookie {
                    name: s("name")?,
                    value: s("value").unwrap_or_default(),
                    domain,
                    host_only,
                    path: s("path").unwrap_or_else(|| "/".into()),
                    secure: b("secure"),
                    http_only: b("httponly"),
                    same_site: SameSite::from_firefox(
                        c.get("sameSite").and_then(|v| v.as_i64()).unwrap_or(256),
                    ),
                    expiry_ms: None,
                    creation_ms: now,
                    last_access_ms: now,
                },
            ))
        })
        .collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const SCHEMA: &str = "CREATE TABLE moz_cookies (id INTEGER PRIMARY KEY, \
        originAttributes TEXT NOT NULL DEFAULT '', name TEXT, value TEXT, host TEXT, path TEXT, \
        expiry INTEGER, lastAccessed INTEGER, creationTime INTEGER, isSecure INTEGER, \
        isHttpOnly INTEGER, inBrowserElement INTEGER DEFAULT 0, sameSite INTEGER DEFAULT 0, \
        schemeMap INTEGER DEFAULT 0, isPartitionedAttributeSet INTEGER DEFAULT 0, \
        CONSTRAINT moz_uniqueid UNIQUE (name, host, path, originAttributes))";

    /// A `cookies.sqlite` as Firefox writes it, with GitHub's session in the
    /// default jar, another account's in a container, and a partitioned and an
    /// unrelated cookie.
    pub fn fixture(path: &Path) {
        let db = rusqlite::Connection::open(path).unwrap();
        db.execute_batch(SCHEMA).unwrap();
        let mut insert = db
            .prepare(
                "INSERT INTO moz_cookies (originAttributes, name, value, host, path, expiry, \
                 lastAccessed, creationTime, isSecure, isHttpOnly, sameSite) \
                 VALUES (?, ?, ?, ?, '/', ?, 1700000000000000, 1700000000000000, 1, ?, ?)",
            )
            .unwrap();
        let rows: &[(&str, &str, &str, &str, i64, i64, i64)] = &[
            (
                "",
                "user_session",
                "emu-token",
                "github.com",
                1_800_000_000,
                1,
                1,
            ),
            (
                "",
                "__Host-user_session_same_site",
                "emu-token",
                "github.com",
                1_800_000_000,
                1,
                2,
            ),
            (
                "",
                "logged_in",
                "yes",
                ".github.com",
                1_800_000_000_000,
                1,
                1,
            ),
            (
                "",
                "dotcom_user",
                "mona_contoso",
                ".github.com",
                1_800_000_000_000,
                1,
                1,
            ),
            (
                "",
                "saved_user_sessions",
                "222%3Aemu-token",
                "github.com",
                1_800_000_000,
                1,
                1,
            ),
            ("", "_octo", "GH1.1.1.1", ".github.com", 1_800_000_000, 0, 1),
            (
                "^userContextId=2",
                "user_session",
                "other-token",
                "github.com",
                1_800_000_000,
                1,
                1,
            ),
            (
                "^partitionKey=%28https%2Cexample.com%29",
                "_octo",
                "x",
                ".github.com",
                1_800_000_000,
                0,
                0,
            ),
            (
                "",
                "FedAuth",
                "fed",
                "contoso.sharepoint.com",
                1_800_000_000,
                1,
                0,
            ),
            ("", "rtFa", "rt", ".sharepoint.com", 1_800_000_000, 1, 0),
            ("", "SID", "x", ".example.com", 1_800_000_000, 1, 0),
        ];
        for (attrs, name, value, host, expiry, http_only, same_site) in rows {
            insert
                .execute(rusqlite::params![
                    attrs, name, value, host, expiry, http_only, same_site
                ])
                .unwrap();
        }
    }

    pub fn store_fixture() -> Vec<u8> {
        let json = serde_json::json!({
            "version": ["sessionrestore", 1],
            "windows": [],
            "cookies": [
                {"host": "github.com", "value": "rails-session", "path": "/", "name": "_gh_sess",
                 "secure": true, "httponly": true, "sameSite": 1, "originAttributes": {"userContextId": 0}},
                {"host": "github.com", "value": "other", "path": "/", "name": "_gh_sess",
                 "secure": true, "httponly": true, "originAttributes": {"userContextId": 2}},
                {"host": ".example.com", "value": "x", "path": "/", "name": "s",
                 "originAttributes": {"privateBrowsingId": 1}}
            ]
        });
        let raw = serde_json::to_vec(&json).unwrap();
        let mut bytes = b"mozLz40\0".to_vec();
        bytes.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&lz4_flex::block::compress(&raw));
        bytes
    }

    #[test]
    fn the_installs_default_profile_wins() {
        let ini = "[Profile1]\nName=default\nIsRelative=1\nPath=Profiles/a.default\nDefault=1\n\n\
                   [Profile0]\nName=default-release\nIsRelative=1\nPath=Profiles/b.default-release\n\n\
                   [Install4F96D1932A9F858E]\nDefault=Profiles/b.default-release\nLocked=1\n\n\
                   [General]\nStartWithLastProfile=1\nVersion=2\n";
        let root = Path::new("/ff");
        let profiles = parse_profiles(root, ini);
        assert_eq!(profiles.len(), 2);
        let default: Vec<_> = profiles.iter().filter(|p| p.default).collect();
        assert_eq!(default.len(), 1);
        assert_eq!(default[0].path, root.join("Profiles/b.default-release"));
    }

    #[test]
    fn without_an_install_section_default_1_wins() {
        let ini = "[Profile0]\nName=a\nIsRelative=1\nPath=Profiles/a\n\n\
                   [Profile1]\nName=b\nIsRelative=0\nPath=/elsewhere/b\nDefault=1\n";
        let profiles = parse_profiles(Path::new("/ff"), ini);
        assert!(profiles[1].default && !profiles[0].default);
        assert_eq!(profiles[1].path, PathBuf::from("/elsewhere/b"));
    }

    #[test]
    fn reads_cookies_sqlite_by_jar() {
        let dir = crate::tests::scratch("ff-read");
        fixture(&dir.join("cookies.sqlite"));
        let cookies = read_cookies_sqlite(&dir.join("cookies.sqlite")).unwrap();
        // The partitioned cookie is left out.
        assert_eq!(cookies.len(), 10);
        let session = cookies
            .iter()
            .find(|(j, c)| *j == Jar::Default && c.name == "user_session")
            .unwrap();
        assert_eq!(session.1.domain, "github.com");
        assert!(session.1.host_only);
        assert_eq!(
            session.1.expiry_ms,
            Some(1_800_000_000_000),
            "seconds become ms"
        );
        assert_eq!(session.1.creation_ms, 1_700_000_000_000);
        assert_eq!(session.1.same_site, SameSite::Lax);
        let logged_in = cookies.iter().find(|(_, c)| c.name == "logged_in").unwrap();
        assert!(!logged_in.1.host_only);
        assert_eq!(logged_in.1.expiry_ms, Some(1_800_000_000_000), "ms stay ms");
        let strict = cookies
            .iter()
            .find(|(_, c)| c.name == "__Host-user_session_same_site")
            .unwrap();
        assert_eq!(strict.1.same_site, SameSite::Strict);
        assert!(
            cookies
                .iter()
                .any(|(j, c)| *j == Jar::Container(2) && c.name == "user_session")
        );
    }

    #[test]
    fn copies_the_database_with_its_log() {
        let profile = crate::tests::scratch("ff-profile");
        let scratch = crate::tests::scratch("ff-scratch");
        let path = profile.join("cookies.sqlite");
        fixture(&path);
        // Firefox's latest writes sit in the log while it runs.
        let db = rusqlite::Connection::open(&path).unwrap();
        db.pragma_update(None, "journal_mode", "wal").unwrap();
        db.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        db.execute(
            "INSERT INTO moz_cookies (name, value, host, path, expiry, lastAccessed, creationTime, \
             isSecure, isHttpOnly) VALUES ('late', 'x', 'github.com', '/', 1800000000, 0, 0, 1, 1)",
            [],
        )
        .unwrap();
        assert!(profile.join("cookies.sqlite-wal").is_file());
        let cookies = persistent_cookies(&profile, &scratch).unwrap();
        drop(db);
        assert!(cookies.iter().any(|(_, c)| c.name == "late"));
    }

    #[test]
    fn reads_session_cookies_from_the_store() {
        let dir = crate::tests::scratch("ff-store");
        let path = dir.join("recovery.jsonlz4");
        std::fs::write(&path, store_fixture()).unwrap();
        let cookies = session_cookies(&path).unwrap();
        assert_eq!(cookies.len(), 2, "the private window's is left out");
        let (jar, c) = &cookies[0];
        assert_eq!(*jar, Jar::Default);
        assert_eq!(c.name, "_gh_sess");
        assert_eq!(c.expiry_ms, None);
        assert_eq!(c.same_site, SameSite::Lax);
        assert!(c.secure && c.http_only && c.host_only);
        assert_eq!(cookies[1].0, Jar::Container(2));
    }

    #[test]
    fn refuses_what_isnt_mozlz4() {
        assert!(decode_mozlz4(b"{\"cookies\": []}").is_err());
    }
}
