use rusqlite::Connection;

// "PHUB": local file-format marker, not an authentication or encryption boundary.
pub(crate) const APPLICATION_ID: i32 = 0x5048_5542;
pub(crate) const SCHEMA_VERSION: i32 = 29;

pub(crate) fn validate_schema(connection: &Connection, version: i32) -> Result<(), String> {
    let expected = Connection::open_in_memory().map_err(|e| e.to_string())?;
    expected
        .execute_batch(super::migrations::INITIAL)
        .map_err(|e| e.to_string())?;
    if version != SCHEMA_VERSION
        || schema_objects(connection).map_err(|e| e.to_string())?
            != schema_objects(&expected).map_err(|e| e.to_string())?
    {
        return Err(format!("schema does not match database version {version}"));
    }
    let valid: bool = connection.query_row(
        "SELECT count(*)=1 FROM database_state WHERE singleton=1 AND length(generation)=64 AND generation NOT GLOB '*[^0-9a-f]*'",
        [], |r|r.get(0)).map_err(|_|"cannot read sync history")?;
    if !valid {
        return Err("invalid sync history identity".into());
    }
    Ok(())
}
pub(crate) fn schema_objects(
    connection: &Connection,
) -> rusqlite::Result<Vec<(String, String, String, String)>> {
    connection.prepare(
        "SELECT type, name, tbl_name, sql FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*' ORDER BY type, name"
    )?.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?.collect()
}
