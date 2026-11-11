//! Fixed search and primary-key lookup shapes over the existing authorities.
use super::Kind;

pub(super) fn select(kind: Kind, exact: bool) -> &'static str {
    // A nullable-ID OR predicate makes SQLite scan the ordered index even for a
    // single reference. Keep a dedicated equality shape so it can seek by PK.
    // Both variants are compile-time strings; no user text becomes SQL syntax.
    macro_rules! query {
        ($before:literal, $column:literal, $after:literal) => {
            if exact {
                concat!($before, $column, "=?1", $after)
            } else {
                concat!($before, "?1 IS NULL", $after)
            }
        };
    }
    match kind {
        Kind::Todo => {
            query!(
                "SELECT id,'todo',json_object('title',title,'completed',completed) FROM todos WHERE deleted=0 AND ",
                "id",
                " AND (?2='' OR instr(lower(title),?2)>0) ORDER BY id COLLATE BINARY LIMIT ?3"
            )
        }
        Kind::Project => {
            query!(
                "SELECT id,'project',data FROM time_projects WHERE deleted=0 AND ",
                "id",
                " AND (?2='' OR instr(lower(json_extract(data,'$.title')||' '||coalesce(json_extract(data,'$.description'),'')),?2)>0) ORDER BY id COLLATE BINARY LIMIT ?3"
            )
        }
        Kind::Event => {
            query!(
                "SELECT id,'event',data FROM events WHERE deleted=0 AND ",
                "id",
                " AND (?2='' OR instr(lower(json_extract(data,'$.title')||' '||coalesce(json_extract(data,'$.description'),'')||' '||coalesce(json_extract(data,'$.location'),'')),?2)>0) ORDER BY id COLLATE BINARY LIMIT ?3"
            )
        }
        Kind::Finance => {
            query!(
                "SELECT id,kind,json_object('id',id,'kind',kind,'version',version,'deleted',json('false'),'created_at',created_at,'updated_at',updated_at,'data',json(data)) FROM finance_entries WHERE deleted=0 AND ",
                "id",
                " AND (?2='' OR EXISTS(SELECT 1 FROM json_tree(data) WHERE key IN('name','category','note','month','currency') AND type='text' AND instr(lower(value),?2)>0)) ORDER BY id COLLATE BINARY LIMIT ?3"
            )
        }
        Kind::Mail => {
            query!(
                "SELECT o.id,o.kind,o.data FROM mail_objects o LEFT JOIN mail_message_search s ON s.object_id=o.id WHERE o.deleted=0 AND NOT(o.kind='folder' AND json_extract(o.data,'$.remote_missing')=1) AND ",
                "o.id",
                " AND (?2='' OR instr(lower(coalesce(s.text,'')||' '||coalesce(json_extract(o.data,'$.subject'),'')||' '||coalesce(json_extract(o.data,'$.body_text'),'')||' '||coalesce(json_extract(o.data,'$.label'),'')||' '||coalesce(json_extract(o.data,'$.address'),'')||' '||coalesce(json_extract(o.data,'$.display_name'),'')||' '||coalesce(json_extract(o.data,'$.frozen_draft.subject'),'')),?2)>0) ORDER BY o.id COLLATE BINARY LIMIT ?3"
            )
        }
        Kind::Material => {
            query!(
                "SELECT id,kind,data FROM material_entries WHERE deleted=0 AND ",
                "id",
                " AND (?2='' OR instr(lower(json_extract(data,'$.title')||' '||json_extract(data,'$.collection')||' '||json_extract(data,'$.content')||' '||coalesce(json_extract(data,'$.url'),'')||' '||coalesce(json_extract(data,'$.file.filename'),'')),?2)>0 OR EXISTS(SELECT 1 FROM json_each(data,'$.tags') WHERE instr(lower(value),?2)>0)) ORDER BY id COLLATE BINARY LIMIT ?3"
            )
        }
    }
}
