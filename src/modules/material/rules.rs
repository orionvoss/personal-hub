use super::model::*;
use crate::core::identity::valid_id;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn valid_hash(value: &str) -> bool {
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
