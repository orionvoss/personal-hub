//! Non-secret vault status only; cryptography remains in the browser.
use super::*;

pub(super) fn add_tools(c: &mut Catalog) {
    add(
        c,
        "vault_status",
        "只读密码库是否初始化、密文条目数量与未解决冲突数量；网页锁定状态不可从服务端获知。不返回密文正文或秘密。",
        false,
        object(json!({}), &[]),
    );
}

pub(super) fn success() -> Value {
    let seq = integer(0, i64::MAX);
    let boolean = json!({"type":"boolean"});
    object(
        json!({"initialized":boolean,"item_count":seq,"unresolved_conflict_count":seq,"lock_state":{"const":"unknown"},"sequence":seq}),
        &[
            "initialized",
            "item_count",
            "unresolved_conflict_count",
            "lock_state",
            "sequence",
        ],
    )
}
