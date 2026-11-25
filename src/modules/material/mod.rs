//! Notes, immutable uploaded files and bookmarks share one finite sync type.
pub(crate) mod http;
pub(crate) mod page;
pub(crate) mod validation;

#[cfg(target_os = "linux")]
pub(crate) const BACKUP_DOMAIN: crate::core::backup::BackupDomain =
    crate::core::backup::BackupDomain {
        validate: validation::validate,
        extra_receipt_sequences: |_| &[],
        extra_client_activity: |_| &[],
    };

#[cfg(test)]
pub(crate) use http::LIST_SQL;

use crate::core::{
    http::{ApiError, Reply},
    identity::{Device, Scope, valid_id},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    Note,
    File,
    Bookmark,
}
impl Kind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::File => "file",
            Self::Bookmark => "bookmark",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Link {
    pub(crate) kind: String,
    pub(crate) id: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileRef {
    pub(crate) hash: String,
    pub(crate) bytes: u64,
    pub(crate) filename: String,
    pub(crate) content_type: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EntryData {
    pub(crate) title: String,
    pub(crate) collection: String,
    pub(crate) tags: Vec<String>,
    pub(crate) links: Vec<Link>,
    pub(crate) content: String,
    pub(crate) url: Option<String>,
    pub(crate) file: Option<FileRef>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    pub(crate) id: String,
    pub(crate) kind: Kind,
    pub(crate) version: i64,
    pub(crate) deleted: bool,
    pub(crate) data: Option<EntryData>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Mutation {
    pub(crate) request_id: String,
    pub(crate) material_id: String,
    pub(crate) base_version: i64,
    pub(crate) operation: Operation,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Operation {
    Create { kind: Kind, data: EntryData },
    Replace { data: EntryData },
    Delete {},
}

pub(crate) const MAX_CONTENT_BYTES: usize = 64 * 1024;
pub(crate) const MAX_FILE_BYTES: usize = 32 * 1024 * 1024;

pub(crate) fn sync_canonical(value: serde_json::Value) -> Result<String, ApiError> {
    let mut request: Mutation = serde_json::from_value(value)
        .map_err(|_| ApiError::bad_request("invalid_decision_command"))?;
    request.normalize().map_err(ApiError::bad_request)?;
    serde_json::to_string(&request).map_err(|_| ApiError::internal())
}
pub(crate) fn sync_command(
    tx: &rusqlite::Transaction<'_>,
    device: Device,
    value: serde_json::Value,
) -> Result<Reply, ApiError> {
    let canonical = sync_canonical(value)?;
    http::mutate(
        tx,
        device,
        serde_json::from_str(&canonical).map_err(|_| ApiError::internal())?,
    )
}

fn decode_sync_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<serde_json::Value> {
    let encoded: String = row.get("material_data")?;
    let snapshot: Snapshot =
        serde_json::from_str(&encoded).map_err(|_| rusqlite::Error::InvalidQuery)?;
    if !snapshot.valid()
        || snapshot.id != row.get::<_, String>("material_id")?
        || snapshot.version != row.get::<_, i64>("version")?
        || snapshot.deleted != row.get::<_, bool>("deleted")?
    {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(serde_json::json!(snapshot))
}

fn local_candidate(base: &serde_json::Value, command: &serde_json::Value) -> serde_json::Value {
    let mut local = crate::core::sync::conflicts::base_candidate("material_id", base, command);
    let op = &command["operation"];
    if op["type"] == "create" {
        local["kind"] = op["kind"].clone();
    }
    local["data"] = op.get("data").cloned().unwrap_or(serde_json::Value::Null);
    local["deleted"] = serde_json::json!(op["type"] == "delete");
    local
}

pub(crate) const SYNC_ENTITY: crate::core::sync::EntityAdapter = crate::core::sync::EntityAdapter {
    entity_type: "material",
    scope: Scope::Material,
    min_schema: 20,
    sync_id_column: "material_id",
    command_id_field: "material_id",
    request_table: "material_requests",
    sync_columns: &[(20, "material_id"), (20, "material_data")],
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
    receipt_sequence_sql: None,
};

fn search_project(
    _: &rusqlite::Connection,
    id: String,
    subkind: String,
    encoded: String,
) -> Result<crate::core::search::Item, ApiError> {
    let data: serde_json::Value =
        serde_json::from_str(&encoded).map_err(|_| ApiError::internal())?;
    let title = crate::core::search::text(&data, "title").into();
    let detail = crate::core::search::join(&[
        match subkind.as_str() {
            "file" => "文件",
            "bookmark" => "书签",
            _ => "笔记",
        },
        crate::core::search::text(&data, "collection"),
        crate::core::search::text(&data["file"], "filename"),
        &crate::core::search::excerpt(crate::core::search::text(&data, "content")),
        &crate::core::search::excerpt(crate::core::search::text(&data, "url")),
    ]);
    let href = format!("/materials?open=entry&id={id}");
    Ok(crate::core::search::Item {
        kind: "material",
        id,
        title,
        detail,
        href,
    })
}

pub(crate) const SEARCH_SOURCE: crate::core::search::SearchSource =
    crate::core::search::SearchSource {
        kind: "material",
        scope: Scope::Material,
        exact_sql: "SELECT id,kind,data FROM material_entries WHERE deleted=0 AND id=?1 AND (?2='' OR instr(lower(json_extract(data,'$.title')||' '||json_extract(data,'$.collection')||' '||json_extract(data,'$.content')||' '||coalesce(json_extract(data,'$.url'),'')||' '||coalesce(json_extract(data,'$.file.filename'),'')),?2)>0 OR EXISTS(SELECT 1 FROM json_each(data,'$.tags') WHERE instr(lower(value),?2)>0)) ORDER BY id COLLATE BINARY LIMIT ?3",
        list_sql: "SELECT id,kind,data FROM material_entries WHERE deleted=0 AND ?1 IS NULL AND (?2='' OR instr(lower(json_extract(data,'$.title')||' '||json_extract(data,'$.collection')||' '||json_extract(data,'$.content')||' '||coalesce(json_extract(data,'$.url'),'')||' '||coalesce(json_extract(data,'$.file.filename'),'')),?2)>0 OR EXISTS(SELECT 1 FROM json_each(data,'$.tags') WHERE instr(lower(value),?2)>0)) ORDER BY id COLLATE BINARY LIMIT ?3",
        project: search_project,
    };

pub(super) fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn line(value: &str, limit: usize) -> bool {
    value.len() <= limit && !value.chars().any(char::is_control)
}
impl FileRef {
    pub(crate) fn valid(&self) -> bool {
        valid_hash(&self.hash)
            && self.bytes <= MAX_FILE_BYTES as u64
            && !self.filename.trim().is_empty()
            && line(&self.filename, 255)
            && !matches!(self.filename.as_str(), "." | "..")
            && !self.filename.contains(['/', '\\'])
            && !self.content_type.is_empty()
            && line(&self.content_type, 255)
    }
}
impl EntryData {
    pub(crate) fn valid(&self, kind: Kind) -> bool {
        !self.title.trim().is_empty()
            && line(&self.title, 256)
            && line(&self.collection, 128)
            && self.content.len() <= MAX_CONTENT_BYTES
            && !self.content.contains('\0')
            && self.tags.len() <= 32
            && self
                .tags
                .iter()
                .all(|t| !t.trim().is_empty() && line(t, 64))
            && self.tags.iter().collect::<BTreeSet<_>>().len() == self.tags.len()
            && self.links.len() <= 32
            && self.links.iter().all(|l| {
                valid_id(&l.id)
                    && matches!(
                        l.kind.as_str(),
                        "todo" | "project" | "event" | "finance" | "mail" | "material"
                    )
            })
            && self
                .links
                .iter()
                .map(|l| (&l.kind, &l.id))
                .collect::<BTreeSet<_>>()
                .len()
                == self.links.len()
            && match kind {
                Kind::Note => self.url.is_none() && self.file.is_none(),
                Kind::Bookmark => {
                    self.file.is_none()
                        && self.url.as_ref().is_some_and(|s| {
                            line(s, 4096)
                                && reqwest::Url::parse(s).is_ok_and(|u| {
                                    matches!(u.scheme(), "http" | "https")
                                        && u.host_str().is_some()
                                        && u.username().is_empty()
                                        && u.password().is_none()
                                })
                        })
                }
                Kind::File => self.url.is_none() && self.file.as_ref().is_some_and(FileRef::valid),
            }
    }
}
impl Snapshot {
    pub(crate) fn valid(&self) -> bool {
        valid_id(&self.id)
            && self.version > 0
            && if self.deleted {
                self.data.is_none()
            } else {
                self.data.as_ref().is_some_and(|d| d.valid(self.kind))
            }
    }
}
impl Mutation {
    pub(crate) fn normalize(&mut self) -> Result<(), &'static str> {
        let valid = valid_id(&self.request_id)
            && valid_id(&self.material_id)
            && match &self.operation {
                Operation::Create { kind, data } => self.base_version == 0 && data.valid(*kind),
                Operation::Replace { data } => {
                    self.base_version > 0
                        && [Kind::Note, Kind::File, Kind::Bookmark]
                            .into_iter()
                            .any(|k| data.valid(k))
                }
                Operation::Delete {} => self.base_version > 0,
            };
        if valid {
            Ok(())
        } else {
            Err("invalid_material_mutation")
        }
    }
    pub(crate) fn apply(
        &self,
        current: Option<&Snapshot>,
        blobs: &BTreeMap<String, u64>,
    ) -> Result<Snapshot, &'static str> {
        if current.is_some_and(|s| s.deleted) {
            return Err("material_deleted");
        }
        if current.is_some_and(|s| s.id != self.material_id)
            || current.map_or(0, |s| s.version) != self.base_version
        {
            return Err("version_conflict");
        }
        let (kind, data) = match &self.operation {
            Operation::Create { kind, data } => {
                if current.is_some() {
                    return Err("version_conflict");
                }
                (*kind, Some(data.clone()))
            }
            Operation::Replace { data } => {
                let old = current.ok_or("material_not_found")?;
                if !data.valid(old.kind) {
                    return Err("material_kind_mismatch");
                }
                (old.kind, Some(data.clone()))
            }
            Operation::Delete {} => (current.ok_or("material_not_found")?.kind, None),
        };
        let next = Snapshot {
            id: self.material_id.clone(),
            kind,
            version: self
                .base_version
                .checked_add(1)
                .ok_or("version_exhausted")?,
            deleted: data.is_none(),
            data,
        };
        if !next.valid() {
            return Err("invalid_material_snapshot");
        }
        if next
            .data
            .as_ref()
            .and_then(|d| d.file.as_ref())
            .is_some_and(|f| blobs.get(&f.hash) != Some(&f.bytes))
        {
            return Err("material_blob_unavailable");
        }
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn material_file_replacement_preserves_versions_and_never_resurrects_tombstones() {
        let old_hash = "a".repeat(64);
        let new_hash = "b".repeat(64);
        let mut data = EntryData {
            title: "Synthetic file".into(),
            collection: "Reference".into(),
            tags: vec![],
            links: vec![Link {
                kind: "mail".into(),
                id: "not-imported-yet".into(),
            }],
            content: "Notes stay separate from bytes".into(),
            url: None,
            file: Some(FileRef {
                hash: old_hash.clone(),
                bytes: 3,
                filename: "sample.txt".into(),
                content_type: "text/plain".into(),
            }),
        };
        let mut create = Mutation {
            request_id: "create".into(),
            material_id: "file".into(),
            base_version: 0,
            operation: Operation::Create {
                kind: Kind::File,
                data: data.clone(),
            },
        };
        create.normalize().unwrap();
        assert_eq!(
            create.apply(None, &BTreeMap::new()),
            Err("material_blob_unavailable")
        );
        let mut blobs = BTreeMap::from([(old_hash, 3)]);
        let initial = create.apply(None, &blobs).unwrap();
        data.file.as_mut().unwrap().hash = new_hash.clone();
        data.file.as_mut().unwrap().bytes = 4;
        let replace = Mutation {
            request_id: "replace".into(),
            material_id: "file".into(),
            base_version: 1,
            operation: Operation::Replace { data },
        };
        assert_eq!(
            replace.apply(Some(&initial), &blobs),
            Err("material_blob_unavailable")
        );
        blobs.insert(new_hash, 4);
        let updated = replace.apply(Some(&initial), &blobs).unwrap();
        assert_eq!(updated.version, 2);
        assert_eq!(
            replace.apply(Some(&updated), &blobs),
            Err("version_conflict")
        );
        let delete = Mutation {
            request_id: "delete".into(),
            material_id: "file".into(),
            base_version: 2,
            operation: Operation::Delete {},
        };
        let tombstone = delete.apply(Some(&updated), &blobs).unwrap();
        assert!(tombstone.valid());
        assert!(tombstone.data.is_none());
        assert_eq!(
            create.apply(Some(&tombstone), &blobs),
            Err("material_deleted")
        );
        assert_eq!(blobs.len(), 2);
    }
}
