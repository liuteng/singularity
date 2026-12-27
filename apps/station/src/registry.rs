// SQLite is shared by the station, local CLI and console. Serialize ticket
// consumption and approvals inside one immediate transaction across processes.
use super::*;
use rusqlite::{Connection as Db, TransactionBehavior, params};
pub(super) fn open() -> Result<Db> {
    let db = Db::open(file("station.sqlite3"))?;
    db.pragma_update(None, "secure_delete", "ON")?;
    db.busy_timeout(Duration::from_secs(3))?;
    Ok(db)
}
// Keep unrelated memberships and tickets untouched when a single invitation changes.
fn sync_rows<T: PartialEq>(
    db: &Db,
    before: &BTreeMap<String, T>,
    after: &BTreeMap<String, T>,
    delete: &str,
    upsert: &str,
    encode: impl Fn(&T) -> Result<String>,
) -> Result<()> {
    for key in before.keys().filter(|key| !after.contains_key(*key)) {
        db.execute(delete, [key])?;
    }
    for (key, value) in after {
        if before.get(key) != Some(value) {
            db.execute(upsert, params![key, encode(value)?])?;
        }
    }
    Ok(())
}
fn store(db: &Db, before: &Registry, after: &Registry) -> Result<()> {
    sync_rows(
        db,
        &before.members,
        &after.members,
        "DELETE FROM devices WHERE id=?",
        "INSERT INTO devices VALUES(?,?) ON CONFLICT(id) DO UPDATE SET name=excluded.name",
        |name| Ok(name.clone()),
    )?;
    sync_rows(
        db,
        &before.pending,
        &after.pending,
        "DELETE FROM applications WHERE id=?",
        "INSERT INTO applications VALUES(?,?) ON CONFLICT(id) DO UPDATE SET ticket=excluded.ticket",
        |ticket| Ok(ticket.clone()),
    )?;
    sync_rows(
        db,
        &before.codes,
        &after.codes,
        "DELETE FROM invites WHERE digest=?",
        "INSERT INTO invites VALUES(?,?) ON CONFLICT(digest) DO UPDATE SET details=excluded.details",
        |ticket| Ok(serde_json::to_string(ticket)?),
    )
}
pub(crate) fn migrate() -> Result<()> {
    let mut db = open()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version == 0 {
        let mut old: Registry = match fs::read(file("enrollment.json")) {
            Ok(b) => serde_json::from_slice(&b)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Registry::default(),
            Err(e) => return Err(e.into()),
        };
        old.codes.retain(|key, t| {
            t.active(now().unwrap_or(u64::MAX)) && old.pending.values().any(|k| k == key)
        });
        tx.execute_batch(
            "CREATE TABLE devices(id TEXT PRIMARY KEY,name TEXT NOT NULL);
        CREATE TABLE applications(id TEXT PRIMARY KEY,ticket TEXT NOT NULL);
        CREATE TABLE invites(digest TEXT PRIMARY KEY,details TEXT NOT NULL);

        PRAGMA user_version=1;",
        )?;
        store(&tx, &Registry::default(), &old)?;
    } else {
        ensure!(version == 1, "unsupported station database");
    }
    tx.execute_batch("DROP TABLE IF EXISTS login; CREATE TABLE IF NOT EXISTS console_admin(id INTEGER PRIMARY KEY CHECK(id=1),username TEXT NOT NULL,hash TEXT NOT NULL,generation TEXT NOT NULL);")?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS station_policy(
            id INTEGER PRIMARY KEY CHECK(id=1),
            require_invite INTEGER NOT NULL CHECK(require_invite IN (0,1)) DEFAULT 1
        );
        INSERT OR IGNORE INTO station_policy(id) VALUES(1);",
    )?;
    tx.commit()?;
    Ok(())
}

pub(super) fn requires_invite() -> Result<bool> {
    Ok(open()?.query_row(
        "SELECT require_invite FROM station_policy WHERE id=1",
        [],
        |row| row.get::<_, i64>(0),
    )? != 0)
}

pub(super) fn set_requires_invite(required: bool) -> Result<()> {
    let changed = open()?.execute(
        "UPDATE station_policy SET require_invite = ? WHERE id=1",
        [required],
    )?;
    ensure!(changed == 1, "missing station policy");
    Ok(())
}

// Serialize policy checks and capacity reservations with invite redemption.
pub(super) fn register_open(id: &str) -> Result<&'static str> {
    let mut db = open()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let required: i64 = tx.query_row(
        "SELECT require_invite FROM station_policy WHERE id=1",
        [],
        |r| r.get(0),
    )?;
    if required != 0 {
        return Ok("required");
    }
    let legacy = legacy_names()?;
    if legacy.contains_key(id)
        || tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM devices WHERE id=?)",
            [id],
            |r| r.get::<_, bool>(0),
        )?
    {
        return Ok("joined");
    }
    // An earlier application already occupies a slot for this identity.
    let occupied: usize = tx.query_row(
        "SELECT (SELECT COUNT(*) FROM devices) + (SELECT COUNT(*) FROM applications WHERE id != ?)",
        [id],
        |r| r.get(0),
    )?;
    if occupied + legacy.len() >= 64 {
        return Ok("full");
    }
    tx.execute("DELETE FROM applications WHERE id=?", [id])?;
    tx.execute("INSERT INTO devices VALUES(?,?)", params![id, name(id)])?;
    tx.commit()?;
    Ok("joined")
}

fn pairs(db: &Db, sql: &str) -> Result<BTreeMap<String, String>> {
    let mut q = db.prepare(sql)?;
    Ok(q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}
pub(crate) fn members() -> Result<BTreeMap<String, String>> {
    pairs(&open()?, "SELECT id,name FROM devices")
}
pub(super) fn edit<T>(f: impl FnOnce(&mut Registry, u64) -> Result<T>) -> Result<T> {
    let mut db = open()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut data = Registry {
        members: pairs(&tx, "SELECT id,name FROM devices")?,
        pending: pairs(&tx, "SELECT id,ticket FROM applications")?,
        codes: BTreeMap::new(),
    };
    for (key, json) in pairs(&tx, "SELECT digest,details FROM invites")? {
        data.codes.insert(key, serde_json::from_str(&json)?);
    }
    let time = now()?;
    let before = data.clone();
    data.pending
        .retain(|_, k| data.codes.get(k).is_some_and(|t| t.active(time)));
    let result = f(&mut data, time)?;
    data.codes.retain(|_, t| t.active(time));
    for (key, t) in &mut data.codes {
        if t.remaining == 0 && !data.pending.values().any(|k| k == key) {
            t.plain.clear();
            t.remark.clear();
        }
    }
    if before != data {
        store(&tx, &before, &data)?;
    }
    tx.commit()?;
    Ok(result)
}
