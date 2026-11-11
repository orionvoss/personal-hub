use super::*;

pub(crate) fn capture(
    tx: &Transaction<'_>,
    client: &str,
    kind: &str,
    canonical: &str,
    reply: &Reply,
) -> Result<(), ApiError> {
    if reply.status.as_u16() != 409 {
        return Ok(());
    }
    let r: Value = serde_json::from_str(canonical).map_err(|_| ApiError::internal())?;
    let id = entity_id(kind, &r).ok_or_else(ApiError::internal)?;
    let request = r["request_id"].as_str().ok_or_else(ApiError::internal)?;
    let version = r["base_version"].as_i64().ok_or_else(ApiError::internal)?;
    let base = historical(tx, kind, id, Some(version))?;
    let local = local_candidate(kind, &base, &r);
    let key = conflict_id(client, kind, request);
    let generation: String = tx.query_row(
        "SELECT generation FROM sync_history WHERE singleton=1",
        [],
        |r| r.get(0),
    )?;
    tx.execute("INSERT INTO sync_conflicts(id,client_id,entity_type,entity_id,request_id,generation,base_version,base_json,request_json,local_json,remote_json,reason) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",rusqlite::params![key,client,kind,id,request,generation,version,base.to_string(),canonical,local.to_string(),reply.body["current"].to_string(),reply.body["error"].as_str().unwrap_or("business_conflict")])?;
    Ok(())
}
fn conflict_id(client: &str, kind: &str, request: &str) -> String {
    Sha256::digest(format!("conflict-v1\0{client}\0{kind}\0{request}").as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Serialize)]
pub(crate) struct Conflict {
    pub id: String,
    pub client_id: String,
    pub entity_type: String,
    pub entity_id: String,
    pub request_id: String,
    pub generation: String,
    pub base_version: i64,
    pub base: Value,
    pub command: Value,
    pub local: Value,
    pub remote: Value,
    pub reason: String,
    pub resolved: bool,
}

impl Conflict {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            client_id: row.get(1)?,
            entity_type: row.get(2)?,
            entity_id: row.get(3)?,
            request_id: row.get(4)?,
            generation: row.get(5)?,
            base_version: row.get(6)?,
            base: parse(row.get(7)?)?,
            command: parse(row.get(8)?)?,
            local: parse(row.get(9)?)?,
            remote: parse(row.get(10)?)?,
            reason: row.get(11)?,
            resolved: row.get(12)?,
        })
    }

    pub(crate) fn read(connection: &Connection, id: &str) -> Result<Self, ApiError> {
        if !valid_id(id) {
            return Err(ApiError::bad_request("invalid_conflict_id"));
        }
        connection
            .query_row(
                "SELECT id,client_id,entity_type,entity_id,request_id,generation,base_version,
                    base_json,request_json,local_json,remote_json,reason,resolved
             FROM sync_conflicts WHERE id=?1",
                [id],
                Self::from_row,
            )
            .optional()?
            .ok_or_else(|| ApiError::not_found("conflict_not_found"))
    }

    pub(super) fn base_available(&self) -> bool {
        self.base_version == 0 || !self.base.is_null()
    }

    pub(crate) fn snapshot(&self, c: &Connection, version: Option<i64>) -> Result<Value, ApiError> {
        historical(c, &self.entity_type, &self.entity_id, version)
    }

    pub(crate) fn matches_receipt(&self, command: &Value, response: &Value, base: &Value) -> bool {
        self.id == conflict_id(&self.client_id, &self.entity_type, &self.request_id)
            && entity_id(&self.entity_type, command) == Some(self.entity_id.as_str())
            && command["base_version"] == self.base_version
            && command["request_id"] == self.request_id
            && self.command == *command
            && self.remote == response["current"]
            && self.reason == response["error"]
            && self.base == *base
            && self.local == local_candidate(&self.entity_type, base, command)
    }
}
pub(super) fn parse(s: String) -> rusqlite::Result<Value> {
    serde_json::from_str(&s).map_err(|_| rusqlite::Error::InvalidQuery)
}
