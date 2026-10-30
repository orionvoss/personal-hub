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
    BillPlan {
        #[serde(flatten)]
        plan: super::bills::Plan,
    },
    BillPeriod {
        #[serde(flatten)]
        period: Box<super::bills::Period>,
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
    CreateBill {
        start_month: String,
        terms: super::bills::Terms,
        end_date: Option<String>,
    },
    EditBill {
        terms: super::bills::Terms,
        end_date: Option<String>,
    },
    EndBill {},
    SkipBill {
        plan_id: String,
        plan_version: i64,
        month: String,
    },
    ConfirmBill {
        plan_id: String,
        plan_version: i64,
        month: String,
        account_version: i64,
        transaction: TransactionData,
    },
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
            Self::BillPlan { .. } => "bill_plan",
            Self::BillPeriod { .. } => "bill_period",
        }
    }
}
impl Operation {
    pub(super) fn is_bill(&self) -> bool {
        matches!(
            self,
            Self::CreateBill { .. }
                | Self::EditBill { .. }
                | Self::EndBill { .. }
                | Self::SkipBill { .. }
                | Self::ConfirmBill { .. }
        )
    }
}
impl Snapshot {
    // Public-JSON consumers reuse the domain's exact typed validation. This
    // checks shape only; references and transitions remain the HTTP authority.
    pub(crate) fn valid_public(&self) -> bool {
        crate::core::identity::valid_id(&self.id)
            && self.version > 0
            && crate::modules::time::dates::instant(&self.created_at).is_ok()
            && crate::modules::time::dates::instant(&self.updated_at).is_ok()
            && self.deleted == self.data.is_none()
            && matches!(
                self.kind.as_str(),
                "account" | "transaction" | "budget" | "bill_plan" | "bill_period"
            )
            && self
                .data
                .as_ref()
                .is_none_or(|d| d.kind() == self.kind && d.validate().is_ok())
            && (self.kind != "bill_period" || (!self.deleted && self.version == 1))
    }
    pub(super) fn transaction(&self) -> Option<&TransactionData> {
        match &self.data {
            Some(Data::Transaction { transaction }) => Some(transaction),
            _ => None,
        }
    }
}
