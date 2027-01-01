//! Mailbox-specific local objects, immutable content, and formal remote adapters.
pub(crate) mod commands;
pub(crate) mod config;
mod driver;
pub(crate) mod effects;
pub(crate) mod http;
mod inbound;
mod oauth;
mod preview;
pub(crate) mod providers;
pub(crate) mod queries;
mod rules;
pub(crate) mod secrets;
pub(crate) mod storage;
pub(crate) mod trash;
pub(crate) mod validation;

#[cfg(target_os = "linux")]
pub(crate) const BACKUP_DOMAIN: crate::core::backup::BackupDomain =
    crate::core::backup::BackupDomain {
        validate: validation::validate,
        extra_receipt_sequences: &[
            "SELECT json_extract(j.value,'$.sequence') AS sequence FROM mail_effect_receipts r,json_each(r.response_json,'$.changes') j",
        ],
    };

use crate::core::http::ApiError;
use serde::{Deserialize, Serialize};

pub(crate) use driver::{recover_inflight, shutdown};
pub(crate) use effects::validate_effect;

fn decode_sync_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<serde_json::Value> {
    let encoded: String = row.get("mail_data")?;
    let snapshot: Snapshot =
        serde_json::from_str(&encoded).map_err(|_| rusqlite::Error::InvalidQuery)?;
    if !snapshot.valid()
        || snapshot.id != row.get::<_, String>("mail_id")?
        || snapshot.version != row.get::<_, i64>("version")?
        || snapshot.deleted != row.get::<_, bool>("deleted")?
    {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(serde_json::json!(snapshot))
}

pub(crate) const SYNC_ENTITY: crate::core::sync::EntityAdapter = crate::core::sync::EntityAdapter {
    entity_type: "mail",
    scope: crate::core::sync::Module::Mail,
    request_table: "mail_requests",
    sync_columns: &["mail_id", "mail_data"],
    decode_sync_row,
    receipt_sequence_sql: Some(&[
        "SELECT c.sequence FROM mail_requests r JOIN object_changes c
         ON c.sequence>r.reference_sequence AND c.sequence<=json_extract(r.response_json,'$.sequence')
         WHERE r.response_status=200",
    ]),
};

fn search_project(
    c: &rusqlite::Connection,
    id: String,
    subkind: String,
    encoded: String,
) -> Result<crate::core::search::Item, ApiError> {
    let data: serde_json::Value =
        serde_json::from_str(&encoded).map_err(|_| ApiError::internal())?;
    let (title, detail) = queries::search_label(c, &subkind, &data)?;
    let href = format!("/mail?open=object&id={id}");
    Ok(crate::core::search::Item {
        kind: "mail",
        id,
        title,
        detail,
        href,
    })
}

pub(crate) const SEARCH_SOURCE: crate::core::search::SearchSource =
    crate::core::search::SearchSource {
        kind: "mail",
        exact_sql: "SELECT o.id,o.kind,o.data FROM mail_objects o LEFT JOIN mail_message_search s ON s.object_id=o.id WHERE o.deleted=0 AND json_extract(o.data,'$.trashed_at') IS NULL AND NOT(o.kind='folder' AND json_extract(o.data,'$.remote_missing')=1) AND o.id=?1 AND (?2='' OR instr(lower(coalesce(s.text,'')||' '||coalesce(json_extract(o.data,'$.subject'),'')||' '||coalesce(json_extract(o.data,'$.label'),'')||' '||coalesce(json_extract(o.data,'$.address'),'')||' '||coalesce(json_extract(o.data,'$.display_name'),'')),?2)>0) ORDER BY o.id COLLATE BINARY LIMIT ?3",
        list_sql: "SELECT o.id,o.kind,o.data FROM mail_objects o LEFT JOIN mail_message_search s ON s.object_id=o.id WHERE o.deleted=0 AND json_extract(o.data,'$.trashed_at') IS NULL AND NOT(o.kind='folder' AND json_extract(o.data,'$.remote_missing')=1) AND ?1 IS NULL AND (?2='' OR instr(lower(coalesce(s.text,'')||' '||coalesce(json_extract(o.data,'$.subject'),'')||' '||coalesce(json_extract(o.data,'$.label'),'')||' '||coalesce(json_extract(o.data,'$.address'),'')||' '||coalesce(json_extract(o.data,'$.display_name'),'')),?2)>0) ORDER BY o.id COLLATE BINARY LIMIT ?3",
        project: search_project,
    };

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    Account,
    Folder,
    Message,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Provider {
    Graph,
    Gmail,
    Hosted,
    Cloudflare,
}

impl Provider {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Graph => "graph",
            Self::Gmail => "gmail",
            Self::Hosted => "hosted",
            Self::Cloudflare => "cloudflare",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Address {
    pub(crate) name: String,
    pub(crate) address: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Link {
    pub(crate) kind: String,
    pub(crate) id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct Local {
    pub(crate) read: bool,
    pub(crate) tags: Vec<String>,
    pub(crate) archived: bool,
    pub(crate) links: Vec<Link>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct BlobRef {
    pub(crate) hash: String,
    pub(crate) bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Attachment {
    pub(crate) remote_id: String,
    pub(crate) name: String,
    pub(crate) content_type: String,
    pub(crate) byte_length: u64,
    pub(crate) blob: Option<String>,
    pub(crate) reference_url: Option<String>,
    pub(crate) availability: AttachmentAvailability,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AttachmentAvailability {
    Stored,
    Reference,
    Missing,
    TooLarge,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct AccountData {
    pub(crate) provider: Provider,
    pub(crate) config_id: String,
    pub(crate) label: String,
    pub(crate) enabled: bool,
    pub(crate) remote_id: Option<String>,
    pub(crate) address: Option<String>,
    pub(crate) status: String,
    pub(crate) error: Option<String>,
    pub(crate) last_sync_at: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct FolderData {
    pub(crate) account_id: String,
    pub(crate) remote_id: String,
    pub(crate) parent_remote_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) well_known_name: Option<String>,
    pub(crate) display_name: String,
    pub(crate) remote_missing: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct MessageData {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) trashed_at: Option<i64>,
    pub(crate) account_id: String,
    pub(crate) remote_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) thread_id: Option<String>,
    pub(crate) folder_ids: Vec<String>,
    pub(crate) remote_revision: Option<String>,
    pub(crate) subject: String,
    pub(crate) from: Option<Address>,
    pub(crate) to: Vec<Address>,
    pub(crate) cc: Vec<Address>,
    pub(crate) reply_to: Vec<Address>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) bcc: Vec<Address>,
    pub(crate) received_at: Option<String>,
    pub(crate) sent_at: Option<String>,
    pub(crate) is_read: bool,
    pub(crate) is_draft: bool,
    pub(crate) remote_missing: bool,
    pub(crate) body: Option<BlobRef>,
    pub(crate) raw: Option<BlobRef>,
    pub(crate) mime: Option<BlobRef>,
    pub(crate) attachments: Vec<Attachment>,
    pub(crate) content_complete: bool,
    pub(crate) content_error: Option<String>,
    pub(crate) local: Local,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub(crate) enum Data {
    Account(AccountData),
    Folder(FolderData),
    Message(Box<MessageData>),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    pub(crate) id: String,
    pub(crate) kind: Kind,
    pub(crate) version: i64,
    pub(crate) deleted: bool,
    pub(crate) data: Option<Data>,
}

impl Snapshot {
    pub(super) fn trashed(&self) -> bool {
        matches!(&self.data, Some(Data::Message(m)) if m.trashed_at.is_some())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Mutation {
    pub(crate) request_id: String,
    pub(crate) mail_object_id: String,
    pub(crate) base_version: i64,
    pub(crate) operation: Operation,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Operation {
    CreateAccount {
        provider: Provider,
        config_id: String,
        label: String,
    },
    CreateMailbox {
        address: String,
        label: String,
    },
    UpdateAccount {
        label: String,
        enabled: bool,
    },
    DisconnectAccount {},
    Annotate {
        local: Local,
    },
    SetLocalRead {
        read: bool,
    },
}

/// Internal observations never enter through the public mutation endpoint.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Effect {
    pub(crate) id: String,
    pub(crate) account_id: String,
    pub(crate) kind: String,
    pub(crate) updates: Vec<Snapshot>,
}
