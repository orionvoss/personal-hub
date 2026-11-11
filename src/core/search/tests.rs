use super::*;
use rusqlite::{StatementStatus, params};

#[test]
fn reference_lookup_seeks_primary_keys_without_scanning_other_objects() {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::core::storage::upgrade(&mut connection).unwrap();
    for kind in [
        Kind::Todo,
        Kind::Project,
        Kind::Event,
        Kind::Finance,
        Kind::Mail,
        Kind::Material,
    ] {
        let mut statement = connection
            .prepare(&format!("EXPLAIN QUERY PLAN {}", sql::select(kind, true)))
            .unwrap();
        let plan: Vec<String> = statement
            .query_map(params!["t-009999", "", 1], |row| row.get(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            plan.iter()
                .any(|step| step.starts_with("SEARCH ") && step.contains("(id=?)")),
            "reference lookup must seek the authority's primary key: {plan:?}"
        );
    }
    let transaction = connection.transaction().unwrap();
    {
        let mut insert = transaction
            .prepare("INSERT INTO todos(id,version,deleted,title,completed) VALUES(?1,1,0,'synthetic',0)")
            .unwrap();
        for number in 0..10_000 {
            insert.execute([format!("t-{number:06}")]).unwrap();
        }
    }
    transaction.commit().unwrap();
    let mut lookup = connection.prepare(sql::select(Kind::Todo, true)).unwrap();
    let found: String = lookup
        .query_row(params!["t-009999", "", 1], |row| row.get(0))
        .unwrap();
    assert_eq!(found, "t-009999");
    assert_eq!(lookup.get_status(StatementStatus::FullscanStep), 0);
    assert!(lookup.get_status(StatementStatus::VmStep) < 100);
    let first: String = connection
        .query_row(
            sql::select(Kind::Todo, false),
            params![Option::<&str>::None, "", 1],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(first, "t-000000");
}
