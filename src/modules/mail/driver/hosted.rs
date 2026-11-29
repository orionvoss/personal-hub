use super::{SyncJob, is_fatal, local};
use crate::{
    core::{http::ApiError, storage::Database},
    modules::mail::{
        config::Config,
        providers::{self, ProviderError, hosted::Hosted},
        *,
    },
};
use serde_json::Value;
use std::{collections::BTreeSet, sync::Arc};

pub(super) async fn perform(
    db: Arc<Database>,
    op: &SyncJob,
    config: &Config,
    secret: &Value,
) -> providers::Result<()> {
    let hosted = Hosted::new(config)?;
    let token = secret["token"]
        .as_str()
        .ok_or_else(|| ProviderError::new("mail_invalid_credentials"))?;
    synchronize(db, op, &hosted, token).await
}

async fn synchronize(
    db: Arc<Database>,
    op: &SyncJob,
    hosted: &Hosted,
    token: &str,
) -> providers::Result<()> {
    let folders = hosted.folders(token).await?.folders;
    let observed_folders = folders
        .iter()
        .map(|f| f.id.clone())
        .collect::<BTreeSet<_>>();
    let mut seen = BTreeSet::new();
    let mut first_error: Option<ProviderError> = None;
    for folder in folders {
        let remote_folder = folder.id.clone();
        effects::folder(
            db.clone(),
            op.actor_id.clone(),
            op.account_id.clone(),
            folder,
        )
        .await
        .map_err(local)?;
        let mut start = 1;
        let mut validity = None;
        loop {
            let page = hosted.page(token, &remote_folder, start, validity).await?;
            validity = Some(page.uid_validity);
            for remote_id in page.ids {
                match hosted.message(token, &remote_id).await {
                    Ok(remote) => {
                        seen.insert(remote_id);
                        effects::message(
                            db.clone(),
                            op.actor_id.clone(),
                            op.account_id.clone(),
                            remote,
                        )
                        .await
                        .map_err(local)?;
                    }
                    Err(e) if e.code == "mail_remote_not_found" => {}
                    Err(e) if is_fatal(&e) => return Err(e),
                    Err(e) => {
                        seen.insert(remote_id);
                        first_error.get_or_insert(e);
                    }
                }
            }
            match page.next_uid {
                Some(next) => start = next,
                None => break,
            }
        }
    }
    if let Some(error) = first_error {
        return Err(error);
    }
    let account = op.account_id.clone();
    let actor = op.actor_id.clone();
    let missing=storage::internal(db.clone(),move|tx|{
        let mut stmt=tx.prepare("SELECT remote_id FROM mail_remote_ids WHERE account_id=?1 AND kind='message'")?;
        let ids=stmt.query_map([&account],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;drop(stmt);
        let mut stmt=tx.prepare("SELECT id,kind,version,deleted,data FROM mail_objects WHERE kind='folder' AND json_extract(data,'$.account_id')=?1")?;
        let folders=stmt.query_map([&account],Snapshot::from_row)?.collect::<Result<Vec<_>,_>>()?;drop(stmt);
        for mut s in folders {
            if let Some(Data::Folder(f))=&mut s.data && !observed_folders.contains(&f.remote_id)&&!f.remote_missing {
                f.remote_missing=true;s.version=s.version.checked_add(1).ok_or_else(ApiError::internal)?;
                effects::apply_effect(tx,&actor,Effect{id:effects::random_id()?,account_id:account.clone(),kind:"source".into(),updates:vec![s]})?;
            }
        }
        Ok(ids.into_iter().filter(|id|!seen.contains(id)).collect::<Vec<_>>())
    }).await.map_err(local)?;
    for id in missing {
        effects::missing(db.clone(), op.actor_id.clone(), op.account_id.clone(), id)
            .await
            .map_err(local)?;
    }
    Ok(())
}
