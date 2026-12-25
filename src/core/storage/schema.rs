use rusqlite::Connection;

// "PHUB": local file-format marker, not an authentication or encryption boundary.
pub(crate) const APPLICATION_ID: i32 = 0x5048_5542;
pub(crate) const SCHEMA_VERSION: i32 = 30 + super::migrations::STEPS.len() as i32;

pub(crate) fn validate_schema(connection: &Connection, version: i32) -> Result<(), String> {
    let expected = Connection::open_in_memory().map_err(|e| e.to_string())?;
    expected
        .execute_batch(super::migrations::INITIAL)
        .map_err(|e| e.to_string())?;
    if !(30..=SCHEMA_VERSION).contains(&version) {
        return Err(super::migrations::old_schema_error(version));
    }
    for step in &super::migrations::STEPS[..(version - 30) as usize] {
        expected.execute_batch(step).map_err(|e| e.to_string())?;
    }
    if structure(connection).map_err(|e| e.to_string())?
        != structure(&expected).map_err(|e| e.to_string())?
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

// Compare SQLite's resolved metadata, including implicit unique indexes and foreign keys.
// CHECK expressions, partial/expression indexes and view bodies are not exposed by PRAGMA.
fn structure(c: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut result = Vec::new();
    for sql in [
        "SELECT json_array(name,type,wr,strict) FROM pragma_table_list
         WHERE schema='main' AND name NOT GLOB 'sqlite_*' ORDER BY name",
        "SELECT json_array(t.name,x.name,x.type,x.[notnull],x.dflt_value,x.pk,x.hidden)
         FROM sqlite_schema t JOIN pragma_table_xinfo(t.name) x
         WHERE t.type='table' AND t.name NOT GLOB 'sqlite_*' ORDER BY t.name,x.cid",
        "SELECT json_array(t.name,f.[table],f.[from],f.[to],f.on_update,f.on_delete,f.seq)
         FROM sqlite_schema t JOIN pragma_foreign_key_list(t.name) f
         WHERE t.type='table' ORDER BY t.name,f.id,f.seq",
        "SELECT json_array(t.name,i.name,i.[unique],i.origin,i.partial,x.cid,x.desc,x.coll,x.key)
         FROM sqlite_schema t JOIN pragma_index_list(t.name) i JOIN pragma_index_xinfo(i.name) x
         WHERE t.type='table' AND t.name NOT GLOB 'sqlite_*' ORDER BY t.name,i.name,x.seqno",
    ] {
        for row in c.prepare(sql)?.query_map([], |r| r.get::<_, String>(0))? {
            result.push(row?);
        }
    }
    let mut stmt = c.prepare(
        "SELECT type,name,sql FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*' ORDER BY type,name",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let kind: String = row.get(0)?;
        let name: String = row.get(1)?;
        let sql: String = row.get(2)?;
        result.push(format!(
            "{kind}:{name}:{}",
            invariants(&sql, kind == "table")
        ));
    }
    Ok(result)
}

// Ignore layout and comments outside quoted literals. For tables retain only
// constraints that SQLite's structural metadata does not describe.
fn invariants(mut sql: &str, table: bool) -> String {
    let mut out = String::new();
    let mut depth = 0;
    let mut checking = false;
    while !sql.is_empty() {
        if sql.starts_with("--") {
            sql = sql.split_once('\n').map_or("", |(_, tail)| tail);
            continue;
        }
        if sql.starts_with("/*") {
            sql = sql.split_once("*/").map_or("", |(_, tail)| tail);
            continue;
        }
        let ch = sql.chars().next().unwrap();
        let n = if matches!(ch, '\'' | '"' | '\x60' | '[') {
            let end = if ch == '[' { ']' } else { ch };
            sql[1..].find(end).map_or(sql.len(), |i| i + 2)
        } else if ch.is_ascii_alphanumeric() || ch == '_' {
            sql.find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .unwrap_or(sql.len())
        } else {
            ch.len_utf8()
        };
        let (token, tail) = sql.split_at(n);
        sql = tail;
        if ch.is_whitespace() {
            continue;
        }
        if token.eq_ignore_ascii_case("check") {
            checking = true;
        }
        if !table || checking || token.eq_ignore_ascii_case("autoincrement") {
            if ch.is_ascii_alphabetic() {
                out.push_str(&token.to_ascii_lowercase());
            } else {
                out.push_str(token);
            }
            out.push(' ');
        }
        if checking {
            if ch == '(' {
                depth += 1;
            }
            if ch == ')' {
                depth -= 1;
                checking = depth != 0;
            }
        }
    }
    out
}
