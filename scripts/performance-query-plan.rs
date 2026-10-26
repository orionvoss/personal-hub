//! Offline performance fixture inspection with the application's exact SQLite.
use rusqlite::{Connection, OpenFlags};
use serde_json::json;
use std::{
    collections::BTreeMap,
    error::Error,
    io::{self, Read},
    path::Path,
};
fn main() -> Result<(), Box<dyn Error>> {
    let path = std::env::args().nth(1).ok_or("missing temporary fixture")?;
    if !Path::new(&path)
        .parent()
        .and_then(Path::file_name)
        .and_then(|p| p.to_str())
        .is_some_and(|p| p.starts_with("personal-hub-performance-"))
    {
        return Err("only the performance script's temporary fixtures are accepted".into());
    }
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    let queries: BTreeMap<String, String> = serde_json::from_str(&input)?;
    let mut plans = BTreeMap::new();
    for (label, sql) in queries {
        let rows = connection
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
            .query_map([], |r| r.get::<_, String>(3))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        plans.insert(label, rows);
    }
    println!(
        "{}",
        json!({"sqlite_version":rusqlite::version(),"plans":plans})
    );
    Ok(())
}
