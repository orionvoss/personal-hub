//! One serialized adapter context; all tools share the same durable pending slot.
use super::{
    client::{Client, Fault},
    config::Config,
    private_fs::{DirectoryLock, lock_directory},
    schema,
    state::{Frozen, Journal},
};
use serde_json::{Value, json};

pub(super) struct Session {
    _directory: DirectoryLock,
    pub client: Client,
    pub journal: Journal,
    pub allow_writes: bool,
    poisoned: bool,
}
impl Session {
    pub fn open(config: Config) -> Result<Self, String> {
        let in_use = "adapter_context_already_in_use";
        let directory = lock_directory(&config.state_dir, in_use)?;
        let (client, binding) = Client::new(&config)?;
        let journal = Journal::open(&config.state_dir, binding, &directory, in_use)?;
        Ok(Self {
            _directory: directory,
            client,
            journal,
            allow_writes: config.allow_writes,
            poisoned: false,
        })
    }
    pub fn save(&mut self) -> Result<(), Fault> {
        if self.poisoned || self.journal.save().is_err() {
            self.poisoned = true;
            self.journal.state.stopped = Some("journal_unavailable".into());
            return Err(Fault::local("journal_unavailable"));
        }
        Ok(())
    }
    fn stop(&mut self, fault: &Fault) -> Result<(), Fault> {
        if fault.terminal() {
            self.journal.state.stopped = Some(fault.code.clone());
            self.save()?;
        }
        Ok(())
    }
    pub async fn http(
        &mut self,
        method: &str,
        path: &str,
        query: &[(String, String)],
        body: Option<&str>,
    ) -> Result<Value, Fault> {
        let result = self
            .client
            .request(
                method,
                path,
                query,
                body,
                self.journal.state.generation.as_deref(),
            )
            .await;
        if let Err(fault) = &result {
            self.stop(fault)?;
        }
        result
    }
    pub async fn connect(&mut self) -> Result<Value, Fault> {
        if let Some(reason) = &self.journal.state.stopped {
            return Err(Fault::local(reason));
        }
        let me = self.http("GET", "/devices/me", &[], None).await?;
        let generation = me["sync_generation"]
            .as_str()
            .filter(|g| crate::core::sync::valid_generation(g))
            .ok_or_else(|| Fault::local("invalid_device_response"))?;
        let device = me["device_id"]
            .as_str()
            .filter(|id| crate::core::identity::valid_id(id))
            .ok_or_else(|| Fault::local("invalid_device_response"))?;
        if self
            .journal
            .state
            .generation
            .as_deref()
            .is_some_and(|g| g != generation)
            || self
                .journal
                .state
                .device_id
                .as_deref()
                .is_some_and(|id| id != device)
        {
            let fault = Fault {
                code: "sync_generation_mismatch".into(),
                status: Some(409),
                data: Value::Null,
            };
            self.stop(&fault)?;
            return Err(fault);
        }
        if me["sync_protocol"] != crate::core::sync::PROTOCOL {
            let fault = Fault {
                code: "sync_protocol_upgrade_required".into(),
                status: Some(409),
                data: Value::Null,
            };
            self.stop(&fault)?;
            return Err(fault);
        }
        if !me["baseline_required"].is_boolean() {
            return Err(Fault::local("invalid_device_response"));
        }
        let ack = me["acknowledged_cursor"]
            .as_i64()
            .filter(|n| *n >= 0)
            .ok_or_else(|| Fault::local("invalid_device_response"))?;
        if ack > self.journal.state.cursor {
            return Err(Fault::local("dedicated_device_state_missing"));
        }
        if self.journal.state.generation.is_none() {
            self.journal.state.generation = Some(generation.into());
            self.journal.state.device_id = Some(device.into());
            self.save()?;
        }
        if ack < self.journal.state.cursor {
            let result = self
                .http(
                    "POST",
                    "/sync/ack",
                    &[],
                    Some(&json!({"cursor":self.journal.state.cursor}).to_string()),
                )
                .await?;
            if result["acknowledged_cursor"] != self.journal.state.cursor {
                return Err(Fault::local("invalid_baseline_ack"));
            }
        }
        Ok(me)
    }
    pub fn matches_frozen_request(&self, tool: &str, arguments: &Value) -> bool {
        arguments["request_id"]
            .as_str()
            .and_then(|key| self.journal.state.operations.get(key))
            .is_some_and(|frozen| frozen.tool == tool && frozen.arguments == *arguments)
    }
    pub fn cancelled(&self) -> Value {
        let pending = self.journal.state.pending.is_some();
        schema::envelope(
            if pending { "unknown" } else { "failed" },
            if pending {
                "已停止等待；服务端提交未被撤销。仅用 retry_operation 重试原请求。"
            } else {
                "已取消等待，未发送业务写入。"
            },
            json!({"pending_request_id":self.journal.state.pending}),
            Some("cancelled"),
        )
    }
    pub async fn dispatch(&mut self, name: &str, arguments: &Value, writes: bool) -> Value {
        if writes && !self.allow_writes {
            return Fault::local("read_only").result("blocked");
        }
        let result = self.execute(name, arguments, writes).await;
        match result {
            Ok(value) => value,
            Err(fault) => {
                let mut value = fault.result(if self.journal.state.pending.is_some() {
                    "unknown"
                } else if self.journal.state.stopped.is_some() {
                    "blocked"
                } else {
                    "failed"
                });
                if self.journal.state.pending.is_some() {
                    value["data"] = json!({"details":fault.data,"pending_request_id":self.journal.state.pending,"next_tool":"retry_operation"});
                }
                value
            }
        }
    }
    async fn execute(&mut self, name: &str, a: &Value, writes: bool) -> Result<Value, Fault> {
        // Never return a cached success or resend a frozen body before live auth,
        // generation and protocol have been checked on this call.
        let me = self.connect().await?;
        if name == "connection_status" {
            let reference = self
                .http(
                    "GET",
                    "/finance/accounts",
                    &[("limit".into(), "1".into())],
                    None,
                )
                .await?;
            return Ok(schema::envelope(
                "read",
                "已核对当前设备连接。",
                json!({"device":me,"pinned_generation":self.journal.state.generation,
                "reference":reference["reference"],"reference_sequence":reference["reference_sequence"],"allow_writes":self.allow_writes,
                "writes_ready":self.allow_writes&&self.journal.state.baseline_complete&&me["baseline_required"]==false&&self.journal.state.pending.is_none(),
                "baseline_complete":self.journal.state.baseline_complete,"cursor":self.journal.state.cursor,
                "snapshot_count":self.journal.state.snapshots.len(),"pending_request_id":self.journal.state.pending}),
                None,
            ));
        }
        if name == "baseline_sync" {
            let data = self.sync_baseline(a).await?;
            return Ok(schema::envelope(
                "read",
                "已应用并确认本次基线分页；请检查 complete。",
                data,
                None,
            ));
        }
        if name == "operation_status" {
            let key = a["request_id"].as_str().unwrap();
            if let Some(draft) = self.journal.state.drafts.get(key) {
                return Ok(schema::envelope(
                    "failed",
                    "本地候选已保存，尚未发送；请核对共同基准和最新版本后由用户明确决定。",
                    json!({"draft":draft,"sent":false,"request_id":key}),
                    Some("unsent_candidate"),
                ));
            }
            let operation = self
                .journal
                .state
                .operations
                .get(key)
                .ok_or_else(|| Fault::local("operation_not_found"))?;
            return Ok(operation.outcome.clone().unwrap_or_else(||schema::envelope("unknown","原请求已冻结；结果尚未确认，取消或重启不代表撤销。",
                json!({"request_id":key,"tool":operation.tool,"pending":self.journal.state.pending.as_deref()==Some(key),"next_tool":"retry_operation"}),None)));
        }
        if writes {
            if !self.journal.state.baseline_complete || me["baseline_required"] != false {
                return Err(Fault::local("baseline_required"));
            }
            let key = a["request_id"].as_str().unwrap();
            if self
                .journal
                .state
                .pending
                .as_deref()
                .is_some_and(|pending| pending != key)
            {
                return Err(Fault::local("pending_operation_blocks_writes"));
            }
            if let Some(frozen) = self.journal.state.operations.get(key) {
                if name != "retry_operation" && (frozen.tool != name || frozen.arguments != *a) {
                    return Err(Fault::local("idempotency_key_reused"));
                }
                if frozen.generation != self.journal.state.generation.as_deref().unwrap() {
                    return Err(Fault::local("sync_generation_mismatch"));
                }
                if let Some(outcome) = &frozen.outcome {
                    return Ok(outcome.clone());
                }
            } else {
                if name == "retry_operation" {
                    return Err(Fault::local("operation_not_found"));
                }
                if let Some(draft) = self.journal.state.drafts.get(key)
                    && (draft["tool"] != name || draft["arguments"] != *a)
                {
                    return Err(Fault::local("idempotency_key_reused"));
                }
                self.journal.state.drafts.insert(
                    key.into(),
                    json!({"tool":name,"arguments":a,"generation":self.journal.state.generation}),
                );
                self.save()?;
                let (method, path, body) = self.prepare(name, a).await?;
                let frozen = Frozen {
                    tool: name.into(),
                    arguments: a.clone(),
                    generation: self.journal.state.generation.clone().unwrap(),
                    method,
                    path,
                    body: body.to_string(),
                    outcome: None,
                };
                let limit = if name.starts_with("material_") || name == "conflict_decide" {
                    512 * 1024
                } else if name.starts_with("mail_") {
                    256 * 1024
                } else {
                    32 * 1024
                };
                if frozen.body.len() > limit {
                    return Err(Fault::local("request_body_too_large"));
                }
                self.journal.state.operations.insert(key.into(), frozen);
                self.journal.state.drafts.remove(key);
                self.journal.state.pending = Some(key.into());
                self.save()?; // durable before the first byte of the mutation
            }
            return self.send_frozen(key).await;
        }
        let (method, path, query, body) = super::client::read_request(name, a)?;
        let data = self.http(method, &path, &query, body.as_deref()).await?;
        Ok(schema::envelope(
            "read",
            "已读取正式 API；分页、读取基准和精确值见 data。",
            data,
            None,
        ))
    }
    async fn send_frozen(&mut self, key: &str) -> Result<Value, Fault> {
        let request = self.journal.state.operations[key].clone();
        let result = self
            .http(&request.method, &request.path, &[], Some(&request.body))
            .await;
        let outcome = match result {
            Ok(data) => {
                if !super::writes::valid_receipt(&request, &data) {
                    return Err(Fault::local("invalid_write_receipt"));
                }
                let id = request.arguments["id"].as_str().unwrap_or("");
                let summary = if request.tool == "mail_sync" {
                    format!("邮箱 {id} 的收信请求已受理。用 mail_sync_status 查看结果。")
                } else {
                    format!("已确认 {}：{id}，版本、序号及快照见 data。", request.tool)
                };
                schema::envelope("confirmed", &summary, data, None)
            }
            Err(fault) => {
                // A 4xx is a known rejection only while identity/generation remain
                // valid. 408/429, redirects, all 5xx and transport loss stay unknown.
                if fault.terminal()
                    || !fault
                        .status
                        .is_some_and(|s| (400..500).contains(&s) && s != 408 && s != 429)
                {
                    return Err(fault);
                }
                let mut outcome = fault.result("failed");
                if let Some(current) = fault.data["response"].get("current") {
                    outcome["data"]["current"] = current.clone();
                }
                outcome["data"]["reread_tool"] = json!(super::writes::reread(&request.tool));
                outcome["data"]["entity_id"] = request.arguments["id"].clone();
                outcome
            }
        };
        self.journal.state.operations.get_mut(key).unwrap().outcome = Some(outcome.clone());
        self.journal.state.pending = None;
        self.save()?;
        Ok(outcome)
    }
}
