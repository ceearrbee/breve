use matrix_sdk::ruma::room_id;

use super::InviteArrivals;

#[test]
fn early_invitation_raises_nothing() {
    let mut arrivals = InviteArrivals::default();
    assert!(!arrivals.observe(room_id!("!a:example.org"), true, false));
    assert!(!arrivals.observe(room_id!("!a:example.org"), true, true));
}

#[test]
fn new_invitation_raises_one_notification() {
    let mut arrivals = InviteArrivals::default();
    assert!(arrivals.observe(room_id!("!a:example.org"), true, true));
    assert!(!arrivals.observe(room_id!("!a:example.org"), true, true));
}

#[test]
fn second_invitation_raises_again() {
    let mut arrivals = InviteArrivals::default();
    assert!(arrivals.observe(room_id!("!a:example.org"), true, true));
    assert!(!arrivals.observe(room_id!("!a:example.org"), false, true));
    assert!(arrivals.observe(room_id!("!a:example.org"), true, true));
}
