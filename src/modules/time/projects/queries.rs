use super::model::Project;
use crate::core::{
    http::{ApiError, Reply},
    identity::valid_id,
};
use rusqlite::{Connection, OptionalExtension, Row};
use serde_json::json;
impl Project {
    pub(crate) fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            version: row.get(1)?,
            deleted: row.get(2)?,
            data: row
                .get::<_, Option<String>>(3)?
                .map(|s| serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery))
                .transpose()?,
        })
    }
}
pub(super) fn read(c: &Connection, id: &str) -> Result<Reply, ApiError> {
    if !valid_id(id) {
        return Err(ApiError::bad_request("invalid_project_id"));
    }
    let p = c
        .query_row(
            "SELECT id,version,deleted,data FROM time_projects WHERE id=?1 AND deleted=0",
            [id],
            Project::from_row,
        )
        .optional()?
        .ok_or_else(|| ApiError::not_found("project_not_found"))?;
    Ok(Reply::ok(json!({"project":p})))
}
pub(super) fn list(c: &Connection) -> Result<Reply, ApiError> {
    let rows=c.prepare("SELECT id,version,deleted,data FROM time_projects WHERE deleted=0 ORDER BY id COLLATE BINARY LIMIT 10001")?.query_map([],Project::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    if rows.len() > 10000 {
        return Err(ApiError::bad_request("project_query_limit"));
    }
    Ok(Reply::ok(json!({"projects":rows})))
}
