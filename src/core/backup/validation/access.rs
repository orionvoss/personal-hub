//! Owner sessions and receipt provenance.
use crate::core::storage::no_violations;
use rusqlite::Connection;

pub(super) fn validate(c: &Connection) -> Result<(), String> {
    let invalid_owner = "NOT EXISTS(SELECT 1 FROM owner_access)
         OR epoch>(SELECT epoch FROM owner_access WHERE singleton=1)
         OR (revoked=0 AND NOT EXISTS(
             SELECT 1 FROM owner_access AS owner WHERE owner.verifier IS NOT NULL AND owner.epoch=owner_sessions.epoch))";
    no_violations(c, "SELECT abs(count(*)-1) FROM owner_login_limit")?;
    no_violations(
        c,
        &format!(
            "SELECT count(*) FROM owner_sessions WHERE {invalid_owner} OR last_seen<created_at OR expires_at<=created_at"
        ),
    )?;
    Ok(())
}
