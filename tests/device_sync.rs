//! Real-process/HTTP contracts. Shared support is separate from the scenarios.
mod support;
use support::*;

#[path = "device_sync/identity_sync.rs"]
mod identity_sync;

#[path = "device_sync/backup_restore.rs"]
mod backup_restore;

#[path = "device_sync/todos.rs"]
mod todos;

#[path = "device_sync/events.rs"]
mod events;

#[path = "device_sync/recurrence.rs"]
mod recurrence;

#[path = "device_sync/deadlines.rs"]
mod deadlines;

#[path = "device_sync/planning.rs"]
mod planning;

#[path = "device_sync/calendar_completion.rs"]
mod calendar_completion;

#[path = "device_sync/finance.rs"]
mod finance;
#[path = "device_sync/startup.rs"]
mod startup;
