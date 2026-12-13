#[test]
fn pins_ready_list_covers_all() {
    let ids = |list: &[&str]| list.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
    assert!(super::covers(&ids(&["$a", "$b"]), &ids(&["$b", "$a"])));
    assert!(!super::covers(&ids(&[]), &ids(&["$a"])), "not loaded yet");
    assert!(
        !super::covers(&ids(&["$a", "$b"]), &ids(&["$a"])),
        "unpin not loaded"
    );
    assert!(super::covers(&ids(&[]), &ids(&[])));
}
