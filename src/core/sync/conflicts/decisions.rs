use super::*;

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Decision {
    pub decision_id: String,
    pub expected_version: i64,
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<Value>,
    pub confirm: bool,
}
impl Decision {
    pub(crate) fn validate_current(
        &self,
        conflict: &Conflict,
        current: &Value,
    ) -> Result<(), ApiError> {
        if conflict.entity_type == "vault"
            && self.action != "keep_remote"
            && current["data"].is_object()
        {
            let candidate = &self
                .command
                .as_ref()
                .ok_or_else(|| ApiError::bad_request("decision_command_required"))?["operation"]["data"];
            if conflict.entity_id == "vault-header" {
                if candidate["kdf"]["salt"] == current["data"]["kdf"]["salt"]
                    || candidate["wrap"]["iv"] == current["data"]["wrap"]["iv"]
                    || candidate["wrap"]["ciphertext"] == current["data"]["wrap"]["ciphertext"]
                {
                    return Err(ApiError::bad_request("vault_fresh_wrap_required"));
                }
            } else if self.action == "recreate"
                && ["revision_id", "iv", "ciphertext"]
                    .iter()
                    .any(|key| candidate[*key] == current["data"][*key])
            {
                return Err(ApiError::bad_request("vault_reencrypt_required"));
            }
        }
        Ok(())
    }
    pub(crate) fn validate_form(&self) -> Result<(), ApiError> {
        if !valid_id(&self.decision_id)
            || self.expected_version < 0
            || !self.confirm
            || !matches!(self.action.as_str(), "keep_remote" | "submit" | "recreate")
        {
            return Err(ApiError::bad_request("invalid_conflict_decision"));
        }
        Ok(())
    }

    // Validate the original decision envelope without rewriting its embedded command.
    // The canonical domain form is used to verify any eventual business receipt.
    pub(crate) fn validated_command(
        &self,
        conflict: &Conflict,
    ) -> Result<Option<String>, ApiError> {
        if self.decision_id == conflict.request_id {
            return Err(ApiError::bad_request("new_decision_request_id_required"));
        }
        if self.action == "keep_remote" {
            if self.command.is_some() {
                return Err(ApiError::bad_request("unexpected_command"));
            }
            return Ok(None);
        }
        if !conflict.base_available() {
            return Err(ApiError::conflict("common_base_unavailable"));
        }
        let command = self
            .command
            .as_ref()
            .ok_or_else(|| ApiError::bad_request("decision_command_required"))?;
        let kind = &conflict.entity_type;
        let target = entity_id(kind, command)
            .ok_or_else(|| ApiError::bad_request("invalid_decision_command"))?;
        let canonical = canonical_command(kind, command.clone())?;
        let recreate = self.action == "recreate";
        let version = if recreate { 0 } else { self.expected_version };
        if command["request_id"] != self.decision_id || command["base_version"] != version {
            return Err(ApiError::bad_request("decision_identity_mismatch"));
        }
        if recreate && target == conflict.entity_id {
            return Err(ApiError::bad_request("new_entity_id_required"));
        }
        if !recreate && target != conflict.entity_id {
            return Err(ApiError::bad_request("decision_entity_mismatch"));
        }
        if kind == "mail" {
            let operation = command["operation"]["type"].as_str().unwrap_or("");
            if !matches!(
                operation,
                "create_draft" | "replace_draft" | "delete_draft" | "annotate" | "update_account"
            ) || (recreate && operation != "create_draft")
            {
                return Err(ApiError::bad_request("mail_explicit_operation_required"));
            }
        }
        if kind == "vault" {
            let operation = &command["operation"];
            if conflict.entity_id == "vault-header" {
                if recreate || operation["type"] != "rewrap" {
                    return Err(ApiError::bad_request("vault_header_requires_rewrap"));
                }
            } else if recreate && operation["type"] != "put" {
                return Err(ApiError::bad_request("vault_reencrypt_required"));
            }
            // Reject reuse of every known candidate. The server still cannot authenticate AEAD.
            for known in [&conflict.base, &conflict.local, &conflict.remote] {
                self.validate_current(conflict, known)?;
            }
        }
        Ok(Some(canonical))
    }
}
pub(in crate::core::sync) fn decide(
    tx: &Transaction<'_>,
    device: &Device,
    id: &str,
    d: Decision,
) -> Result<Reply, ApiError> {
    d.validate_form()?;
    let conflict = Conflict::read(tx, id)?;
    device.sync_scope.check_entity(&conflict.entity_type)?;
    if device.sync_scope.as_str() != "all" && device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    if conflict.generation != device.sync_generation {
        return Err(ApiError::conflict("conflict_generation_mismatch"));
    }
    d.validated_command(&conflict)?;
    let canonical = serde_json::to_string(&d).map_err(|_| ApiError::internal())?;
    let prior: Option<(String, String)> = tx
        .query_row(
            "SELECT conflict_id,decision_json FROM sync_decisions WHERE client_id=?1 AND id=?2",
            (&device.device_id, &d.decision_id),
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((prior_id, body)) = prior {
        if prior_id != id || body != canonical {
            return Err(ApiError::conflict("idempotency_key_reused"));
        }
    } else {
        if conflict.resolved {
            return Err(ApiError::conflict("conflict_already_resolved"));
        }
        tx.execute("INSERT INTO sync_decisions(id,conflict_id,client_id,generation,decision_json) VALUES(?1,?2,?3,?4,?5)",(&d.decision_id,id,&device.device_id,&device.sync_generation,canonical))?;
    }
    Ok(Reply::ok(
        json!({"saved":true,"decision_id":d.decision_id,"conflict_id":id}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::core::sync) struct Apply {
    pub decision_id: String,
}
pub(in crate::core::sync) fn apply(
    tx: &Transaction<'_>,
    device: Device,
    id: &str,
    a: Apply,
) -> Result<Reply, ApiError> {
    let conflict = Conflict::read(tx, id)?;
    device.sync_scope.check_entity(&conflict.entity_type)?;
    let (generation,body,status,result):(String,String,Option<u16>,Option<String>)=tx.query_row("SELECT generation,decision_json,result_status,result_json FROM sync_decisions WHERE client_id=?1 AND id=?2 AND conflict_id=?3",(&device.device_id,&a.decision_id,id),|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?.ok_or_else(||ApiError::not_found("decision_not_found"))?;
    if generation != device.sync_generation || conflict.generation != device.sync_generation {
        return Err(ApiError::conflict("conflict_generation_mismatch"));
    }
    if let Some(status) = status {
        return Reply::from_cached(status, result.as_deref().ok_or_else(ApiError::internal)?);
    }
    if conflict.resolved {
        return Err(ApiError::conflict("conflict_already_resolved"));
    }
    if device.baseline_required {
        return Err(ApiError::conflict("baseline_required"));
    }
    let d: Decision = serde_json::from_str(&body).map_err(|_| ApiError::internal())?;
    let kind = conflict.entity_type.as_str();
    if kind == "vault" {
        d.validated_command(&conflict)?;
    }
    let current = conflict.snapshot(tx, None)?;
    d.validate_current(&conflict, &current)?;
    let reply = if current["version"].as_i64().unwrap_or(0) != d.expected_version {
        Reply::conflict(
            json!({"error":"conflict_remote_changed","current":current,"decision_id":d.decision_id}),
        )
    } else if d.action == "keep_remote" {
        Reply::ok(json!({"kept_remote":true,"current":current,"decision_id":d.decision_id}))
    } else {
        if current["deleted"] == true && d.action != "recreate" {
            return Err(ApiError::conflict("deleted_entity_requires_new_id"));
        }
        if d.action == "recreate" && current["deleted"] != true {
            return Err(ApiError::bad_request("recreate_requires_tombstone"));
        }
        let command = d
            .command
            .ok_or_else(|| ApiError::bad_request("decision_command_required"))?;
        match kind {
            "record" => super::super::records::push(
                tx,
                device.clone(),
                serde_json::from_value(command)
                    .map_err(|_| ApiError::bad_request("invalid_decision_command"))?,
            )?,
            "todo" => crate::modules::time::todos::sync_command(tx, device.clone(), command)?,
            "event" => crate::modules::time::events::sync_command(tx, device.clone(), command)?,
            "series" => {
                crate::modules::time::recurrence::sync_command(tx, device.clone(), command)?
            }
            "todo_series" => {
                crate::modules::time::todo_series::sync_command(tx, device.clone(), command)?
            }
            "finance" => crate::modules::finance::sync_command(tx, device.clone(), command)?,
            "vault" => crate::modules::vault::sync_command(tx, device.clone(), command)?,
            "mail" => crate::modules::mail::sync_command(tx, device.clone(), command)?,
            "material" => crate::modules::material::sync_command(tx, device.clone(), command)?,
            "project" => crate::modules::time::projects::sync_command(tx, device.clone(), command)?,
            _ => return Err(ApiError::internal()),
        }
    };
    let reply = if reply.status.is_success() {
        Reply::ok(json!({"conflict_id":id,"decision_id":a.decision_id,"result":reply.body}))
    } else {
        reply
    };
    tx.execute(
        "UPDATE sync_decisions SET result_status=?1,result_json=?2 WHERE client_id=?3 AND id=?4",
        (
            reply.status.as_u16(),
            reply.body.to_string(),
            &device.device_id,
            &a.decision_id,
        ),
    )?;
    if reply.status.is_success() {
        tx.execute("UPDATE sync_conflicts SET resolved=1 WHERE id=?1", [id])?;
    }
    Ok(reply)
}
