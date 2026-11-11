use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    Account,
    Folder,
    Message,
    Draft,
    Operation,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Provider {
    Graph,
    Gmail,
    Hosted,
    CloudMail,
}
impl Provider {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Graph => "graph",
            Self::Gmail => "gmail",
            Self::Hosted => "hosted",
            Self::CloudMail => "cloud_mail",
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
    pub(crate) complete: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct DraftAttachment {
    pub(crate) hash: String,
    pub(crate) name: String,
    pub(crate) content_type: String,
    pub(crate) bytes: u64,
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
    pub(crate) display_name: String,
    pub(crate) remote_missing: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct MessageData {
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
#[serde(deny_unknown_fields)]
pub(crate) struct DraftData {
    pub(crate) account_id: String,
    pub(crate) mode: String,
    pub(crate) source_message_id: Option<String>,
    pub(crate) to: Vec<Address>,
    pub(crate) cc: Vec<Address>,
    pub(crate) bcc: Vec<Address>,
    pub(crate) subject: String,
    pub(crate) body_text: String,
    pub(crate) attachments: Vec<DraftAttachment>,
    pub(crate) tags: Vec<String>,
    pub(crate) links: Vec<Link>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Action {
    Sync {},
    SaveDraft {
        draft_id: String,
        draft_version: i64,
    },
    Send {
        draft_id: String,
        draft_version: i64,
        retry_of: Option<String>,
        #[serde(default)]
        duplicate_warning_ack: bool,
    },
    SetRead {
        message_id: String,
        source_version: i64,
        is_read: bool,
    },
    Move {
        message_id: String,
        source_version: i64,
        folder_id: String,
    },
    Delete {
        message_id: String,
        source_version: i64,
    },
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum OperationState {
    Queued,
    InFlight,
    Accepted,
    Confirmed,
    Failed,
    Unknown,
    Conflict,
    Cancelled,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct OperationData {
    pub(crate) account_id: String,
    pub(crate) action: Action,
    pub(crate) state: OperationState,
    pub(crate) phase: String,
    pub(crate) actor_id: String,
    pub(crate) frozen_draft: Option<DraftData>,
    pub(crate) base_message: Option<MessageData>,
    pub(crate) remote_draft_id: Option<String>,
    pub(crate) remote_ids: Vec<String>,
    pub(crate) error: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub(crate) enum Data {
    Account(AccountData),
    Folder(FolderData),
    Message(Box<MessageData>),
    Draft(DraftData),
    Operation(Box<OperationData>),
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
    UpdateAccount {
        label: String,
        enabled: bool,
    },
    DisconnectAccount {},
    CreateDraft {
        data: DraftData,
    },
    ReplaceDraft {
        data: DraftData,
    },
    DeleteDraft {},
    Annotate {
        local: Local,
    },
    Queue {
        account_id: String,
        action: Action,
    },
    Execute {},
    Resolve {
        resolution: String,
    },
}
#[derive(Default)]
pub(crate) struct Context {
    pub(crate) objects: BTreeMap<String, Snapshot>,
    pub(crate) blobs: BTreeMap<String, u64>,
    pub(crate) actor_id: String,
    pub(crate) send_claimed: bool,
}

/// Rules borrow either the runtime's local context or the backup's existing history.
pub(crate) struct ContextView<'a> {
    pub(crate) objects: &'a BTreeMap<String, Snapshot>,
    pub(crate) blobs: &'a BTreeMap<String, u64>,
    pub(crate) actor_id: &'a str,
    pub(crate) send_claimed: bool,
}

impl Context {
    pub(crate) fn view(&self) -> ContextView<'_> {
        ContextView {
            objects: &self.objects,
            blobs: &self.blobs,
            actor_id: &self.actor_id,
            send_claimed: self.send_claimed,
        }
    }
}

/// Internal observations never enter through the public mutation endpoint.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Effect {
    pub(crate) id: String,
    pub(crate) account_id: String,
    pub(crate) operation_id: Option<String>,
    pub(crate) kind: String,
    pub(crate) updates: Vec<Snapshot>,
}
