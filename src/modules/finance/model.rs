use super::money::Money;
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Currency {
    pub id: String,
    pub currency: String,
    pub initial: Money,
    pub start_date: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Leg {
    pub endpoint: String,
    pub amount: Money,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    Income,
    Expense,
    Transfer,
    Adjustment,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct TransactionData {
    pub kind: Kind,
    pub date: String,
    pub minute: String,
    pub from: Option<Leg>,
    pub to: Option<Leg>,
    pub category: String,
    pub note: String,
    #[serde(default = "enabled")]
    pub included_in_budget: bool,
}
fn enabled() -> bool {
    true
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Data {
    Account {
        name: String,
        currencies: Vec<Currency>,
    },
    Transaction {
        #[serde(flatten)]
        transaction: TransactionData,
    },
    Budget {
        month: String,
        currency: String,
        limit: Money,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    pub id: String,
    pub kind: String,
    pub version: i64,
    pub deleted: bool,
    pub created_at: String,
    pub updated_at: String,
    pub(super) data: Option<Data>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Mutation {
    pub request_id: String,
    pub id: String,
    pub base_version: i64,
    pub operation: Operation,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Operation {
    Put {
        data: Data,
    },
    Delete {},
    Adjust {
        endpoint: String,
        account_version: i64,
        expected_balance: Money,
        target_balance: Money,
        date: String,
        minute: String,
        note: String,
    },
}
impl Data {
    pub(super) fn kind(&self) -> &'static str {
        match self {
            Self::Account { .. } => "account",
            Self::Transaction { .. } => "transaction",
            Self::Budget { .. } => "budget",
        }
    }
}
impl Snapshot {
    pub(super) fn transaction(&self) -> Option<&TransactionData> {
        match &self.data {
            Some(Data::Transaction { transaction }) => Some(transaction),
            _ => None,
        }
    }
}
