use rusqlite::Connection;

// "PHUB": local file-format marker, not an authentication or encryption boundary.
pub(crate) const APPLICATION_ID: i32 = 0x5048_5542;
pub(crate) const SCHEMA_VERSION: i32 = 26;

pub(crate) fn validate_schema(connection: &Connection, version: i32) -> Result<(), String> {
    if version > 0 {
        let sql = if version == 1 {
            "SELECT id, value FROM _storage_probe LIMIT 0"
        } else {
            "SELECT id, value, revision FROM _storage_probe LIMIT 0"
        };
        connection.prepare(sql).map_err(|error| {
            format!("schema does not match database version {version}: {error}")
        })?;
    }
    if version >= 3 {
        for sql in [
            "SELECT id, token_hash, revoked, acknowledged_cursor FROM devices LIMIT 0",
            "SELECT id, version, deleted, content FROM sync_records LIMIT 0",
            "SELECT sequence, record_id, version, deleted, content, device_id FROM sync_changes LIMIT 0",
            "SELECT device_id, request_id, request_json, response_status, response_json FROM sync_requests LIMIT 0",
        ] {
            connection.prepare(sql).map_err(|error| {
                format!("schema does not match database version {version}: {error}")
            })?;
        }
    }
    if version >= 4 {
        for sql in [
            "SELECT singleton, generation, restored_from_generation, restored_from_backup, restored_at_utc, baseline_sequence FROM sync_history LIMIT 0",
            "SELECT baseline_required, baseline_seen_cursor FROM devices LIMIT 0",
        ] {
            connection.prepare(sql).map_err(|error| {
                format!("schema does not match database version {version}: {error}")
            })?;
        }
        let histories: i64 = connection.query_row(
            "SELECT count(*) FROM sync_history WHERE singleton=1 AND length(generation)=64 AND generation NOT GLOB '*[^0-9a-f]*'",
            [], |row| row.get(0),
        ).map_err(|_| "cannot read sync history")?;
        if histories != 1 {
            return Err("invalid sync history identity".to_owned());
        }
    }
    if version >= 5 {
        for sql in [
            "SELECT id, version, deleted, title, completed FROM todos LIMIT 0",
            "SELECT entity_type, todo_id, title, completed FROM sync_changes LIMIT 0",
            "SELECT device_id, request_id, request_json, response_status, response_json FROM todo_requests LIMIT 0",
        ] {
            connection.prepare(sql).map_err(|error| {
                format!("schema does not match database version {version}: {error}")
            })?;
        }
    }
    if version >= 6 {
        for sql in [
            "SELECT id,version,deleted,data FROM events LIMIT 0",
            "SELECT event_id,event_data FROM sync_changes LIMIT 0",
            "SELECT device_id,request_id,request_json,response_status,response_json FROM event_requests LIMIT 0",
        ] {
            connection.prepare(sql).map_err(|error| {
                format!("schema does not match database version {version}: {error}")
            })?;
        }
    }
    if version >= 7 {
        for sql in [
            "SELECT id,version,deleted,data FROM calendar_series LIMIT 0",
            "SELECT series_id,series_data FROM sync_changes LIMIT 0",
            "SELECT device_id,request_id,request_json,response_status,response_json FROM series_requests LIMIT 0",
        ] {
            connection
                .prepare(sql)
                .map_err(|e| format!("schema does not match database version {version}: {e}"))?;
        }
    }
    if version >= 8 {
        for sql in [
            "SELECT deadline FROM todos LIMIT 0",
            "SELECT deadline FROM sync_changes LIMIT 0",
        ] {
            connection
                .prepare(sql)
                .map_err(|e| format!("schema does not match database version {version}: {e}"))?;
        }
    }
    if version >= 9 {
        for sql in [
            "SELECT plan FROM todos LIMIT 0",
            "SELECT plan FROM sync_changes LIMIT 0",
        ] {
            connection
                .prepare(sql)
                .map_err(|e| format!("schema does not match database version {version}: {e}"))?;
        }
    }
    if version >= 11 {
        for sql in [
            "SELECT id,kind,version,deleted,data,created_at,updated_at FROM finance_entries LIMIT 0",
            "SELECT finance_id,finance_data FROM sync_changes LIMIT 0",
            "SELECT endpoint_id,transaction_id,date,delta FROM finance_postings LIMIT 0",
            "SELECT device_id,request_id,request_json,response_json,response_status,reference_sequence,as_of FROM finance_requests LIMIT 0",
        ] {
            connection
                .prepare(sql)
                .map_err(|e| format!("invalid finance schema: {e}"))?;
        }
    }
    if version >= 13 {
        let owner = if version == 13 {
            "SELECT username,salt,verifier,epoch FROM owner_account LIMIT 0"
        } else {
            "SELECT verifier,epoch FROM owner_access LIMIT 0"
        };
        for sql in [
            owner,
            "SELECT window_start,attempts FROM owner_login_limit WHERE singleton=1",
            "SELECT token_hash,client_id,epoch,program,csrf,created_at,last_seen,expires_at,revoked FROM owner_sessions LIMIT 0",
            "SELECT id,client_id,entity_type,entity_id,request_id,generation,base_version,base_json,request_json,local_json,remote_json,reason,resolved FROM sync_conflicts LIMIT 0",
            "SELECT id,conflict_id,client_id,generation,decision_json,result_status,result_json FROM sync_decisions LIMIT 0",
        ] {
            connection
                .prepare(sql)
                .map_err(|_| "invalid owner/session/conflict schema")?;
        }
    }
    if version >= 15 {
        for sql in [
            "SELECT id,version,deleted,data FROM time_projects LIMIT 0",
            "SELECT project_id,project_data,relations FROM sync_changes LIMIT 0",
            "SELECT relations FROM todos LIMIT 0",
            "SELECT reference_sequence FROM todo_requests LIMIT 0",
            "SELECT device_id,request_id,request_json,response_status,response_json,reference_sequence FROM project_requests LIMIT 0",
        ] {
            connection
                .prepare(sql)
                .map_err(|e| format!("invalid project/relations schema: {e}"))?;
        }
    }
    if version >= 16 {
        for sql in [
            "SELECT extra_plans,completed_at FROM todos LIMIT 0",
            "SELECT todo_extra_plans,todo_completed_at FROM sync_changes LIMIT 0",
        ] {
            connection
                .prepare(sql)
                .map_err(|e| format!("invalid todo execution schema: {e}"))?;
        }
    }
    if version >= 17 {
        for sql in [
            "SELECT id,version,deleted,data FROM todo_series LIMIT 0",
            "SELECT device_id,request_id,request_json,response_status,response_json,reference_sequence FROM todo_series_requests LIMIT 0",
            "SELECT source,skipped FROM todos LIMIT 0",
            "SELECT todo_source,todo_skipped,todo_series_id,todo_series_data FROM sync_changes LIMIT 0",
        ] {
            connection
                .prepare(sql)
                .map_err(|e| format!("invalid recurring todo schema: {e}"))?;
        }
    }
    if version >= 23 {
        connection.prepare("SELECT account_id,request_id,actor_id,generation,base_version,address,encrypted_json,status,receipt_json FROM mail_hosted_provisions LIMIT 0")
            .map_err(|e| format!("invalid hosted mail schema: {e}"))?;
    }
    if version >= 22 {
        connection
            .prepare("SELECT sync_scope,baseline_target FROM devices LIMIT 0")
            .map_err(|e| format!("invalid module client sync schema: {e}"))?;
    }
    if (21..24).contains(&version) {
        connection
            .prepare("SELECT rule_version FROM mail_requests LIMIT 0")
            .map_err(|e| format!("invalid mail rule version schema: {e}"))?;
    }
    if version >= 20 {
        for sql in [
            "SELECT id,kind,version,deleted,data FROM material_entries LIMIT 0",
            "SELECT device_id,request_id,request_json,response_status,response_json,reference_sequence FROM material_requests LIMIT 0",
            "SELECT hash,byte_length,bytes FROM material_blobs LIMIT 0",
            "SELECT material_id,material_data FROM sync_changes LIMIT 0",
        ] {
            connection
                .prepare(sql)
                .map_err(|e| format!("invalid material schema: {e}"))?;
        }
    }
    if version >= 26 {
        connection
            .prepare(
                "SELECT id,token_hash,created_at,expires_at,agent FROM browser_entries LIMIT 0",
            )
            .map_err(|e| format!("invalid browser entries: {e}"))?;
        connection
            .prepare("SELECT entry_id FROM owner_sessions LIMIT 0")
            .map_err(|e| format!("invalid browser sessions: {e}"))?;
    }
    if version >= 25 {
        crate::core::dates::hub_zone(connection)
            .map_err(|e| format!("invalid Hub time zone: {e}"))?;
        connection
            .prepare("SELECT time_zone FROM finance_requests LIMIT 0")
            .map_err(|e| format!("invalid finance receipt schema: {e}"))?;
    }
    if version >= 24 {
        connection.prepare("SELECT actor_id,request_id,account_id,generation,started_at,finished_at,state,error FROM mail_sync_runs LIMIT 0")
            .map_err(|e| format!("invalid mail sync schema: {e}"))?;
    }
    if version >= 19 {
        for sql in [
            "SELECT id,kind,version,deleted,data FROM mail_objects LIMIT 0",
            "SELECT device_id,request_id,request_json,response_status,response_json,reference_sequence FROM mail_requests LIMIT 0",
            "SELECT hash,byte_length,bytes FROM mail_blobs LIMIT 0",
            "SELECT account_id,kind,remote_id,object_id FROM mail_remote_ids LIMIT 0",
            "SELECT account_id,scope,cursor_json FROM mail_cursors LIMIT 0",
            "SELECT id,account_id,actor_device_id,reference_sequence,observation_json,response_json FROM mail_effect_receipts LIMIT 0",
            "SELECT object_id,text FROM mail_message_search LIMIT 0",
            "SELECT mail_id,mail_data FROM sync_changes LIMIT 0",
            "SELECT account_id,revision,encrypted_json FROM mail_credentials LIMIT 0",
            "SELECT state_hash,account_id,account_version,provider,owner_session_hash,client_id,generation,private_json,expires_at,consumed FROM mail_authorizations LIMIT 0",
        ] {
            connection.prepare(sql).map_err(|error| {
                format!("schema does not match database version {version}: {error}")
            })?;
        }
    }
    if version >= 18 {
        for sql in [
            "SELECT id,kind,version,deleted,data FROM vault_objects LIMIT 0",
            "SELECT device_id,request_id,request_json,response_status,response_json,reference_sequence FROM vault_requests LIMIT 0",
            "SELECT vault_id,vault_data FROM sync_changes LIMIT 0",
        ] {
            connection
                .prepare(sql)
                .map_err(|e| format!("invalid vault schema: {e}"))?;
        }
    }
    Ok(())
}

/// Build the expected schema in memory, never by migrating a backup original.
pub(crate) fn expected_schema(
    version: i32,
) -> rusqlite::Result<Vec<(String, String, String, String)>> {
    let connection = Connection::open_in_memory()?;
    for migration in super::migrations::MIGRATIONS
        .iter()
        .filter(|migration| migration.version <= version)
    {
        connection.execute_batch(migration.sql)?;
    }
    schema_objects(&connection)
}

pub(crate) fn schema_objects(
    connection: &Connection,
) -> rusqlite::Result<Vec<(String, String, String, String)>> {
    connection.prepare(
        "SELECT type, name, tbl_name, sql FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*' ORDER BY type, name"
    )?.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?.collect()
}
