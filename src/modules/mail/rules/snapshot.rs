use crate::{core::identity::valid_id, modules::mail::model::*};

impl Snapshot {
    pub(crate) fn valid(&self) -> bool {
        if !valid_id(&self.id) || self.version < 1 {
            return false;
        }
        if self.deleted {
            return self.data.is_none();
        }
        match (&self.kind, &self.data) {
            (Kind::Account, Some(Data::Account(d))) => d.valid(),
            (Kind::Folder, Some(Data::Folder(d))) => d.valid(),
            (Kind::Message, Some(Data::Message(d))) => d.valid(),
            (Kind::Draft, Some(Data::Draft(d))) => d.valid(),
            (Kind::Operation, Some(Data::Operation(d))) => d.valid(),
            _ => false,
        }
    }
    pub(crate) fn account_id(&self) -> Option<&str> {
        match self.data.as_ref()? {
            Data::Account(_) => Some(&self.id),
            Data::Folder(d) => Some(&d.account_id),
            Data::Message(d) => Some(&d.account_id),
            Data::Draft(d) => Some(&d.account_id),
            Data::Operation(d) => Some(&d.account_id),
        }
    }
    pub(crate) fn blob_refs(&self) -> Vec<BlobRef> {
        match &self.data {
            Some(Data::Message(d)) => d
                .body
                .iter()
                .chain(d.raw.iter())
                .chain(d.mime.iter())
                .cloned()
                .chain(d.attachments.iter().filter_map(|a| {
                    a.blob.as_ref().map(|h| BlobRef {
                        hash: h.clone(),
                        bytes: a.byte_length,
                    })
                }))
                .collect(),
            Some(Data::Draft(d)) => d
                .attachments
                .iter()
                .map(|a| BlobRef {
                    hash: a.hash.clone(),
                    bytes: a.bytes,
                })
                .collect(),
            Some(Data::Operation(d)) => d
                .frozen_draft
                .iter()
                .flat_map(|d| {
                    d.attachments.iter().map(|a| BlobRef {
                        hash: a.hash.clone(),
                        bytes: a.bytes,
                    })
                })
                .chain(d.base_message.iter().flat_map(|d| {
                    d.body
                        .iter()
                        .chain(d.raw.iter())
                        .chain(d.mime.iter())
                        .cloned()
                        .chain(d.attachments.iter().filter_map(|a| {
                            a.blob.as_ref().map(|h| BlobRef {
                                hash: h.clone(),
                                bytes: a.byte_length,
                            })
                        }))
                }))
                .collect(),
            _ => vec![],
        }
    }
}
