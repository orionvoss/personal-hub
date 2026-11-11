//! Synthetic cross-module browser data. Every object uses the normal HTTP contract.
use super::*;

fn post(f: &Fixture, s: &Server, h: &Path, path: &str, body: Value) -> Value {
    let result = call(f, s, h, "POST", path, Some(&body));
    assert_eq!(result.status, 200, "UI fixture {path}: {}", result.body);
    result.body
}

fn finance(f: &Fixture, s: &Server, h: &Path, id: &str, operation: Value) {
    post(
        f,
        s,
        h,
        "/finance/commands",
        json!({
            "request_id":format!("ui-create-{id}"), "id":id,
            "base_version":0, "operation":operation
        }),
    );
}

fn slot(today: &str, start: &str, end: &str) -> Value {
    json!({
        "start_at":format!("{today}T{start}:00.123456789Z"),
        "end_at":format!("{today}T{end}:00.987654321Z"),
        "time_zone":"Asia/Hong_Kong"
    })
}

fn schedule(f: &Fixture, s: &Server, h: &Path, today: &str) {
    post(
        f,
        s,
        h,
        "/projects",
        json!({
            "request_id":"ui-create-project", "id":"preview-project", "base_version":0,
            "data":{
                "kind":"project", "title":"工作空间改版（模拟）",
                "description":"统一日常操作入口，检查桌面与手机布局。仅供隔离浏览器验收。",
                "start_date":today, "end_date":null, "parent_id":null
            }
        }),
    );
    for (id, title, parent, deadline, plan, extra) in [
        (
            "preview-todo-review",
            "整理项目评审要点（模拟）",
            None,
            json!({"type":"date","date":today}),
            Value::Null,
            json!([]),
        ),
        (
            "preview-todo-slots",
            "完成工作台布局检查（模拟）",
            None,
            json!({
                "type":"instant", "at":format!("{today}T10:30:00.123456789Z"),
                "time_zone":"Asia/Hong_Kong"
            }),
            slot(today, "01:00", "02:00"),
            json!([slot(today, "06:00", "07:00")]),
        ),
        (
            "preview-todo-subtask",
            "补充手机端检查清单（模拟子任务）",
            Some("preview-todo-review"),
            json!({"type":"date","date":today}),
            slot(today, "08:00", "08:30"),
            json!([]),
        ),
    ] {
        post(
            f,
            s,
            h,
            "/todos",
            json!({
                "request_id":format!("ui-create-{id}"), "id":id, "base_version":0,
                "title":title, "deadline":deadline, "plan":plan, "extra_plans":extra,
                "completed":false, "completed_at":null,
                "relations":{
                    "parent_id":parent, "primary_project_id":"preview-project", "project_ids":[]
                }
            }),
        );
    }
    post(
        f,
        s,
        h,
        "/todo-series",
        json!({
            "request_id":"ui-create-todo-series", "id":"preview-todo-series", "base_version":0,
            "data":{
                "title":"每日整理收件箱（模拟）", "start_date":today, "ended_on":null,
                "rule":{"frequency":"daily","interval":1,"weekdays":[],"ending":{"type":"count","count":14}},
                "relations":{"parent_id":null,"primary_project_id":"preview-project","project_ids":[]}
            }
        }),
    );
    post(
        f,
        s,
        h,
        "/events",
        json!({
            "request_id":"ui-create-event", "id":"preview-event", "base_version":0,
            "data":{
                "title":"项目评审（模拟）", "description":"核对工作台、日程与记账的主要操作。",
                "location":"线上会议 · 模拟", "time":{
                    "type":"timed", "start_at":format!("{today}T03:00:00.123456789Z"),
                    "end_at":format!("{today}T04:00:00.987654321Z"), "time_zone":"Asia/Hong_Kong"
                }
            }
        }),
    );
}

fn accounting(f: &Fixture, s: &Server, h: &Path, today: &str) {
    let month = &today[..7];
    finance(
        f,
        s,
        h,
        "preview-account",
        json!({"type":"put","data":{
            "type":"account", "name":"日常账户（模拟）", "currencies":[
                {"id":"preview-cny","currency":"CNY","initial":"5000.12345678","start_date":today},
                {"id":"preview-usd","currency":"USD","initial":"320.87654321","start_date":today}
            ]
        }}),
    );
    for (id, kind, minute, category, note, from, to, budget) in [
        (
            "preview-expense",
            "expense",
            "12:20",
            "餐饮",
            "午餐 · 八位金额验收样本",
            json!({"endpoint":"preview-cny","amount":"38.12345678"}),
            Value::Null,
            true,
        ),
        (
            "preview-income",
            "income",
            "09:15",
            "项目收入",
            "模拟项目款项",
            Value::Null,
            json!({"endpoint":"preview-cny","amount":"1280.87654321"}),
            false,
        ),
        (
            "preview-transfer",
            "transfer",
            "10:30",
            "换汇",
            "CNY 与 USD 分别记录实际金额",
            json!({"endpoint":"preview-cny","amount":"700.00000001"}),
            json!({"endpoint":"preview-usd","amount":"100.12345678"}),
            false,
        ),
    ] {
        finance(
            f,
            s,
            h,
            id,
            json!({"type":"put","data":{
                "type":"transaction", "kind":kind, "date":today, "minute":minute,
                "from":from, "to":to, "category":category, "note":note,
                "included_in_budget":budget
            }}),
        );
    }
    finance(
        f,
        s,
        h,
        "preview-budget",
        json!({"type":"put","data":{
            "type":"budget", "month":month, "currency":"CNY", "limit":"2400.12345678"
        }}),
    );
    finance(
        f,
        s,
        h,
        "preview-bill",
        json!({
            "type":"create_bill", "start_month":month, "end_date":null,
            "terms":{
                "name":"服务订阅（模拟）", "day":today[8..].parse::<u32>().unwrap(),
                "kind":"expense", "currency":"CNY", "endpoint":"preview-cny",
                "amount":"99.12345678", "category":"订阅", "note":"到期不会自动入账",
                "included_in_budget":true
            }
        }),
    );
}

fn materials(f: &Fixture, s: &Server, h: &Path) {
    for (id, kind, title, collection, content, url, links) in [
        (
            "preview-note-meeting",
            "note",
            "项目评审记录（模拟）",
            "工作笔记",
            "本次评审核对统一导航、日期精度与手机布局。\n\n待办：补充检查清单，记录需要调整的界面细节。",
            None,
            json!([{"kind":"project","id":"preview-project"},{"kind":"todo","id":"preview-todo-review"}]),
        ),
        (
            "preview-note-budget",
            "note",
            "本月开支说明（模拟）",
            "日常记录",
            "这是一份隔离样本，用于验证资料编辑与原对象跳转。\n记账金额由记账模块保存，本笔记仅引用原流水。",
            None,
            json!([{"kind":"finance","id":"preview-expense"}]),
        ),
        (
            "preview-bookmark",
            "bookmark",
            "设计参考入口（模拟书签）",
            "参考资料",
            "保留网址与备注；不会抓取远程页面。example.test 为保留测试域名。",
            Some("https://example.test/design"),
            json!([]),
        ),
    ] {
        post(
            f,
            s,
            h,
            "/materials/commands",
            json!({
                "request_id":format!("ui-create-{id}"), "material_id":id, "base_version":0,
                "operation":{"type":"create","kind":kind,"data":{
                    "title":title, "collection":collection, "tags":["模拟","界面验收"],
                    "links":links, "content":content, "url":url, "file":null
                }}
            }),
        );
    }
}

// Two isolated devices edit the same established task. Leave the captured
// candidates unresolved so browser acceptance can inspect and decide explicitly.
pub(super) fn seed_conflict(f: &Fixture, s: &Server, h: &Path) {
    let peer = f.add("ui-conflict-peer");
    let path = "/todos/preview-todo-review";
    let before = call(f, s, &peer, "GET", path, None);
    assert_eq!(before.status, 200, "{}", before.body);
    let base_version = before.body["todo"]["version"].as_i64().unwrap();
    let remote_title = "整理评审要点：加入发布检查（服务器候选）";
    let local_title = "整理评审要点：补充手机检查（本机候选）";
    let remote = call(
        f,
        s,
        h,
        "PUT",
        &format!("{path}/title"),
        Some(&json!({
            "request_id":"ui-review-remote-update", "base_version":base_version,
            "title":remote_title
        })),
    );
    assert_eq!(remote.status, 200, "{}", remote.body);
    let local = call(
        f,
        s,
        &peer,
        "PUT",
        &format!("{path}/title"),
        Some(&json!({
            "request_id":"ui-review-local-conflict", "base_version":base_version,
            "title":local_title
        })),
    );
    assert_eq!(local.status, 409, "{}", local.body);
    assert_eq!(local.body["error"], "version_conflict");
    let list = call(f, s, h, "GET", "/sync/conflicts", None);
    assert_eq!(list.status, 200, "{}", list.body);
    let id = list.body["conflicts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["request_id"] == "ui-review-local-conflict")
        .expect("captured UI conflict")["id"]
        .as_str()
        .unwrap();
    let result = call(f, s, h, "GET", &format!("/sync/conflicts/{id}"), None);
    assert_eq!(result.status, 200, "{}", result.body);
    let detail = &result.body["conflict"];
    assert_eq!(detail["base"], before.body["todo"]);
    assert_eq!(detail["local"]["title"], local_title);
    assert_eq!(detail["remote"]["title"], remote_title);
    assert_eq!(detail["current"], remote.body["todo"]);
    assert_eq!(detail["resolved"], false);
    assert_eq!(detail["decisions"], json!([]));
    println!("UI_BROWSER_CONFLICT={id}; retained base and both candidates, unresolved");
}

pub(crate) fn seed(f: &Fixture, s: &Server, h: &Path) {
    let reference = call(f, s, h, "GET", "/finance/accounts", None);
    assert_eq!(reference.status, 200, "{}", reference.body);
    let today = reference.body["reference"]["today"].as_str().unwrap();
    schedule(f, s, h, today);
    accounting(f, s, h, today);
    materials(f, s, h);
    seed_conflict(f, s, h);
    println!("UI_BROWSER_DATE={today}; synthetic tasks, project, event, accounting and materials");
}
