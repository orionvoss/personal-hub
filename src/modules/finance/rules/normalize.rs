//! Canonical command inputs, including the explicit bill and adjustment commands.
use super::{minute, month, text};
use crate::{
    core::identity::valid_id,
    modules::{finance::model::*, time::dates},
};
impl Mutation {
    pub(in crate::modules::finance) fn normalize(&mut self) -> Result<(), &'static str> {
        if !valid_id(&self.request_id) || !valid_id(&self.id) || self.base_version < 0 {
            return Err("invalid_finance_mutation");
        }
        match &mut self.operation {
            Operation::CreateBill {
                start_month,
                terms,
                end_date,
            } => {
                month(start_month)?;
                terms.validate()?;
                crate::modules::finance::bills::validate_end(
                    start_month,
                    terms.day,
                    end_date.as_deref(),
                )?;
            }
            Operation::EditBill { terms, end_date } => {
                terms.validate()?;
                if let Some(d) = end_date {
                    dates::date(d)?;
                }
            }
            Operation::EndBill {} => {}
            Operation::SkipBill {
                plan_id,
                plan_version,
                month: m,
            }
            | Operation::ConfirmBill {
                plan_id,
                plan_version,
                month: m,
                ..
            } => {
                if !valid_id(plan_id)
                    || *plan_version <= 0
                    || self.id != crate::modules::finance::bills::period_id(plan_id, m)
                {
                    return Err("invalid_bill_identity");
                }
                month(m)?;
                if let Operation::ConfirmBill {
                    account_version,
                    transaction,
                    ..
                } = &self.operation
                {
                    if *account_version <= 0 {
                        return Err("invalid_bill_confirmation");
                    }
                    Data::Transaction {
                        transaction: transaction.clone(),
                    }
                    .validate()?;
                }
            }
            Operation::Put { data } => {
                if matches!(data, Data::BillPlan { .. } | Data::BillPeriod { .. }) {
                    return Err("use_bill_commands");
                }
                data.validate()?;
                if let Data::Account { currencies, .. } = data {
                    currencies.sort_by(|a, b| a.id.cmp(&b.id));
                }
            }
            Operation::Delete {} => {}
            Operation::Adjust {
                endpoint,
                account_version,
                date,
                minute: m,
                note,
                ..
            } => {
                if !valid_id(endpoint) || *account_version <= 0 || !minute(m) || !text(note, 8192) {
                    return Err("invalid_finance_adjustment");
                }
                dates::date(date)?;
            }
        }
        Ok(())
    }
}
