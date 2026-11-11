//! Decode the authoritative todo row, retaining all optional persisted fields.
use crate::modules::time::todos::model::Todo;
use rusqlite::Row;
impl Todo {
    pub(crate) fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let encoded: Option<String> = row.get(5)?;
        let deadline = encoded
            .map(|s| {
                serde_json::from_str(&s).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        5,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })
            })
            .transpose()?;
        Ok(Self {
            id: row.get(0)?,
            version: row.get(1)?,
            deleted: row.get(2)?,
            title: row.get(3)?,
            completed: row.get(4)?,
            extra_plans: row
                .get::<_, Option<String>>(8)?
                .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
                .transpose()?
                .unwrap_or_default(),
            completed_at: row.get(9)?,
            source: row
                .get::<_, Option<String>>(10)?
                .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
                .transpose()?,
            skipped: row.get::<_, Option<bool>>(11)?.unwrap_or(false),
            deadline,
            relations: row
                .get::<_, Option<String>>(7)?
                .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
                .transpose()?,
            plan: row
                .get::<_, Option<String>>(6)?
                .map(|s| {
                    serde_json::from_str(&s).map_err(|e| {
                        rusqlite::Error::FromSqlConversionFailure(
                            6,
                            rusqlite::types::Type::Text,
                            Box::new(e),
                        )
                    })
                })
                .transpose()?,
        })
    }
}
