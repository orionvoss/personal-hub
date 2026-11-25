//! Built-in finance authority.
mod bills;
pub(crate) mod http;
mod money;
pub(crate) mod page;
mod queries;
mod rules;
mod storage;
pub(crate) mod validation;

pub(crate) use storage::decode_snapshot;

#[cfg(target_os = "linux")]
pub(crate) const BACKUP_DOMAIN: crate::core::backup::BackupDomain =
    crate::core::backup::BackupDomain {
        validate: validation::validate_backup,
        extra_receipt_sequences: |_| &[],
        extra_client_activity: |_| &[],
    };

use money::Money;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Currency {
    pub id: String,
    pub currency: String,
    pub initial: Money,
    pub start_date: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Leg {
    pub endpoint: String,
    pub amount: Money,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Income,
    Expense,
    Transfer,
    Adjustment,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct TransactionData {
    pub kind: Kind,
    pub date: String,
    pub minute: String,
    pub from: Option<Leg>,
    pub to: Option<Leg>,
    pub category: String,
    pub note: String,
    #[serde(default = "enabled")]
    pub included_in_budget: bool,
}
fn enabled() -> bool {
    true
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Data {
    Account {
        name: String,
        currencies: Vec<Currency>,
    },
    Transaction {
        #[serde(flatten)]
        transaction: TransactionData,
    },
    Budget {
        month: String,
        currency: String,
        limit: Money,
    },
    BillPlan {
        #[serde(flatten)]
        plan: bills::Plan,
    },
    BillPeriod {
        #[serde(flatten)]
        period: Box<bills::Period>,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    pub id: String,
    pub kind: String,
    pub version: i64,
    pub deleted: bool,
    pub created_at: String,
    pub updated_at: String,
    data: Option<Data>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Mutation {
    pub request_id: String,
    pub id: String,
    pub base_version: i64,
    pub operation: Operation,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Operation {
    CreateBill {
        start_month: String,
        terms: bills::Terms,
        end_date: Option<String>,
    },
    EditBill {
        terms: bills::Terms,
        end_date: Option<String>,
    },
    EndBill {},
    SkipBill {
        plan_id: String,
        plan_version: i64,
        month: String,
    },
    ConfirmBill {
        plan_id: String,
        plan_version: i64,
        month: String,
        account_version: i64,
        transaction: TransactionData,
    },
    Put {
        data: Data,
    },
    Delete {},
    Adjust {
        endpoint: String,
        account_version: i64,
        expected_balance: Money,
        target_balance: Money,
        date: String,
        minute: String,
        note: String,
    },
}
impl Data {
    pub(super) fn kind(&self) -> &'static str {
        match self {
            Self::Account { .. } => "account",
            Self::Transaction { .. } => "transaction",
            Self::Budget { .. } => "budget",
            Self::BillPlan { .. } => "bill_plan",
            Self::BillPeriod { .. } => "bill_period",
        }
    }
}
impl Operation {
    pub(super) fn is_bill(&self) -> bool {
        matches!(
            self,
            Self::CreateBill { .. }
                | Self::EditBill { .. }
                | Self::EndBill { .. }
                | Self::SkipBill { .. }
                | Self::ConfirmBill { .. }
        )
    }
}
impl Snapshot {
    // Public-JSON consumers reuse the domain's exact typed validation. This
    // checks shape only; references and transitions remain the HTTP authority.
    pub(crate) fn valid_public(&self) -> bool {
        crate::core::identity::valid_id(&self.id)
            && self.version > 0
            && crate::core::dates::instant(&self.created_at).is_ok()
            && crate::core::dates::instant(&self.updated_at).is_ok()
            && self.deleted == self.data.is_none()
            && matches!(
                self.kind.as_str(),
                "account" | "transaction" | "budget" | "bill_plan" | "bill_period"
            )
            && self
                .data
                .as_ref()
                .is_none_or(|d| d.kind() == self.kind && d.validate().is_ok())
            && (self.kind != "bill_period" || (!self.deleted && self.version == 1))
    }
    fn transaction(&self) -> Option<&TransactionData> {
        match &self.data {
            Some(Data::Transaction { transaction }) => Some(transaction),
            _ => None,
        }
    }
}

// Finite reconciliation adapter to the formal typed domain commands.
pub(crate) fn sync_canonical(
    command: serde_json::Value,
) -> Result<String, crate::core::http::ApiError> {
    let mut command: Mutation = serde_json::from_value(command)
        .map_err(|_| crate::core::http::ApiError::bad_request("invalid_decision_command"))?;
    command
        .normalize()
        .map_err(crate::core::http::ApiError::bad_request)?;
    serde_json::to_string(&command).map_err(|_| crate::core::http::ApiError::internal())
}
pub(crate) fn sync_command(
    tx: &rusqlite::Transaction<'_>,
    device: crate::core::identity::Device,
    command: serde_json::Value,
) -> Result<crate::core::http::Reply, crate::core::http::ApiError> {
    http::mutate(
        tx,
        device,
        serde_json::from_value(command)
            .map_err(|_| crate::core::http::ApiError::bad_request("invalid_decision_command"))?,
    )
}

fn decode_sync_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<serde_json::Value> {
    let encoded: String = row.get("finance_data")?;
    serde_json::to_value(decode_snapshot(&encoded)?).map_err(|_| rusqlite::Error::InvalidQuery)
}

fn local_candidate(base: &serde_json::Value, command: &serde_json::Value) -> serde_json::Value {
    let mut local = crate::core::sync::conflicts::base_candidate("id", base, command);
    let op = &command["operation"];
    match op["type"].as_str().unwrap_or("") {
        "put" | "replace" => local["data"] = op["data"].clone(),
        "delete" => {
            local["deleted"] = serde_json::json!(true);
            local["data"] = serde_json::Value::Null;
        }
        _ => return crate::core::sync::conflicts::explicit_candidate(base, op),
    }
    local
}

fn receipt_sequence_sql(schema: i32) -> &'static [&'static str] {
    if schema >= 12 {
        &[
            "SELECT json_extract(response_json,'$.sequence') AS sequence FROM finance_requests WHERE response_status=200 AND json_type(response_json,'$.changes') IS NULL",
            "SELECT json_extract(j.value,'$.sequence') AS sequence FROM finance_requests r,json_each(r.response_json,'$.changes') j WHERE r.response_status=200",
        ]
    } else {
        &[
            "SELECT json_extract(response_json,'$.sequence') AS sequence FROM finance_requests WHERE response_status=200",
        ]
    }
}

pub(crate) const SYNC_ENTITY: crate::core::sync::EntityAdapter = crate::core::sync::EntityAdapter {
    entity_type: "finance",
    scope: crate::core::identity::Scope::Finance,
    min_schema: 11,
    sync_id_column: "finance_id",
    command_id_field: "id",
    request_table: "finance_requests",
    sync_columns: &[(11, "finance_id"), (11, "finance_data")],
    decode_sync_row,
    sync_canonical,
    sync_command,
    local_candidate,
    validate_decision: None,
    validate_current: None,
    recheck_decision_on_apply: false,
    check_backup_decision_current: None,
    dedicated_channel_reject: None,
    redact_conflict_detail: None,
    enrich_conflict_detail: None,
    receipt_sequence_sql: Some(receipt_sequence_sql),
};

fn search_project(
    c: &rusqlite::Connection,
    id: String,
    subkind: String,
    encoded: String,
) -> Result<crate::core::search::Item, crate::core::http::ApiError> {
    // Reuse the finance authority's integer-to-decimal codec. Never use floating point or compute another balance.
    let snapshot = decode_snapshot(&encoded)?;
    let data = serde_json::to_value(snapshot)
        .map_err(|_| crate::core::http::ApiError::internal())?["data"]
        .take();
    let (title, detail) = queries::search_label(c, &subkind, &data)?;
    let href = format!("/finance?open=entry&id={id}");
    Ok(crate::core::search::Item {
        kind: "finance",
        id,
        title,
        detail,
        href,
    })
}

pub(crate) const SEARCH_SOURCE: crate::core::search::SearchSource =
    crate::core::search::SearchSource {
        kind: "finance",
        scope: crate::core::identity::Scope::Finance,
        exact_sql: "SELECT id,kind,json_object('id',id,'kind',kind,'version',version,'deleted',json('false'),'created_at',created_at,'updated_at',updated_at,'data',json(data)) FROM finance_entries WHERE deleted=0 AND id=?1 AND (?2='' OR EXISTS(SELECT 1 FROM json_tree(data) WHERE key IN('name','category','note','month','currency') AND type='text' AND instr(lower(value),?2)>0)) ORDER BY id COLLATE BINARY LIMIT ?3",
        list_sql: "SELECT id,kind,json_object('id',id,'kind',kind,'version',version,'deleted',json('false'),'created_at',created_at,'updated_at',updated_at,'data',json(data)) FROM finance_entries WHERE deleted=0 AND ?1 IS NULL AND (?2='' OR EXISTS(SELECT 1 FROM json_tree(data) WHERE key IN('name','category','note','month','currency') AND type='text' AND instr(lower(value),?2)>0)) ORDER BY id COLLATE BINARY LIMIT ?3",
        project: search_project,
    };
