//! Schema 22 client progress and module ownership of retained activity.
use super::database::no_violations;
use rusqlite::Connection;

#[cfg(test)]
mod tests;

pub(super) fn validate(connection: &Connection) -> Result<(), String> {
    // For scoped clients -1 means no unacknowledged page, including after ACK.
    // A nonnegative value freezes even an empty page whose next cursor equals ACK.
    no_violations(
        connection,
        "SELECT count(*) FROM devices WHERE sync_scope NOT IN ('all','time','finance','material','mail','vault')
         OR baseline_target<0 OR baseline_target>(SELECT coalesce(max(sequence),0) FROM sync_changes)
         OR (sync_scope='all' AND baseline_target!=0)
         OR (sync_scope!='all' AND (
             (baseline_seen_cursor>=0 AND acknowledged_cursor>baseline_seen_cursor)
             OR (baseline_required=1 AND (acknowledged_cursor>baseline_target OR baseline_seen_cursor>baseline_target))
             OR (baseline_required=0 AND acknowledged_cursor<baseline_target)))",
    )?;
    // Enum validity cannot prove a client's original scope. Retained activity can
    // still disprove a scope that would never have been allowed to create it.
    no_violations(
        connection,
        "WITH activity(client_id,entity_type) AS (
            SELECT device_id,entity_type FROM sync_changes
            UNION ALL SELECT device_id,'record' FROM sync_requests
            UNION ALL SELECT device_id,'todo' FROM todo_requests
            UNION ALL SELECT device_id,'event' FROM event_requests
            UNION ALL SELECT device_id,'series' FROM series_requests
            UNION ALL SELECT device_id,'project' FROM project_requests
            UNION ALL SELECT device_id,'todo_series' FROM todo_series_requests
            UNION ALL SELECT device_id,'finance' FROM finance_requests
            UNION ALL SELECT device_id,'material' FROM material_requests
            UNION ALL SELECT device_id,'vault' FROM vault_requests
            UNION ALL SELECT device_id,'mail' FROM mail_requests
            UNION ALL SELECT client_id,entity_type FROM sync_conflicts
            UNION ALL SELECT d.client_id,c.entity_type FROM sync_decisions d JOIN sync_conflicts c ON c.id=d.conflict_id
            UNION ALL SELECT actor_device_id,'mail' FROM mail_effect_receipts
            UNION ALL SELECT client_id,'mail' FROM mail_authorizations
         ) SELECT count(*) FROM activity a JOIN devices d ON d.id=a.client_id
         WHERE NOT (d.sync_scope='all'
             OR (d.sync_scope='time' AND a.entity_type IN ('todo','event','series','project','todo_series'))
             OR (d.sync_scope IN ('finance','material','mail','vault') AND d.sync_scope=a.entity_type))",
    )?;
    let version: i32 = connection
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(|_| "cannot read client schema version")?;
    if version >= 23 {
        no_violations(
            connection,
            "SELECT count(*) FROM mail_hosted_provisions p LEFT JOIN devices d ON d.id=p.actor_id WHERE d.id IS NULL OR d.sync_scope NOT IN ('all','mail')",
        )?;
    }
    Ok(())
}
