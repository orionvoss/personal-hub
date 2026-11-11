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
            super::material::queries::LIST_SQL,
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
