use super::labels::{excerpt, finance_label, join, mail_label, text};
use super::*;

pub(super) fn sequence(c: &Connection) -> Result<i64, ApiError> {
    Ok(c.query_row(
        "SELECT coalesce(max(sequence),0) FROM sync_changes",
        [],
        |r| r.get(0),
    )?)
}

pub(super) fn select(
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
