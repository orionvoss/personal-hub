use super::money::{Money, display, exact};
#[test]
fn money_boundaries_and_normalization() {
    for (input, expected) in [
        ("0.00000001", 1),
        ("-92233720368.54775808", i64::MIN),
        ("92233720368.54775807", i64::MAX),
        ("+0001.230000000", 123000000),
        ("-0", 0),
    ] {
        assert_eq!(Money::parse(input).unwrap().0, expected);
    }
    for s in [
        "92233720368.54775808",
        "-92233720368.54775809",
        "0.000000001",
        "1e2",
        "NaN",
        "1.",
        " 1",
        ".1",
    ] {
        assert!(Money::parse(s).is_err(), "{s}");
    }
    assert_eq!(exact(i128::from(i64::MAX) * 2), "184467440737.09551614");
    assert_eq!(display(800000), "0.01");
    assert_eq!(display(-500000), "-0.01");
    assert_eq!(exact(800000), "0.008");
}
#[test]
fn finance_today_uses_explicit_hong_kong() {
    assert_eq!(
        super::rules::today("2026-10-27T15:59:59.999999999Z").unwrap(),
        "2026-10-27"
    );
    assert_eq!(
        super::rules::today("2026-10-27T16:00:00.000000000Z").unwrap(),
        "2026-10-28"
    );
    assert_eq!(
        super::rules::today("2026-10-27T16:01:00Z").unwrap(),
        "2026-10-28"
    );
    assert!(super::rules::business_date("2026-10-29", "2026-10-27T16:01:00Z").is_err());
    assert!(super::rules::business_date("2026-10-28", "2026-10-27T16:01:00Z").is_ok());
}
