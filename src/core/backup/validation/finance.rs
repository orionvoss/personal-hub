//! Finance replays its own typed transitions against the historical account state.
pub(super) fn validate(c: &rusqlite::Connection) -> Result<(), String> {
    crate::modules::finance::validation::validate(c)
}
