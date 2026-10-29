use super::model::Revision;
use super::*;
use crate::modules::finance::{model::Kind, money::Money};
fn terms(day: u32) -> Terms {
    Terms {
        name: "monthly".into(),
        day,
        kind: Kind::Expense,
        currency: "CNY".into(),
        endpoint: "cny".into(),
        amount: Money(1),
        category: String::new(),
        note: String::new(),
        included_in_budget: true,
    }
}
#[test]
fn monthly_anchors_cover_29_30_31_leap_centuries_and_cross_year() {
    for (month, day, expected) in [
        ("2024-02", 29, "2024-02-29"),
        ("2025-02", 29, "2025-02-28"),
        ("2024-02", 30, "2024-02-29"),
        ("2025-02", 31, "2025-02-28"),
        ("2025-03", 31, "2025-03-31"),
        ("2000-02", 31, "2000-02-29"),
        ("2100-02", 31, "2100-02-28"),
        ("2026-12", 31, "2026-12-31"),
        ("2027-01", 31, "2027-01-31"),
    ] {
        assert_eq!(due(month, day).unwrap(), expected);
    }
    assert_eq!(
        month_string(month_number("2026-12").unwrap() + 1).unwrap(),
        "2027-01"
    );
    assert!(month_string(9999 * 12).is_none());
}
#[test]
fn monthly_revisions_keep_identity_and_old_terms_and_inclusive_end() {
    let plan = Plan {
        start_month: "2024-01".into(),
        revisions: vec![
            Revision {
                from_month: "2024-01".into(),
                terms: terms(31),
                end_date: None,
            },
            Revision {
                from_month: "2024-03".into(),
                terms: terms(29),
                end_date: Some("2024-04-29".into()),
            },
        ],
        ended_on: None,
    };
    plan.validate().unwrap();
    assert_eq!(plan.occurrence("2024-02").unwrap().0, "2024-02-29");
    assert_eq!(plan.occurrence("2024-03").unwrap().0, "2024-03-29");
    assert!(plan.occurrence("2024-04").is_some());
    assert!(plan.occurrence("2024-05").is_none());
    assert_ne!(period_id("a", "2024-02"), period_id("b", "2024-02"));
    assert_ne!(period_id("a", "2024-02"), transaction_id("a", "2024-02"));
}
#[test]
fn monthly_window_seeks_far_future_and_jumps_over_closed_revisions() {
    let plan = Plan {
        start_month: "0001-01".into(),
        revisions: vec![
            Revision {
                from_month: "0001-01".into(),
                terms: terms(31),
                end_date: Some("0001-01-31".into()),
            },
            Revision {
                from_month: "9999-12".into(),
                terms: terms(31),
                end_date: None,
            },
        ],
        ended_on: None,
    };
    assert_eq!(
        plan.next(month_number("0001-02").unwrap()).unwrap().1,
        "9999-12-31"
    );
    assert_eq!(
        plan.next(month_number("9999-12").unwrap()).unwrap().1,
        "9999-12-31"
    );
}
