use super::Selection;
use crate::core::{http::ApiError, storage as history};
use crate::modules::mail::storage;
use rusqlite::Transaction;

// Temporary membership is shared by all cleanup statements and rolls back
// with the owning transaction. Nothing here touches other domains' objects.
pub(super) fn prepare(tx: &Transaction<'_>, targets: &Selection) -> Result<(), ApiError> {
    tx.execute_batch("CREATE TEMP TABLE purged_mail(id TEXT PRIMARY KEY) WITHOUT ROWID")?;
    let mut add = tx.prepare("INSERT INTO purged_mail VALUES(?1)")?;
    for (id, _) in targets {
        add.execute([id])?;
    }

    // Keep only fingerprints for Worker retries, including ones that arrive
    // while the original recipient is disabled or has since been recreated.
    let mut deliveries = tx.prepare(
        "SELECT r.remote_id,json_extract(o.data,'$.mime.hash'),json_extract(CAST(b.bytes AS TEXT),'$.message')
         FROM purged_mail p JOIN mail_objects o ON o.id=p.id JOIN mail_remote_ids r ON r.object_id=p.id
         JOIN mail_objects a ON a.id=r.account_id JOIN mail_blobs b ON b.hash=json_extract(o.data,'$.raw.hash')
         WHERE r.kind='message' AND json_extract(a.data,'$.provider')='cloudflare'")?;
    let mut rows = deliveries.query([])?;
    while let Some(r) = rows.next()? {
        let source = storage::hash_bytes(r.get::<_, String>(0)?.as_bytes());
        let envelope = storage::hash_bytes(r.get::<_, String>(2)?.as_bytes());
        tx.execute(
            "INSERT INTO mail_deleted_deliveries VALUES(?1,?2,?3)",
            (source, r.get::<_, String>(1)?, envelope),
        )?;
    }
    tx.execute_batch(
        "DELETE FROM mail_remote_ids WHERE object_id IN purged_mail;
        DELETE FROM mail_inbound_routes WHERE account_id IN purged_mail;
        DELETE FROM mail_sync_runs WHERE account_id IN purged_mail;
        DELETE FROM mail_authorizations WHERE account_id IN purged_mail;
        DELETE FROM mail_credentials WHERE account_id IN purged_mail;
        DELETE FROM mail_cursors WHERE account_id IN purged_mail;",
    )?;
    Ok(())
}

pub(super) fn finish(tx: &Transaction<'_>) -> Result<(), ApiError> {
    // Preserve every sequence and version. Even a partially synced client
    // receives only tombstones when it resumes the old stream.
    let floor = history::checkpoint(tx)?;
    let sealed = floor>0 && tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM object_changes WHERE mail_id IN purged_mail AND sequence<=?1)",
        [floor],|r|r.get::<_,bool>(0))?;
    if sealed {
        history::verify_checkpoint(tx, floor).map_err(|_| ApiError::internal())?;
    }
    tx.execute_batch(
        "UPDATE object_changes SET deleted=1,mail_data=json_set(mail_data,'$.deleted',json('true'),'$.data',NULL)
         WHERE mail_id IN purged_mail AND deleted=0;
         UPDATE mail_requests SET request_json=json_object('redacted',json_extract(request_json,'$.mail_object_id')),
           response_json=CASE WHEN response_status=200 THEN json_object('sequence',json_extract(response_json,'$.sequence')) ELSE '{}' END
         WHERE json_extract(request_json,'$.mail_object_id') IN purged_mail;
         UPDATE mail_effect_receipts AS r SET
           observation_json=json_set(observation_json,'$.updates',(
             SELECT json_group_array(json(c.mail_data) ORDER BY c.sequence) FROM object_changes c
             WHERE c.sequence>r.reference_sequence AND c.sequence<=r.reference_sequence+json_array_length(r.response_json,'$.changes'))),
           response_json=json_set(response_json,'$.changes',(
             SELECT json_group_array(json_object('mail',json(c.mail_data),'sequence',c.sequence) ORDER BY c.sequence) FROM object_changes c
             WHERE c.sequence>r.reference_sequence AND c.sequence<=r.reference_sequence+json_array_length(r.response_json,'$.changes')))
         WHERE EXISTS(SELECT 1 FROM json_each(r.observation_json,'$.updates') u
           WHERE json_extract(u.value,'$.id') IN purged_mail);
         DROP TABLE temp.purged_mail;")?;
    if sealed {
        tx.execute(
            "UPDATE history_checkpoint SET digest=?1",
            [history::checkpoint_digest(tx, floor)?],
        )?;
    }
    storage::collect_unreferenced(tx)?;
    Ok(())
}
