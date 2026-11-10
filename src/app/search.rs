//! Finite, read-only projections of the existing domain authorities.
use crate::core::{
    http::{ApiError, Reply},
    identity::{self, Credential, valid_id},
    storage::Database,
    sync,
};
use axum::{
    Router,
    extract::{Query, State, rejection::QueryRejection},
    http::HeaderMap,
    routing::get,
};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Todo,
    Project,
    Event,
    Finance,
    Mail,
    Material,
}
impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::Project => "project",
            Self::Event => "event",
            Self::Finance => "finance",
            Self::Mail => "mail",
            Self::Material => "material",
        }
    }
}
#[derive(Serialize)]
struct Item {
    kind: Kind,
    id: String,
    title: String,
    detail: String,
    href: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    #[serde(default)]
    q: String,
    kind: Option<Kind>,
    limit: Option<u16>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    kind: Kind,
    id: String,
}
pub(crate) fn routes() -> Router<Arc<Database>> {
    Router::new()
        .route("/search", get(search))
        .route("/references", get(reference))
}
async fn search(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    q: Result<Query<Search>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_search_query"))?;
        let limit = q.limit.unwrap_or(20);
        if !(1..=50).contains(&limit)
            || q.q.len() > 256
            || q.q.contains('\0')
            || (q.q.trim().is_empty() && q.kind.is_none())
        {
            return Err(ApiError::bad_request("invalid_search_query"));
        }
        let needle = q.q.trim().to_ascii_lowercase();
        let kinds = q.kind.map(|k| vec![k]).unwrap_or_else(|| {
            vec![
                Kind::Event,
                Kind::Finance,
                Kind::Mail,
                Kind::Material,
                Kind::Project,
                Kind::Todo,
            ]
        });
        let mut items = vec![];
        for kind in kinds {
            let remaining = usize::from(limit) + 1 - items.len();
            if remaining == 0 {
                break;
            }
            items.extend(select(tx, kind, None, &needle, remaining)?);
        }
        let has_more = items.len() > usize::from(limit);
        items.truncate(usize::from(limit));
        Ok(Reply::ok(
            json!({"items":items,"has_more":has_more,"sequence":sequence(tx)?}),
        ))
    })
    .await
}
async fn reference(
    State(db): State<Arc<Database>>,
    headers: HeaderMap,
    q: Result<Query<Reference>, QueryRejection>,
) -> Result<Reply, ApiError> {
    let credential = Credential::from_headers(&headers)?;
    identity::authorized(db, credential, move |tx, device| {
        sync::check_generation(&headers, &device)?;
        let Query(q) = q.map_err(|_| ApiError::bad_request("invalid_reference_query"))?;
        if !valid_id(&q.id) {
            return Err(ApiError::bad_request("invalid_reference_query"));
        }
        let item = select(tx, q.kind, Some(&q.id), "", 1)?.into_iter().next();
        Ok(Reply::ok(json!({"item":item,"sequence":sequence(tx)?})))
    })
    .await
}
fn sequence(c: &Connection) -> Result<i64, ApiError> {
    Ok(c.query_row(
        "SELECT coalesce(max(sequence),0) FROM sync_changes",
        [],
        |r| r.get(0),
    )?)
}

fn select(
    c: &Connection,
    kind: Kind,
    id: Option<&str>,
    q: &str,
    limit: usize,
) -> Result<Vec<Item>, ApiError> {
    // The projections are explicit and bounded. No user-supplied table, field or relationship is executed.
    let sql = match kind {
        Kind::Todo => {
            "SELECT id,'todo',json_object('title',title,'completed',completed) FROM todos WHERE deleted=0 AND (?1 IS NULL OR id=?1) AND (?2='' OR instr(lower(title),?2)>0) ORDER BY id COLLATE BINARY LIMIT ?3"
        }
        Kind::Project => {
            "SELECT id,'project',data FROM time_projects WHERE deleted=0 AND (?1 IS NULL OR id=?1) AND (?2='' OR instr(lower(json_extract(data,'$.title')||' '||coalesce(json_extract(data,'$.description'),'')),?2)>0) ORDER BY id COLLATE BINARY LIMIT ?3"
        }
        Kind::Event => {
            "SELECT id,'event',data FROM events WHERE deleted=0 AND (?1 IS NULL OR id=?1) AND (?2='' OR instr(lower(json_extract(data,'$.title')||' '||coalesce(json_extract(data,'$.description'),'')||' '||coalesce(json_extract(data,'$.location'),'')),?2)>0) ORDER BY id COLLATE BINARY LIMIT ?3"
        }
        Kind::Finance => {
            "SELECT id,kind,json_object('id',id,'kind',kind,'version',version,'deleted',json('false'),'created_at',created_at,'updated_at',updated_at,'data',json(data)) FROM finance_entries WHERE deleted=0 AND (?1 IS NULL OR id=?1) AND (?2='' OR EXISTS(SELECT 1 FROM json_tree(data) WHERE key IN('name','category','note','month','currency') AND type='text' AND instr(lower(value),?2)>0)) ORDER BY id COLLATE BINARY LIMIT ?3"
        }
        Kind::Mail => {
            "SELECT o.id,o.kind,o.data FROM mail_objects o LEFT JOIN mail_message_search s ON s.object_id=o.id WHERE o.deleted=0 AND NOT(o.kind='folder' AND json_extract(o.data,'$.remote_missing')=1) AND (?1 IS NULL OR o.id=?1) AND (?2='' OR instr(lower(coalesce(s.text,'')||' '||coalesce(json_extract(o.data,'$.subject'),'')||' '||coalesce(json_extract(o.data,'$.body_text'),'')||' '||coalesce(json_extract(o.data,'$.label'),'')||' '||coalesce(json_extract(o.data,'$.address'),'')||' '||coalesce(json_extract(o.data,'$.display_name'),'')||' '||coalesce(json_extract(o.data,'$.frozen_draft.subject'),'')),?2)>0) ORDER BY o.id COLLATE BINARY LIMIT ?3"
        }
        Kind::Material => {
            "SELECT id,kind,data FROM material_entries WHERE deleted=0 AND (?1 IS NULL OR id=?1) AND (?2='' OR instr(lower(json_extract(data,'$.title')||' '||json_extract(data,'$.collection')||' '||json_extract(data,'$.content')||' '||coalesce(json_extract(data,'$.url'),'')||' '||coalesce(json_extract(data,'$.file.filename'),'')),?2)>0 OR EXISTS(SELECT 1 FROM json_each(data,'$.tags') WHERE instr(lower(value),?2)>0)) ORDER BY id COLLATE BINARY LIMIT ?3"
        }
    };
    let mut statement = c.prepare(sql)?;
    let rows = statement
        .query_map(rusqlite::params![id, q, limit as i64], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter()
        .map(|(id, subkind, encoded)| {
            let data: Value = if matches!(kind, Kind::Finance) {
                // Reuse the finance authority's integer-to-decimal codec. Never use floating point or compute another balance.
                let snapshot = crate::modules::finance::decode_snapshot(&encoded)?;
                serde_json::to_value(snapshot).map_err(|_| ApiError::internal())?["data"].clone()
            } else {
                serde_json::from_str(&encoded).map_err(|_| ApiError::internal())?
            };
            let (title, detail) = match kind {
                Kind::Todo => (
                    text(&data, "title").into(),
                    if data["completed"].as_i64() == Some(1) {
                        "已完成"
                    } else {
                        "待办"
                    }
                    .into(),
                ),
                Kind::Project => (
                    text(&data, "title").into(),
                    join(&[
                        text(&data, "start_date"),
                        text(&data, "end_date"),
                        &excerpt(text(&data, "description")),
                    ]),
                ),
                Kind::Event => (
                    text(&data, "title").into(),
                    join(&[
                        text(&data["time"], "start_at"),
                        text(&data["time"], "start_date"),
                        text(&data, "location"),
                        &excerpt(text(&data, "description")),
                    ]),
                ),
                Kind::Finance => finance_label(c, &subkind, &data)?,
                Kind::Mail => mail_label(c, &subkind, &data)?,
                Kind::Material => (
                    text(&data, "title").into(),
                    join(&[
                        match subkind.as_str() {
                            "file" => "文件",
                            "bookmark" => "书签",
                            _ => "笔记",
                        },
                        text(&data, "collection"),
                        text(&data["file"], "filename"),
                        &excerpt(text(&data, "content")),
                        &excerpt(text(&data, "url")),
                    ]),
                ),
            };
            let href = match kind {
                Kind::Todo | Kind::Project | Kind::Event => {
                    format!("/calendar?open={}&id={id}", kind.as_str())
                }
                Kind::Finance => format!("/finance?open=entry&id={id}"),
                Kind::Mail => format!("/mail?open=object&id={id}"),
                Kind::Material => format!("/materials?open=entry&id={id}"),
            };
            Ok(Item {
                kind,
                id,
                title,
                detail,
                href,
            })
        })
        .collect()
}
fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}
fn excerpt(s: &str) -> String {
    let mut chars = s.chars();
    let mut out: String = chars.by_ref().take(160).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}
fn join(fields: &[&str]) -> String {
    fields
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" · ")
}
fn finance_label(c: &Connection, kind: &str, d: &Value) -> Result<(String, String), ApiError> {
    let leg = |value: &Value, label: &str| -> Result<String, ApiError> {
        if value.is_null() {
            return Ok(String::new());
        }
        let currency: String = c.query_row(
            "SELECT currency FROM finance_endpoints WHERE id=?1",
            [text(value, "endpoint")],
            |r| r.get(0),
        )?;
        Ok(format!("{label} {} {currency}", text(value, "amount")))
    };
    let result = match kind {
        "account" => {
            let amounts = d["currencies"]
                .as_array()
                .ok_or_else(ApiError::internal)?
                .iter()
                .map(|v| format!("{} 初始 {}", text(v, "currency"), text(v, "initial")))
                .collect::<Vec<_>>()
                .join(" · ");
            (text(d, "name").into(), format!("账户 · {amounts}"))
        }
        "transaction" => {
            let title = if text(d, "category").is_empty() {
                match text(d, "kind") {
                    "income" => "收入",
                    "expense" => "支出",
                    "transfer" => "转账",
                    _ => "余额调整",
                }
            } else {
                text(d, "category")
            };
            (
                title.into(),
                join(&[
                    text(d, "date"),
                    &leg(&d["from"], "转出")?,
                    &leg(&d["to"], "转入")?,
                    &excerpt(text(d, "note")),
                ]),
            )
        }
        "budget" => (
            format!("{} 预算", text(d, "month")),
            format!("{} {}", text(d, "limit"), text(d, "currency")),
        ),
        "bill_plan" => {
            let revision = d["revisions"]
                .as_array()
                .and_then(|v| v.last())
                .ok_or_else(ApiError::internal)?;
            let terms = &revision["terms"];
            (
                text(terms, "name").into(),
                join(&[
                    "周期计划",
                    text(terms, "amount"),
                    text(terms, "currency"),
                    &excerpt(text(terms, "note")),
                ]),
            )
        }
        "bill_period" => {
            let terms = &d["terms"];
            (
                format!("{} {}", text(terms, "name"), text(d, "month")),
                join(&[
                    if d["handling"]["status"] == "confirmed" {
                        "已确认期次"
                    } else {
                        "已跳过期次"
                    },
                    "计划金额",
                    text(terms, "amount"),
                    text(terms, "currency"),
                ]),
            )
        }
        _ => return Err(ApiError::internal()),
    };
    Ok(result)
}
fn mail_label(c: &Connection, kind: &str, d: &Value) -> Result<(String, String), ApiError> {
    let account = if let Some(id) = d["account_id"].as_str() {
        c.query_row("SELECT json_extract(data,'$.label') FROM mail_objects WHERE id=?1 AND kind='account' AND deleted=0",[id],|r|r.get::<_,String>(0)).optional()?.unwrap_or_default()
    } else {
        String::new()
    };
    Ok(match kind {
        "account" => (
            text(d, "label").into(),
            join(&["邮箱", text(d, "address"), text(d, "status")]),
        ),
        "folder" => (text(d, "display_name").into(), join(&[&account, "文件夹"])),
        "message" => (
            if text(d, "subject").is_empty() {
                "(无主题)"
            } else {
                text(d, "subject")
            }
            .into(),
            join(&[
                &account,
                text(&d["from"], "address"),
                text(d, "received_at"),
                if d["remote_missing"] == true {
                    "原邮箱已缺失，本地副本保留"
                } else {
                    "邮件"
                },
            ]),
        ),
        "draft" => (
            if text(d, "subject").is_empty() {
                "(未命名草稿)"
            } else {
                text(d, "subject")
            }
            .into(),
            join(&[&account, "Hub 草稿", &excerpt(text(d, "body_text"))]),
        ),
        "operation" => (
            match text(&d["action"], "type") {
                "sync" => "同步邮箱",
                "save_draft" => "保存原邮箱草稿",
                "send" => "发送邮件",
                "set_read" => "更新已读状态",
                "move" => "移动邮件",
                _ => "删除原邮箱邮件",
            }
            .into(),
            join(&[
                &account,
                text(d, "state"),
                text(&d["frozen_draft"], "subject"),
            ]),
        ),
        _ => return Err(ApiError::internal()),
    })
}
