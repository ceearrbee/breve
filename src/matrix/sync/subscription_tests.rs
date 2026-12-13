#[test]
fn only_newest_set_lands() {
    let older = super::subscription_ticket();
    let newer = super::subscription_ticket();
    assert!(!super::SUBSCRIPTION_TICKET.is_current(older));
    assert!(super::SUBSCRIPTION_TICKET.is_current(newer));
}
