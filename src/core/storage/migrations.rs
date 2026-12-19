use super::schema::{APPLICATION_ID, validate_schema};
use rusqlite::{Connection, TransactionBehavior};
use tracing::info;

#[derive(Clone, Copy)]
pub(super) struct Migration {
    pub(super) version: i32,
    pub(super) name: &'static str,
    pub(super) sql: &'static str,
}

pub(super) const MIGRATIONS: [Migration; 26] = [
    Migration {
        version: 1,
        name: "0001_storage_probe",
        sql: include_str!("../../../migrations/0001_storage_probe.sql"),
    },
    Migration {
        version: 2,
        name: "0002_probe_revision",
        sql: include_str!("../../../migrations/0002_probe_revision.sql"),
    },
    Migration {
        version: 3,
        name: "0003_device_sync",
        sql: include_str!("../../../migrations/0003_device_sync.sql"),
    },
    Migration {
        version: 4,
        name: "0004_sync_history",
        sql: include_str!("../../../migrations/0004_sync_history.sql"),
    },
    Migration {
        version: 5,
        name: "0005_time_todos",
        sql: include_str!("../../../migrations/0005_time_todos.sql"),
    },
    Migration {
        version: 6,
        name: "0006_calendar_events",
        sql: include_str!("../../../migrations/0006_calendar_events.sql"),
    },
    Migration {
        version: 7,
        name: "0007_recurring_events",
        sql: include_str!("../../../migrations/0007_recurring_events.sql"),
    },
    Migration {
        version: 8,
        name: "0008_todo_deadlines",
        sql: include_str!("../../../migrations/0008_todo_deadlines.sql"),
    },
    Migration {
        version: 9,
        name: "0009_todo_planning",
        sql: include_str!("../../../migrations/0009_todo_planning.sql"),
    },
    Migration {
        version: 10,
        name: "0010_restore_instance",
        sql: include_str!("../../../migrations/0010_restore_instance.sql"),
    },
    Migration {
        version: 11,
        name: "0011_finance",
        sql: include_str!("../../../migrations/0011_finance.sql"),
    },
    Migration {
        version: 12,
        name: "0012_recurring_bills",
        sql: include_str!("../../../migrations/0012_recurring_bills.sql"),
    },
    Migration {
        version: 13,
        name: "0013_owner_sessions_conflicts",
        sql: include_str!("../../../migrations/0013_owner_sessions_conflicts.sql"),
    },
    Migration {
        version: 14,
        name: "0014_owner_access_key",
        sql: include_str!("../../../migrations/0014_owner_access_key.sql"),
    },
    Migration {
        version: 15,
        name: "0015_time_projects_subtasks",
        sql: include_str!("../../../migrations/0015_time_projects_subtasks.sql"),
    },
    Migration {
        version: 16,
        name: "0016_todo_execution",
        sql: include_str!("../../../migrations/0016_todo_execution.sql"),
    },
    Migration {
        version: 17,
        name: "0017_recurring_todos",
        sql: include_str!("../../../migrations/0017_recurring_todos.sql"),
    },
    Migration {
        version: 18,
        name: "0018_vault",
        sql: include_str!("../../../migrations/0018_vault.sql"),
    },
    Migration {
        version: 19,
        name: "0019_mail",
        sql: include_str!("../../../migrations/0019_mail.sql"),
    },
    Migration {
        version: 20,
        name: "0020_material",
        sql: include_str!("../../../migrations/0020_material.sql"),
    },
    Migration {
        version: 21,
        name: "0021_mail_rule_version",
        sql: include_str!("../../../migrations/0021_mail_rule_version.sql"),
    },
    Migration {
        version: 22,
        name: "0022_module_client_sync",
        sql: include_str!("../../../migrations/0022_module_client_sync.sql"),
    },
    Migration {
        version: 23,
        name: "0023_mail_providers",
        sql: include_str!("../../../migrations/0023_mail_providers.sql"),
    },
    Migration {
        version: 24,
        name: "0024_mail_receive",
        sql: include_str!("../../../migrations/0024_mail_receive.sql"),
    },
    Migration {
        version: 25,
        name: "0025_hub_time_zone",
        sql: include_str!("../../../migrations/0025_hub_time_zone.sql"),
    },
    Migration {
        version: 26,
        name: "0026_browser_entry",
        sql: include_str!("../../../migrations/0026_browser_entry.sql"),
    },
];

pub(crate) fn upgrade(connection: &mut Connection) -> Result<(), String> {
    migrate(connection, &MIGRATIONS)
}

pub(super) fn old_schema_error(version: i32) -> String {
    format!(
        "database schema {version} requires the schema 23 release; initialize schema 24 at a new path"
    )
}

pub(super) fn migrate(connection: &mut Connection, migrations: &[Migration]) -> Result<(), String> {
    for (index, migration) in migrations.iter().enumerate() {
        if migration.version as usize != index + 1 {
            return Err("invalid embedded migration sequence".to_owned());
        }
    }
    // Lock before reading the version so concurrent startups cannot apply it twice.
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| format!("cannot begin migration transaction: {error}"))?;
    let result = (|| -> Result<(i32, i32), String> {
        let version: i32 = transaction
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(|error| format!("cannot read database version: {error}"))?;
        let latest = migrations.last().map_or(0, |migration| migration.version);
        if version < 0 || version > latest {
            return Err(format!(
                "unsupported database version {version}; supported range is 0..={latest}"
            ));
        }
        let application: i32 = transaction
            .pragma_query_value(None, "application_id", |row| row.get(0))
            .map_err(|error| format!("cannot read database application_id: {error}"))?;
        let objects: i64 = transaction
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*'",
                [],
                |row| row.get(0),
            )
            .map_err(|error| format!("cannot inspect database schema: {error}"))?;
        if (version == 0 && (application != 0 || objects != 0))
            || (version > 0 && application != APPLICATION_ID)
        {
            return Err(format!(
                "unrecognized database identity/schema (application_id={application}, user_version={version})"
            ));
        }
        if latest >= 24 && (1..24).contains(&version) {
            return Err(old_schema_error(version));
        }
        validate_schema(&transaction, version)?;
        if version < latest {
            transaction
                .pragma_update(None, "application_id", APPLICATION_ID)
                .map_err(|error| format!("cannot record database identity: {error}"))?;
        }
        for migration in migrations
            .iter()
            .filter(|migration| migration.version > version)
        {
            transaction.execute_batch(migration.sql).map_err(|error| {
                format!(
                    "migration {} (version {}) failed: {error}",
                    migration.name, migration.version
                )
            })?;
            transaction
                .pragma_update(None, "user_version", migration.version)
                .map_err(|error| format!("cannot record migration {}: {error}", migration.name))?;
        }
        validate_schema(&transaction, latest)?;
        Ok((version, latest))
    })();

    match result {
        Ok((from, to)) => {
            transaction
                .commit()
                .map_err(|error| format!("cannot commit database migrations: {error}"))?;
            if from != to {
                info!(
                    from_version = from,
                    to_version = to,
                    "database migrations committed"
                );
            }
            Ok(())
        }
        Err(error) => {
            transaction.rollback().map_err(|rollback| {
                format!("{error}; migration rollback also failed: {rollback}")
            })?;
            Err(error)
        }
    }
}
