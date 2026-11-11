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
    let sql = super::sql::select(kind, id.is_some());
    let mut statement = c.prepare(sql)?;
    // Decode and discard each source row before fetching the next. Only short
    // result projections accumulate, not a page of complete notes/mail bodies.
    let rows = statement.query_map(rusqlite::params![id, q, limit as i64], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    rows.map(|row| {
        let (id, subkind, encoded) = row?;
        let data: Value = if matches!(kind, Kind::Finance) {
            // Reuse the finance authority's integer-to-decimal codec. Never use floating point or compute another balance.
            let snapshot = crate::modules::finance::decode_snapshot(&encoded)?;
            serde_json::to_value(snapshot).map_err(|_| ApiError::internal())?["data"].take()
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
