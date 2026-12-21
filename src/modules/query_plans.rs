//! Keep the production seek queries indexable as filters evolve.
use rusqlite::{Connection, StatementStatus, params_from_iter, types::Value};

#[test]
fn paged_domain_queries_seek_primary_keys_and_preserve_cursor_boundaries() {
    use Value::{Integer as I, Null as N, Text as T};
    let mut c = Connection::open_in_memory().unwrap();
    crate::core::storage::upgrade(&mut c).unwrap();
    let cases = [
        (
            "vault",
            super::vault::LIST_SQL,
            "vault_objects",
            "item",
            1,
            vec![I(0), N, I(4)],
        ),
        (
            "material",
            super::material::LIST_SQL,
            "material_entries",
            "note",
            3,
            vec![N, N, N, N, T(String::new()), I(4)],
        ),
        (
            "mail",
            super::mail::queries::LIST_SQL,
            "mail_objects",
            "message",
            2,
            vec![
                T("message".into()),
                N,
                N,
                N,
                T(String::new()),
                N,
                N,
                N,
                I(4),
            ],
        ),
        (
            "todo_series",
            super::time::todo_series::LIST_SQL,
            "todo_series",
            "",
            0,
            vec![N, T(String::new()), I(4)],
        ),
    ];
    for (name, sql, table, kind, cursor_index, mut parameters) in cases {
        // These rows exercise the SQL projection, not domain deserialization.
        let insert = if kind.is_empty() {
            format!("INSERT INTO {table}(id,version,deleted,data) VALUES(?1,1,0,?2)")
        } else {
            format!("INSERT INTO {table}(id,kind,version,deleted,data) VALUES(?1,'{kind}',1,0,?2)")
        };
        for id in ["A", "a", "z"] {
            c.execute(&insert, (id, r#"{"title":"synthetic"}"#))
                .unwrap();
        }
        parameters[cursor_index] = T("a".into());
        let plan: Vec<String> = c
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .query_map(params_from_iter(&parameters), |row| row.get(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            plan.iter()
                .any(|step| step.starts_with("SEARCH ") && step.contains("(id>?)")),
            "{name} must seek after its cursor instead of rescanning earlier IDs: {plan:?}"
        );
        for (after, expected) in [
            ("", vec!["A", "a", "z"]),
            ("A", vec!["a", "z"]),
            ("a", vec!["z"]),
            ("z", vec![]),
        ] {
            parameters[cursor_index] = T(after.into());
            let mut statement = c.prepare(sql).unwrap();
            let ids = statement
                .query_map(params_from_iter(&parameters), |row| row.get::<_, String>(0))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            assert_eq!(ids, expected, "{name} cursor {after:?}");
            assert_eq!(
                statement.get_status(StatementStatus::FullscanStep),
                0,
                "{name}"
            );
        }
    }
}

#[test]
fn module_stream_queries_seek_their_scope_and_sequence_without_sorting() {
    use crate::core::{identity::Scope, sync::module_select_sql};
    let mut connection = Connection::open_in_memory().unwrap();
    crate::core::storage::upgrade(&mut connection).unwrap();
    for scope in [
        Scope::Time,
        Scope::Finance,
        Scope::Material,
        Scope::Mail,
        Scope::Vault,
    ] {
        let sql = module_select_sql(super::SYNC_ENTITIES, scope, true);
        let plan: Vec<String> = connection
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .query_map(rusqlite::params![7, 100, scope.as_str(), 201], |row| {
                row.get(3)
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            plan.iter().any(|step| step.starts_with("SEARCH ")
                && step.contains("object_changes_module_sequence")
                && step.contains("<expr>=?")),
            "{scope:?} must seek its own history: {plan:?}"
        );
        assert!(
            plan.iter()
                .all(|step| !step.contains("TEMP B-TREE") && !step.starts_with("SCAN ")),
            "{scope:?} must preserve sequence order without scanning or sorting other modules: {plan:?}"
        );
    }
}

#[test]
fn reference_lookup_seeks_primary_keys_without_scanning_other_objects() {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::core::storage::upgrade(&mut connection).unwrap();
    for source in super::SEARCH_SOURCES {
        let mut statement = connection
            .prepare(&format!("EXPLAIN QUERY PLAN {}", source.exact_sql))
            .unwrap();
        let plan: Vec<String> = statement
            .query_map(rusqlite::params!["t-009999", "", 1], |row| row.get(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            plan.iter()
                .any(|step| step.starts_with("SEARCH ") && step.contains("(id=?)")),
            "{}: reference lookup must seek the authority's primary key: {plan:?}",
            source.kind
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
    let todo = super::SEARCH_SOURCES
        .iter()
        .copied()
        .find(|source| source.kind == "todo")
        .unwrap();
    let mut lookup = connection.prepare(todo.exact_sql).unwrap();
    let found: String = lookup
        .query_row(rusqlite::params!["t-009999", "", 1], |row| row.get(0))
        .unwrap();
    assert_eq!(found, "t-009999");
    assert_eq!(lookup.get_status(StatementStatus::FullscanStep), 0);
    assert!(lookup.get_status(StatementStatus::VmStep) < 100);
    let first: String = connection
        .query_row(
            todo.list_sql,
            rusqlite::params![Option::<&str>::None, "", 1],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(first, "t-000000");
}
