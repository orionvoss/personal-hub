//! Mail search labels retain the original account and source context.
use super::*;

pub(in crate::core::search) fn mail_label(
    c: &Connection,
    kind: &str,
    d: &Value,
) -> Result<(String, String), ApiError> {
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
