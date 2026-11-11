//! Finance search labels use the authoritative stored decimal representation.
use super::*;

pub(in crate::core::search) fn finance_label(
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
