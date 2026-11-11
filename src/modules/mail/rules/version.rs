//! Receipt-selected rule semantics; never part of a public request or snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i64)]
pub(crate) enum RuleVersion {
    ToRequired = 1,
    AnyRecipient = 2,
}

impl RuleVersion {
    pub(crate) const CURRENT: Self = Self::AnyRecipient;
}

impl TryFrom<i64> for RuleVersion {
    type Error = &'static str;

    fn try_from(value: i64) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::ToRequired),
            2 => Ok(Self::AnyRecipient),
            _ => Err("invalid_mail_rule_version"),
        }
    }
}
