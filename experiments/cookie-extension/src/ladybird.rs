//! The browser pane's cookie jar: the `Cookies` table of Ladybird's database
//! in the pane's profile, which Ladybird reads whole when it starts
//! (`LibWebView/CookieJar.cpp`, release 2026.51.1).

use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};

use crate::cookie::{Cookie, SameSite};

/// Ladybird's "latest representable date", which it gives a session cookie
/// (2026.51.1 keeps session cookies in the table too, `persistent` 0).
pub const SESSION_EXPIRY_MS: i64 = 32_503_680_000_000;

/// The app's browser profile (`crates/app/src/state.rs`, `browser_profile`):
/// beside its state on macOS, under `$XDG_DATA_HOME` elsewhere.
/// `scripts/dev.sh` runs one under `target/dev/data/ridgerunner/browser`.
pub fn default_profile() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        return Some(home?.join("Library/Application Support/Ridgerunner/browser"));
    }
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home.map(|h| h.join(".local/share")))?;
    Some(data.join("ridgerunner/browser"))
}

pub fn database(profile: &Path) -> PathBuf {
    profile.join("data/Ladybird.db")
}

const COLUMNS: &str = "name, value, same_site, creation_time, last_access_time, expiry_time, \
                       domain, path, secure, http_only, host_only, persistent, partition_key";

/// Opens the database, checking it has the table as 2026.51.1 left it. One that
/// doesn't exist yet is refused: Ladybird makes it, with its schema versions,
/// the first time the pane opens a page.
pub fn open(db: &Path) -> Result<Connection, String> {
    if !db.is_file() {
        return Err(format!(
            "{} doesn't exist: open a page in the browser pane once, then quit the app",
            db.display()
        ));
    }
    let conn = Connection::open(db).map_err(|e| format!("{}: {e}", db.display()))?;
    conn.busy_timeout(std::time::Duration::from_secs(2))
        .map_err(|e| e.to_string())?;
    let columns: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('Cookies')")
        .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
        .map_err(|e| format!("{}: {e}", db.display()))?;
    for wanted in COLUMNS.split(", ").map(str::trim) {
        if !columns.iter().any(|c| c == wanted) {
            return Err(format!(
                "{}: the Cookies table has no {wanted} column; this spike knows Ladybird 2026.51.1's",
                db.display()
            ));
        }
    }
    Ok(conn)
}

/// Every first-party cookie in the jar. A partitioned one (set in a frame
/// under another site) is left out, as nothing here writes those.
pub fn cookies(conn: &Connection) -> Result<Vec<Cookie>, String> {
    let mut statement = conn
        .prepare(&format!(
            "SELECT {COLUMNS} FROM Cookies WHERE partition_key = ''"
        ))
        .map_err(|e| e.to_string())?;
    let rows = statement
        .query_map([], |row| {
            let persistent: bool = row.get(11)?;
            Ok(Cookie {
                name: row.get(0)?,
                value: row.get(1)?,
                same_site: SameSite::from_ladybird(row.get(2)?),
                creation_ms: row.get(3)?,
                last_access_ms: row.get(4)?,
                expiry_ms: persistent.then(|| row.get(5)).transpose()?,
                domain: row.get(6)?,
                path: row.get(7)?,
                secure: row.get(8)?,
                http_only: row.get(9)?,
                host_only: row.get(10)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

/// Takes `remove` out of the jar and puts `add` in, in one transaction.
pub fn replace(conn: &mut Connection, remove: &[&Cookie], add: &[Cookie]) -> Result<(), String> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    {
        let mut delete = tx
            .prepare(
                "DELETE FROM Cookies WHERE name = ? AND domain = ? AND host_only = ? AND path = ? \
                 AND partition_key = ''",
            )
            .map_err(|e| e.to_string())?;
        for c in remove {
            delete
                .execute(params![c.name, c.domain, c.host_only, c.path])
                .map_err(|e| e.to_string())?;
        }
        let mut insert = tx
            .prepare(&format!(
                "INSERT OR REPLACE INTO Cookies ({COLUMNS}) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, '')"
            ))
            .map_err(|e| e.to_string())?;
        for c in add {
            insert
                .execute(params![
                    c.name,
                    c.value,
                    c.same_site as i64,
                    c.creation_ms,
                    c.last_access_ms,
                    c.expiry_ms.unwrap_or(SESSION_EXPIRY_MS),
                    c.domain,
                    c.path,
                    c.secure,
                    c.http_only,
                    c.host_only,
                    c.expiry_ms.is_some(),
                ])
                .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().map_err(|e| e.to_string())
}

/// A whole, consistent copy of the database beside it, log included, to put
/// back with `restore`.
#[cfg(test)]
pub fn backup(conn: &Connection, db: &Path) -> Result<PathBuf, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut path = db.with_file_name(format!("Ladybird.db.before-cookie-copy-{stamp}"));
    let mut n = 1;
    while path.exists() {
        n += 1;
        path = db.with_file_name(format!("Ladybird.db.before-cookie-copy-{stamp}-{n}"));
    }
    conn.execute("VACUUM INTO ?1", [path.to_string_lossy()])
        .map_err(|e| format!("backing up to {}: {e}", path.display()))?;
    Ok(path)
}

/// Puts a backup back in place of the database. Its log and shared memory
/// go, as they belong to the database being replaced.
pub fn restore(backup: &Path, db: &Path) -> Result<(), String> {
    // Check it's a database with the table before anything is removed.
    open(backup)?;
    for suffix in ["-wal", "-shm"] {
        let side = PathBuf::from(format!("{}{suffix}", db.display()));
        if side.exists() {
            std::fs::remove_file(&side).map_err(|e| format!("{}: {e}", side.display()))?;
        }
    }
    std::fs::copy(backup, db)
        .map_err(|e| format!("{} to {}: {e}", backup.display(), db.display()))?;
    Ok(())
}

/// A process that holds the database open, as `lsof` and `ps` show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    pub pid: String,
    pub name: String,
    /// Its full command line, from `ps`; the name if `ps` can't say.
    pub command: String,
}

impl Holder {
    /// Ladybird's host: the app's browser pane, which reads the jar at its
    /// start and writes it back on a timer. Nothing else does.
    pub fn is_pane(&self) -> bool {
        self.name.starts_with("zgx-ladybird") || self.command.contains("zgx-ladybird-host")
    }
}

/// The other processes that hold the database open, as `lsof` lists them.
/// This process is left out, as it has the database open itself by the time
/// it asks. None if `lsof` isn't there.
pub fn holders(db: &Path) -> Option<Vec<Holder>> {
    let out = std::process::Command::new("lsof")
        .args(["-F", "pc", "--"])
        .arg(db)
        .output()
        .ok()?;
    // lsof exits 1 when nothing holds the file.
    Some(parse_lsof(
        &String::from_utf8_lossy(&out.stdout),
        &std::process::id().to_string(),
    ))
}

fn parse_lsof(text: &str, own: &str) -> Vec<Holder> {
    let mut found: Vec<Holder> = Vec::new();
    let mut pid = String::new();
    for line in text.lines() {
        if let Some(p) = line.strip_prefix('p') {
            pid = p.to_string();
        } else if let Some(c) = line.strip_prefix('c')
            && pid != own
            && !found.iter().any(|h| h.pid == pid)
        {
            let command = std::process::Command::new("ps")
                .args(["-o", "command=", "-p", &pid])
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .filter(|c| !c.is_empty())
                .unwrap_or_else(|| c.to_string());
            found.push(Holder {
                pid: pid.clone(),
                name: c.to_string(),
                command,
            });
        }
    }
    found
}

/// Refuses while the pane's Ladybird host holds the jar, naming it. Any other
/// holder (Spotlight, a backup, a helper writing) doesn't stop a write, as
/// SQLite's locks keep the file whole; it comes back as a note.
pub fn check_closed(db: &Path) -> Result<Vec<String>, String> {
    let Some(holders) = holders(db) else {
        return Ok(vec![
            "no lsof to check that Ridgerunner is closed: make sure it is".into(),
        ]);
    };
    if let Some(pane) = holders.iter().find(|h| h.is_pane()) {
        return Err(format!(
            "Ridgerunner's browser pane holds its cookie jar (pid {}: {}). Quit Ridgerunner; if \
             it isn't running, that process was left behind: kill {}",
            pane.pid, pane.command, pane.pid
        ));
    }
    Ok(holders
        .iter()
        .map(|h| {
            format!(
                "also open in pid {} ({}), which isn't the pane",
                h.pid, h.command
            )
        })
        .collect())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::cookie::sample;

    /// A database as Ladybird 2026.51.1 leaves it: its migrations' last
    /// table, and their version.
    pub fn fixture(path: &Path) -> Connection {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode = wal;
             CREATE TABLE SchemaVersions (store TEXT PRIMARY KEY, version INTEGER NOT NULL);
             INSERT INTO SchemaVersions VALUES ('Cookies', 4);
             CREATE TABLE Cookies (
                 name TEXT, value TEXT,
                 same_site INTEGER CHECK (same_site >= 0 AND same_site <= 3),
                 creation_time INTEGER, last_access_time INTEGER, expiry_time INTEGER,
                 domain TEXT, path TEXT, secure BOOLEAN, http_only BOOLEAN, host_only BOOLEAN,
                 persistent BOOLEAN, partition_key TEXT NOT NULL DEFAULT '',
                 PRIMARY KEY(name, domain, host_only, path, partition_key));",
        )
        .unwrap();
        conn
    }

    #[test]
    fn a_written_cookie_reads_back_the_same() {
        let dir = crate::tests::scratch("lb-roundtrip");
        let db = dir.join("data/Ladybird.db");
        fixture(&db);
        let mut conn = open(&db).unwrap();
        let mut session = sample("_gh_sess", "github.com");
        session.expiry_ms = None;
        session.same_site = SameSite::Strict;
        let mut domain = sample("logged_in", ".github.com");
        domain.http_only = false;
        replace(&mut conn, &[], &[session.clone(), domain.clone()]).unwrap();
        let mut back = cookies(&conn).unwrap();
        back.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(back, vec![session, domain]);
        let (persistent, expiry): (bool, i64) = conn
            .query_row(
                "SELECT persistent, expiry_time FROM Cookies WHERE name = '_gh_sess'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert!(!persistent);
        assert_eq!(
            expiry, SESSION_EXPIRY_MS,
            "as Ladybird stores a session cookie"
        );
    }

    #[test]
    fn a_host_only_and_a_domain_cookie_of_one_name_are_two() {
        let dir = crate::tests::scratch("lb-hostonly");
        let db = dir.join("data/Ladybird.db");
        fixture(&db);
        let mut conn = open(&db).unwrap();
        let a = sample("tz", "github.com");
        let b = sample("tz", ".github.com");
        replace(&mut conn, &[], &[a.clone(), b.clone()]).unwrap();
        assert_eq!(cookies(&conn).unwrap().len(), 2);
        replace(&mut conn, &[&a], &[]).unwrap();
        assert_eq!(cookies(&conn).unwrap(), vec![b]);
    }

    #[test]
    fn backup_and_restore_put_the_jar_back() {
        let dir = crate::tests::scratch("lb-backup");
        let db = dir.join("data/Ladybird.db");
        let held = fixture(&db);
        let mut conn = open(&db).unwrap();
        let personal = sample("user_session", "github.com");
        replace(&mut conn, &[], std::slice::from_ref(&personal)).unwrap();
        let saved = backup(&conn, &db).unwrap();
        let mut emu = sample("user_session", "github.com");
        emu.value = "emu".into();
        replace(&mut conn, &[&personal], &[emu]).unwrap();
        drop(conn);
        drop(held);
        restore(&saved, &db).unwrap();
        let conn = open(&db).unwrap();
        assert_eq!(cookies(&conn).unwrap(), vec![personal]);
    }

    #[test]
    fn only_ladybirds_host_counts_as_the_app() {
        let text = "p11\nczgx-ladybird-ho\nf5\np22\ncmds_stores\np33\nccookie-host\n";
        let found = parse_lsof(text, "33");
        let names: Vec<&str> = found.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(
            names,
            ["zgx-ladybird-ho", "mds_stores"],
            "its own pid left out"
        );
        assert!(
            found[0].is_pane(),
            "lsof cuts names short; the prefix is enough"
        );
        let spotlight = Holder {
            pid: "22".into(),
            name: "mds_stores".into(),
            command: "/System/Library/.../mds_stores".into(),
        };
        assert!(!spotlight.is_pane());
    }

    #[test]
    fn a_missing_database_says_to_open_the_pane() {
        let dir = crate::tests::scratch("lb-missing");
        let err = open(&dir.join("data/Ladybird.db")).err().unwrap();
        assert!(err.contains("open a page in the browser pane"), "{err}");
    }
}
