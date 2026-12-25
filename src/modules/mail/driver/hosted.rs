use super::{SyncJob, is_poison, local, save_cursor};
use crate::modules::mail::providers::hosted_imap::Cursor;
use crate::{
    core::storage::Database,
    modules::mail::{
        config::Config,
        providers::{self, ProviderError, hosted::Hosted},
        *,
    },
};
use rusqlite::OptionalExtension;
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
    let mailbox = hosted.connect(token).await?;
    let folders = mailbox.folders().await?;
    let observed_folders = folders
        .iter()
        .map(|f| f.id.clone())
        .collect::<BTreeSet<_>>();
    let mut seen = BTreeSet::new();
    let account = op.account_id.clone();
    let known = storage::internal(db.clone(), move |tx| {
        let mut q = tx.prepare(
            "SELECT json_extract(data,'$.remote_id'),json_extract(data,'$.remote_revision')
             FROM mail_objects WHERE kind='message' AND deleted=0
             AND json_extract(data,'$.account_id')=?1 AND json_extract(data,'$.remote_missing')=0",
        )?;
        Ok(q.query_map([account], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        })?
        .collect::<Result<std::collections::HashMap<_, _>, _>>()?)
    })
    .await
    .map_err(local)?;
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
        let scope = format!("folder:{remote_folder}");
        let key = scope.clone();
        let account = op.account_id.clone();
        let prev = storage::internal(db.clone(), move |tx| {
            Ok(tx
                .query_row(
                    "SELECT cursor_json FROM mail_cursors WHERE account_id=?1 AND scope=?2",
                    (account, key),
                    |r| r.get::<_, String>(0),
                )
                .optional()?)
        })
        .await
        .map_err(local)?;
        let previous = prev
            .map(|s| serde_json::from_str::<Cursor>(&s))
            .transpose()
            .map_err(|_| ProviderError::new("mail_invalid_cursor"))?;
        let current = mailbox.examine(&remote_folder).await?;
        let validity = current.uid_validity;
        let mut start = 1u32;
        while start < current.next_uid {
            let end = start.saturating_add(9999).min(current.next_uid - 1);
            for (uid, rev) in mailbox.inventory(start, end, validity).await? {
                let id = format!("{validity}:{uid}:{remote_folder}");
                if !current.fresh(previous.as_ref(), uid)
                    && known.get(&id).is_none_or(|v| v.as_ref() == Some(&rev))
                {
                    seen.insert(id);
                    continue;
                }
                match mailbox.message(&id).await {
                    Ok(remote) => {
                        super::store_message(db.clone(), op, remote).await?;
                    }
                    Err(e) if e.code == "mail_remote_not_found" => continue,
                    Err(e) if is_poison(&e) => {}
                    Err(e) => return Err(e),
                }
                seen.insert(id);
            }
            start = end + 1;
        }
        save_cursor(
            db.clone(),
            op.account_id.clone(),
            scope,
            serde_json::to_string(&current)
                .map_err(|_| ProviderError::new("mail_invalid_cursor"))?,
        )
        .await?;
    }
    mailbox.logout().await;
    super::sync::mark_missing_folders(db.clone(), op, observed_folders)
        .await
        .map_err(local)?;
    for id in known.into_keys().filter(|id| !seen.contains(id)) {
        effects::missing(db.clone(), op.actor_id.clone(), op.account_id.clone(), id)
            .await
            .map_err(local)?;
    }
    Ok(())
}

#[tokio::test]
async fn one_login_for_two_messages_and_incremental_uid_reset() {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
        time::Duration,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let hosted = Hosted::new(&Config {
        key_file: None,
        graph: None,
        gmail: None,
        allow_loopback_http: true,
        hosted: Some(crate::modules::mail::config::HostedConfig {
            imap_host: "127.0.0.1".into(),
            imap_port: listener.local_addr().unwrap().port(),
            imap_tls: false,
            control: None,
            domains: vec![],
        }),
    })
    .unwrap();
    let peer = thread::spawn(move || {
        for round in 0..3 {
            let mut fetched = vec![];
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let reader = BufReader::new(stream.try_clone().unwrap());
            stream.write_all(b"* OK hello\r\n").unwrap();
            let mut logins = 0;
            for line in reader.lines() {
                let line = line.unwrap();
                let tag = line.split_whitespace().next().unwrap();
                let reply = if line.contains(" LOGIN ") {
                    logins += 1;
                    String::new()
                } else if line.contains(" LIST ") {
                    "* LIST () \"/\" INBOX\r\n".to_owned()
                } else if line.contains(" EXAMINE ") {
                    let validity = if round == 2 { 10 } else { 9 };
                    format!(
                        "* 3 EXISTS\r\n* OK [UIDVALIDITY {validity}] valid\r\n* OK [UIDNEXT 4] next\r\n"
                    )
                } else if line.contains("UID FETCH 1:3") {
                    "* 1 FETCH (UID 1 FLAGS ())\r\n* 2 FETCH (UID 2 FLAGS ())\r\n* 3 FETCH (UID 3 FLAGS ())\r\n".into()
                } else if line.contains(" LOGOUT") {
                    break;
                } else {
                    let uid = line.split_whitespace().nth(3).unwrap();
                    if line.contains("RFC822.SIZE") {
                        fetched.push(uid.to_owned());
                        let size = if uid == "2" { 40 * 1024 * 1024 } else { 99 };
                        format!("* {uid} FETCH (UID {uid} RFC822.SIZE {size})\r\n")
                    } else {
                        assert_ne!(uid, "2");
                        let mime =
                            "Date: Mon, 01 Jan 2024 01:02:03 +0800\r\nSubject: hello\r\n\r\ntest";
                        format!(
                            "* {uid} FETCH (UID {uid} FLAGS () BODY[] {{{}}}\r\n{mime})\r\n",
                            mime.len()
                        )
                    }
                };
                write!(stream, "{reply}{tag} OK done\r\n").unwrap();
            }
            assert_eq!(logins, 1);
            if round == 1 {
                assert!(fetched.is_empty());
            } else {
                assert_eq!(fetched, ["1", "2", "3"]);
            }
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Database::open(dir.path().join("test.db")).await.unwrap());
    db.call("seed mailbox",|c|{
            c.execute("INSERT INTO receipt_namespaces(id) VALUES('actor')",[])?;
            c.execute("INSERT INTO mail_objects(id,kind,version,deleted,data) VALUES('acct','account',1,0,?1)",[serde_json::json!({"provider":"hosted","config_id":"hosted","label":"fixture","enabled":true,"status":"ready"}).to_string()])?;
            Ok(())
        }).await.unwrap();
    let job = SyncJob {
        account_id: "acct".into(),
        actor_id: "actor".into(),
        request_id: "test".into(),
    };
    for validity in [9, 9, 10] {
        synchronize(
            db.clone(),
            &job,
            &hosted,
            r#"{"address":"a@b.test","password":"fixture"}"#,
        )
        .await
        .unwrap();
        db.call("check incremental sync",move|c|{
                assert_eq!(c.query_row("SELECT json_extract(cursor_json,'$.uid_validity'),json_extract(cursor_json,'$.next_uid') FROM mail_cursors",[],|r|Ok((r.get::<_,i32>(0)?,r.get::<_,i32>(1)?)))?,(validity,4));
                assert_eq!(c.query_row("SELECT count(*) FROM mail_objects WHERE kind='message' AND json_extract(data,'$.remote_missing')=0 AND json_extract(data,'$.sent_at') LIKE '2024-01-01%'",[],|r|r.get::<_,i32>(0))?,2);
                Ok(())
            }).await.unwrap();
    }
    peer.join().unwrap();
}
