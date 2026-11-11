use super::*;
use crate::modules::finance::{money::Money, rules, storage::storage_data};

#[test]
fn finance_posting_exists_keeps_same_day_zero_net_account_referenced() {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch(
        "CREATE TABLE finance_entries(id TEXT PRIMARY KEY,kind TEXT,version INTEGER,deleted INTEGER,data TEXT,created_at TEXT,updated_at TEXT);
         CREATE TABLE finance_postings(transaction_id TEXT,endpoint_id TEXT,date TEXT,delta INTEGER);
         CREATE INDEX finance_endpoint_dates ON finance_postings(endpoint_id,date,transaction_id);
         INSERT INTO finance_postings VALUES('income','cny','2026-01-01',1),('expense','cny','2026-01-01',-1);",
    ).unwrap();
    let data = Data::Account {
        name: "test".into(),
        currencies: vec![Currency {
            id: "cny".into(),
            currency: "CNY".into(),
            initial: Money(0),
            start_date: "2026-01-01".into(),
        }],
    };
    c.execute(
        "INSERT INTO finance_entries VALUES('account','account',1,0,?1,?2,?2)",
        [storage_data(&data).unwrap(), "2026-01-01T00:00:00Z".into()],
    )
    .unwrap();
    let book = SqlBook(&c);
    assert_eq!(book.days("cny").unwrap()["2026-01-01"], 0);
    assert!(book.has_postings("cny").unwrap());
    assert!(!book.has_postings("missing").unwrap());
    let request = Mutation {
        request_id: "delete".into(),
        id: "account".into(),
        base_version: 1,
        operation: Operation::Delete {},
    };
    assert_eq!(
        rules::apply(&book, &request, "2026-01-02T00:00:00Z"),
        Err("finance_account_referenced")
    );
    c.execute("DELETE FROM finance_postings", []).unwrap();
    assert!(!book.has_postings("cny").unwrap());
    assert!(
        rules::apply(&book, &request, "2026-01-02T00:00:00Z")
            .unwrap()
            .unwrap()
            .deleted
    );
}
