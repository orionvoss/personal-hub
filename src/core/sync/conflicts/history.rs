use super::*;

pub(crate) fn historical(
    c: &Connection,
    kind: &str,
    id: &str,
    version: Option<i64>,
) -> Result<Value, ApiError> {
    let column = match kind {
        "record" => "record_id",
        "todo" => "todo_id",
        "event" => "event_id",
        "series" => "series_id",
        "todo_series" => "todo_series_id",
        "vault" => "vault_id",
        "mail" => "mail_id",
        "material" => "material_id",
        "project" => "project_id",
        "finance" => "finance_id",
        _ => return Err(ApiError::bad_request("invalid_entity_type")),
    };
    if version == Some(0) {
        return Ok(Value::Null);
    }
    let predicate = if version.is_some() {
        " AND version=?2"
    } else {
        ""
    };
    let schema: i32 = c.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let extra = if schema >= 15 {
        "project_id,project_data,relations"
    } else {
        "NULL,NULL,NULL"
    };
    let execution = if schema >= 16 {
        "todo_extra_plans,todo_completed_at"
    } else {
        "NULL,NULL"
    };
    let recurring = if schema >= 17 {
        "todo_source,todo_skipped,todo_series_id,todo_series_data"
    } else {
        "NULL,NULL,NULL,NULL"
    };
    let material_columns = if schema >= 20 {
        "material_id,material_data"
    } else {
        "NULL,NULL"
    };
    let mail_columns = if schema >= 19 {
        "mail_id,mail_data"
    } else {
        "NULL,NULL"
    };
    let vault_columns = if schema >= 18 {
        "vault_id,vault_data"
    } else {
        "NULL,NULL"
    };
    let sql = format!(
        "SELECT sequence,record_id,version,deleted,content,device_id,entity_type,todo_id,title,completed,event_id,event_data,series_id,series_data,deadline,plan,finance_id,finance_data,{extra},{execution},{recurring},{vault_columns},{mail_columns},{material_columns} FROM sync_changes WHERE {column}=?1{predicate} ORDER BY version DESC LIMIT 1"
    );
    let mut statement = c.prepare(&sql)?;
    let row = if let Some(version) = version {
        statement.query_row(
            rusqlite::params![id, version],
            super::super::snapshots::from_row,
        )
    } else {
        statement.query_row([id], super::super::snapshots::from_row)
    }
    .optional()?;
    Ok(row.map(|r| r[kind].clone()).unwrap_or(Value::Null))
}
