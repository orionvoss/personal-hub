//! Read-only historical projections; domain rules remain in time.
use super::model::Record;
use rusqlite::Row;
use serde_json::{Value, json};

pub(super) fn from_row(row: &Row<'_>) -> rusqlite::Result<Value> {
    let kind: String = row.get(6)?;
    let mut change = json!({
        "sequence": row.get::<_, i64>(0)?,
        "entity_type": kind,
        "device_id": row.get::<_, String>(5)?,
    });
    if kind == "record" {
        change["record"] = json!(Record {
            id: row.get(1)?,
            version: row.get(2)?,
            deleted: row.get(3)?,
            content: row.get(4)?
        });
    } else if kind == "todo" {
        change["todo"] = json!(crate::modules::time::todos::Todo {
            id: row.get(7)?,
            version: row.get(2)?,
            deleted: row.get(3)?,
            title: row.get(8)?,
            completed: row.get(9)?,
            source: if row.as_ref().column_count() > 23 {
                row.get::<_, Option<String>>(23)?
                    .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
                    .transpose()?
            } else {
                None
            },
            skipped: if row.as_ref().column_count() > 24 {
                row.get::<_, Option<bool>>(24)?.unwrap_or(false)
            } else {
                false
            },
            extra_plans: if row.as_ref().column_count() > 21 {
                row.get::<_, Option<String>>(21)?
                    .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
                    .transpose()?
                    .unwrap_or_default()
            } else {
                Vec::new()
            },
            completed_at: if row.as_ref().column_count() > 22 {
                row.get(22)?
            } else {
                None
            },
            relations: if row.as_ref().column_count() > 20 {
                row.get::<_, Option<String>>(20)?
                    .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
                    .transpose()?
            } else {
                None
            },
            deadline: row
                .get::<_, Option<String>>(14)?
                .map(|s| serde_json::from_str(&s).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        14,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                }))
                .transpose()?,
            plan: row
                .get::<_, Option<String>>(15)?
                .map(|s| serde_json::from_str(&s).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        15,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                }))
                .transpose()?
        });
    } else if kind == "event" {
        let data: Option<String> = row.get(11)?;
        let data = data
            .map(|s| {
                serde_json::from_str(&s).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        11,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })
            })
            .transpose()?;
        change["event"] = json!(crate::modules::time::events::Event {
            id: row.get(10)?,
            version: row.get(2)?,
            deleted: row.get(3)?,
            data
        });
    } else if kind == "series" {
        let encoded: Option<String> = row.get(13)?;
        let data = encoded
            .map(|s| {
                serde_json::from_str(&s).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        13,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })
            })
            .transpose()?;
        change["series"] = json!(crate::modules::time::recurrence::Series {
            id: row.get(12)?,
            version: row.get(2)?,
            deleted: row.get(3)?,
            data
        });
    } else if kind == "todo_series" {
        change["todo_series"] = json!(crate::modules::time::todo_series::TodoSeries {
            id: row.get(25)?,
            version: row.get(2)?,
            deleted: row.get(3)?,
            data: row
                .get::<_, Option<String>>(26)?
                .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
                .transpose()?
        });
    } else if kind == "project" {
        change["project"] = json!(crate::modules::time::projects::Project {
            id: row.get(18)?,
            version: row.get(2)?,
            deleted: row.get(3)?,
            data: row
                .get::<_, Option<String>>(19)?
                .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
                .transpose()?
        });
    } else if kind == "material" {
        let encoded: String = row.get(32)?;
        let snapshot: crate::modules::material::Snapshot =
            serde_json::from_str(&encoded).map_err(|_| rusqlite::Error::InvalidQuery)?;
        if !snapshot.valid()
            || snapshot.id != row.get::<_, String>(31)?
            || snapshot.version != row.get::<_, i64>(2)?
            || snapshot.deleted != row.get::<_, bool>(3)?
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        change["material"] = json!(snapshot);
    } else if kind == "mail" {
        let encoded: String = row.get(30)?;
        let snapshot: crate::modules::mail::Snapshot =
            serde_json::from_str(&encoded).map_err(|_| rusqlite::Error::InvalidQuery)?;
        if !snapshot.valid()
            || snapshot.id != row.get::<_, String>(29)?
            || snapshot.version != row.get::<_, i64>(2)?
            || snapshot.deleted != row.get::<_, bool>(3)?
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        change["mail"] = json!(snapshot);
    } else if kind == "vault" {
        let encoded: String = row.get(28)?;
        let snapshot: crate::modules::vault::Snapshot =
            serde_json::from_str(&encoded).map_err(|_| rusqlite::Error::InvalidQuery)?;
        if !snapshot.valid()
            || snapshot.id != row.get::<_, String>(27)?
            || snapshot.version != row.get::<_, i64>(2)?
            || snapshot.deleted != row.get::<_, bool>(3)?
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        change["vault"] = json!(snapshot);
    } else if kind == "finance" {
        let encoded: String = row.get(17)?;
        change["finance"] =
            serde_json::to_value(crate::modules::finance::decode_snapshot(&encoded)?)
                .map_err(|_| rusqlite::Error::InvalidQuery)?;
    } else {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(change)
}
