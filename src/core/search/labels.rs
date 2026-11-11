use super::*;

pub(super) fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}
pub(super) fn excerpt(s: &str) -> String {
    let mut chars = s.chars();
    let mut out: String = chars.by_ref().take(160).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}
pub(super) fn join(fields: &[&str]) -> String {
    fields
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" · ")
}
pub(super) fn finance_label(
    c: &Connection,
    kind: &str,
    d: &Value,
) -> Result<(String, String), ApiError> {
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
pub(super) fn mail_label(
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
