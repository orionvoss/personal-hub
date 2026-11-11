use super::RuleVersion;
use crate::modules::mail::model::*;

pub(super) fn account<'a>(
    ctx: &'a ContextView<'_>,
    id: &str,
) -> Result<&'a AccountData, &'static str> {
    match ctx
        .objects
        .get(id)
        .filter(|s| !s.deleted)
        .and_then(|s| s.data.as_ref())
    {
        Some(Data::Account(d)) => Ok(d),
        _ => Err("mail_account_not_found"),
    }
}
pub(super) fn message<'a>(
    ctx: &'a ContextView<'_>,
    id: &str,
    version: i64,
    account_id: &str,
) -> Result<&'a MessageData, &'static str> {
    let s = ctx
        .objects
        .get(id)
        .filter(|s| !s.deleted && s.version == version)
        .ok_or("mail_source_changed")?;
    match &s.data {
        Some(Data::Message(d)) if d.account_id == account_id && !d.remote_missing => Ok(d),
        _ => Err("mail_source_unavailable"),
    }
}
pub(super) fn validate_draft(
    d: &DraftData,
    ctx: &ContextView<'_>,
    sending: bool,
    rules: RuleVersion,
) -> Result<(), &'static str> {
    let a = account(ctx, &d.account_id)?;
    if a.provider == Provider::CloudMail
        && (!d.cc.is_empty() || !d.bcc.is_empty() || d.mode == "reply_all")
    {
        return Err("mail_capability_unavailable");
    }
    let no_recipient = match rules {
        RuleVersion::ToRequired => d.to.is_empty(),
        RuleVersion::AnyRecipient | RuleVersion::MultiProvider => {
            d.to.is_empty() && d.cc.is_empty() && d.bcc.is_empty()
        }
    };
    if sending && no_recipient {
        return Err("mail_recipient_required");
    }
    if let Some(id) = &d.source_message_id {
        let Some(Data::Message(m)) = ctx
            .objects
            .get(id)
            .filter(|s| !s.deleted)
            .and_then(|s| s.data.as_ref())
        else {
            return Err("mail_source_unavailable");
        };
        if m.account_id != d.account_id || m.remote_missing {
            return Err("mail_source_unavailable");
        }
    }
    if d.attachments
        .iter()
        .any(|a| ctx.blobs.get(&a.hash) != Some(&a.bytes))
    {
        return Err("mail_attachment_unavailable");
    }
    Ok(())
}
