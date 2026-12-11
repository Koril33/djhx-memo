//! Independent SQLite snapshots and defensive validation of imported schemas.

use super::*;
use crate::db::MIGRATIONS;
use rusqlite::backup::{Backup, StepResult};
use rusqlite::config::DbConfig;
use rusqlite::limits::Limit;
use rusqlite::{Connection, OpenFlags};
use std::collections::HashSet;
use std::io::SeekFrom;
use std::time::{Duration, Instant};

const BUSY: Duration = Duration::from_secs(5);
const SCHEMA_BYTES: u64 = 512 * 1024;
const SCHEMA_ROWS: usize = 256;

fn nofollow_path(path: &Path) -> Result<PathBuf> {
    let directory = path.parent().ok_or(BackupError::Path)?;
    let name = path.file_name().ok_or(BackupError::Path)?;
    // SQLite's NOFOLLOW applies to all path components. Android Context
    // paths can include an OS-owned /data/user alias. Resolve the parent
    // while preserving NOFOLLOW for the checked private database leaf.
    Ok(directory.canonicalize()?.join(name))
}

fn connection_limits(db: &Connection) -> Result<()> {
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    db.pragma_update(None, "cache_size", -2048)?;
    db.pragma_update(None, "mmap_size", 0)?;
    db.busy_timeout(BUSY)?;
    Ok(())
}

pub(super) fn snapshot(source: &Connection, target: &Path, canceled: &AtomicBool) -> Result<()> {
    check_cancel(canceled)?;
    source.pragma_update(None, "cache_size", -2048)?;
    let (pages, page_size): (i64, i64) = (
        source.pragma_query_value(None, "page_count", |row| row.get(0))?,
        source.pragma_query_value(None, "page_size", |row| row.get(0))?,
    );
    if pages.saturating_mul(page_size) as u64 > DB_MAX {
        return Err(BackupError::Limit);
    }

    File::create_new(target)?;
    let mut destination = Connection::open_with_flags(
        nofollow_path(target)?,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    connection_limits(&destination)?;
    destination.pragma_update(None, "synchronous", "FULL")?;
    {
        let backup = Backup::new(source, &mut destination)?;
        let mut blocked_at: Option<Instant> = None;
        loop {
            check_cancel(canceled)?;
            match backup.step(256)? {
                StepResult::Done => break,
                StepResult::More => {
                    blocked_at = None;
                    if (backup.progress().pagecount as u64).saturating_mul(page_size as u64)
                        > DB_MAX
                    {
                        return Err(BackupError::Limit);
                    }
                }
                StepResult::Busy | StepResult::Locked => {
                    if blocked_at.get_or_insert_with(Instant::now).elapsed() >= BUSY {
                        return Err(BackupError::Busy);
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                _ => return Err(BackupError::Schema),
            }
        }
    }
    destination.pragma_update(None, "journal_mode", "DELETE")?;
    if destination.pragma_query_value(None, "journal_mode", |row| row.get::<_, String>(0))?
        != "delete"
    {
        return Err(BackupError::Busy);
    }
    drop(destination);
    let file = fs::OpenOptions::new().read(true).write(true).open(target)?;
    if file.metadata()?.len() > DB_MAX {
        return Err(BackupError::Limit);
    }
    file.sync_all()?;
    Ok(())
}

/// SQLite initializes sqlite_schema when it prepares its first query. Bound
/// the size of that tree before allowing SQLite to parse any supplied SQL.
/// https://www.sqlite.org/fileformat2.html#b_tree_pages
fn admit_schema(path: &Path, canceled: &AtomicBool) -> Result<()> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    if length > DB_MAX {
        return Err(BackupError::Limit);
    }
    let mut header = [0; 100];
    file.read_exact(&mut header)
        .map_err(|_| BackupError::Corrupt)?;
    if &header[..16] != b"SQLite format 3\0" || header[18..20] != [1, 1] {
        return Err(BackupError::Schema);
    }
    let page_size = match be16(&header[16..])? {
        1 => 65536usize,
        n if (512..=32768).contains(&n) && n.is_power_of_two() => n as usize,
        _ => return Err(BackupError::Schema),
    };
    let last_page = length / page_size as u64;
    if !length.is_multiple_of(page_size as u64) || last_page == 0 {
        return Err(BackupError::Corrupt);
    }

    let mut page = vec![0u8; page_size];
    let mut pending = vec![1u32];
    let mut seen = HashSet::new();
    let mut entries = 0usize;
    let mut payload = 0u64;
    while let Some(number) = pending.pop() {
        check_cancel(canceled)?;
        if number == 0 || number as u64 > last_page || !seen.insert(number) {
            return Err(BackupError::Corrupt);
        }
        if seen.len() > SCHEMA_ROWS * 2 {
            return Err(BackupError::Limit);
        }
        file.seek(SeekFrom::Start(u64::from(number - 1) * page_size as u64))?;
        file.read_exact(&mut page)?;
        let page = &page[..page_size - header[20] as usize];
        let start = if number == 1 { 100 } else { 0 };
        let interior = match page[start] {
            0x05 => true,
            0x0d => false,
            _ => return Err(BackupError::Corrupt),
        };
        let cells = be16(&page[start + 3..])? as usize;
        let pointers = start + if interior { 12 } else { 8 };
        if cells > SCHEMA_ROWS || pointers + cells * 2 > page.len() {
            return Err(BackupError::Limit);
        }
        if interior {
            pending.push(be32(&page[start + 8..])?);
        }
        for i in 0..cells {
            let offset = be16(&page[pointers + i * 2..])? as usize;
            if offset < pointers + cells * 2 || offset >= page.len() {
                return Err(BackupError::Corrupt);
            }
            if interior {
                pending.push(be32(&page[offset..])?);
                if pending.len() > SCHEMA_ROWS * 2 {
                    return Err(BackupError::Limit);
                }
            } else {
                entries += 1;
                payload = payload
                    .checked_add(varint(&page[offset..])?)
                    .ok_or(BackupError::Limit)?;
                if entries > SCHEMA_ROWS || payload > SCHEMA_BYTES {
                    return Err(BackupError::Limit);
                }
            }
        }
    }
    Ok(())
}

fn be16(bytes: &[u8]) -> Result<u16> {
    let a = bytes.get(..2).ok_or(BackupError::Corrupt)?;
    Ok(u16::from_be_bytes(a.try_into().unwrap()))
}

fn be32(bytes: &[u8]) -> Result<u32> {
    let a = bytes.get(..4).ok_or(BackupError::Corrupt)?;
    Ok(u32::from_be_bytes(a.try_into().unwrap()))
}

fn varint(bytes: &[u8]) -> Result<u64> {
    let mut value = 0u64;
    for (i, byte) in bytes.iter().copied().take(9).enumerate() {
        if i == 8 {
            return Ok((value << 8) | byte as u64);
        }
        value = (value << 7) | (byte & 127) as u64;
        if byte < 128 {
            return Ok(value);
        }
    }
    Err(BackupError::Corrupt)
}

type Object = (String, String, String, Option<String>);

fn schema_objects(db: &Connection) -> Result<Vec<Object>> {
    let mut statement = db
        .prepare("SELECT type,name,tbl_name,sql FROM sqlite_schema ORDER BY type,name LIMIT 257")?;
    let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    rows.collect::<std::result::Result<_, _>>()
        .map_err(Into::into)
}

pub(super) fn latest_version() -> i32 {
    MIGRATIONS.len() as i32
}

fn known(version: i32) -> Result<&'static [&'static str]> {
    if version <= 0 {
        return Err(BackupError::Schema);
    }
    MIGRATIONS
        .get(..version as usize)
        .ok_or(BackupError::Schema)
}

pub(super) fn migration_hash(version: i32) -> Result<String> {
    let mut hasher = Sha256::new();
    for (i, sql) in known(version)?.iter().enumerate() {
        let digest = Sha256::digest(sql.as_bytes());
        hasher.update(format!("{}:{digest:x}\n", i + 1).as_bytes());
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub(super) fn open_readonly(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(
        nofollow_path(path)?,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    connection_limits(&db)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)?;
    db.pragma_update(None, "query_only", true)?;
    db.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)?;
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, 16 * 1024 * 1024)?;
    db.set_limit(Limit::SQLITE_LIMIT_SQL_LENGTH, 64 * 1024)?;
    db.set_limit(Limit::SQLITE_LIMIT_EXPR_DEPTH, 64)?;
    Ok(db)
}

pub(super) fn verify(
    path: &Path,
    version: i32,
    expected_hash: &str,
    canceled: &AtomicBool,
) -> Result<Connection> {
    let migrations = known(version)?;
    if migration_hash(version)? != expected_hash {
        return Err(BackupError::Schema);
    }
    admit_schema(path, canceled)?;
    let db = open_readonly(path)?;
    if db.pragma_query_value(None, "user_version", |r| r.get::<_, i32>(0))? != version {
        return Err(BackupError::Schema);
    }

    let template = Connection::open_in_memory()?;
    template.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations(version INTEGER PRIMARY KEY, checksum TEXT NOT NULL, applied_at TEXT NOT NULL)",
    )?;
    for sql in migrations {
        template.execute_batch(sql)?;
    }
    if schema_objects(&db)? != schema_objects(&template)? {
        return Err(BackupError::Schema);
    }
    drop(template);

    let mut statement =
        db.prepare("SELECT version,checksum FROM schema_migrations ORDER BY version")?;
    let mut rows = statement.query([])?;
    for (index, sql) in migrations.iter().enumerate() {
        let row = rows.next()?.ok_or(BackupError::Schema)?;
        if row.get::<_, i32>(0)? != index as i32 + 1
            || row.get::<_, String>(1)? != format!("{:x}", Sha256::digest(sql.as_bytes()))
        {
            return Err(BackupError::Schema);
        }
    }
    if rows.next()?.is_some() {
        return Err(BackupError::Schema);
    }
    drop(rows);
    drop(statement);

    integrity(&db, canceled)?;
    Ok(db)
}

fn integrity(db: &Connection, canceled: &AtomicBool) -> Result<()> {
    check_cancel(canceled)?;
    let finished = AtomicBool::new(false);
    let interrupter = db.get_interrupt_handle();
    let outcome = std::thread::scope(|scope| {
        scope.spawn(|| {
            while !finished.load(Ordering::Acquire) {
                if canceled.load(Ordering::Acquire) {
                    interrupter.interrupt();
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let result = db.query_row("PRAGMA integrity_check(1)", [], |r| r.get::<_, String>(0));
        finished.store(true, Ordering::Release);
        result
    });
    check_cancel(canceled)?;
    if outcome? != "ok" {
        return Err(BackupError::Corrupt);
    }
    Ok(())
}
