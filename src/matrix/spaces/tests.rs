use super::{invert_child_map, order_by_name, order_children, primary_parent, settle_children};
use std::collections::{HashMap, HashSet};

#[test]
fn readded_room_inherits_settings() {
    use matrix_sdk::ruma::events::space::child::SpaceChildEventContent;
    use matrix_sdk::ruma::{owned_server_name, SpaceChildOrder};
    let via = vec![owned_server_name!("hs")];
    let mut held = SpaceChildEventContent::new(via.clone());
    held.suggested = true;
    held.order = SpaceChildOrder::parse("b").ok();
    let kept = super::with_servers(Some(held), vec![owned_server_name!("other")]);
    assert!(kept.suggested);
    assert_eq!(kept.order.as_ref().map(|order| order.as_str()), Some("b"));
    assert_eq!(kept.via, [owned_server_name!("other")]);
    let fresh = super::with_servers(None, via);
    assert!(!fresh.suggested && fresh.order.is_none());
}

fn ids(list: &[&str]) -> HashSet<String> {
    list.iter().map(|id| (*id).to_owned()).collect()
}

#[test]
fn settle_errors_without_children() {
    let listed: HashMap<String, u8> = [("!b".to_owned(), 0)].into();
    let (all, summaries) = settle_children(Ok(ids(&["!a"])), Ok(listed)).expect("children");
    assert_eq!(all, ids(&["!a", "!b"]));
    assert_eq!(summaries.len(), 1);

    let (all, _) =
        settle_children::<u8>(Err("state".into()), Ok(HashMap::new())).expect("an answer");
    assert!(all.is_empty(), "empty answer");

    let (all, summaries) =
        settle_children::<u8>(Ok(ids(&["!a"])), Err("500".into())).expect("local children");
    assert_eq!(all, ids(&["!a"]));
    assert!(summaries.is_empty());

    assert!(settle_children::<u8>(Ok(HashSet::new()), Err("500".into())).is_err());
    assert!(settle_children::<u8>(Err("state".into()), Err("500".into())).is_err());
}

#[test]
fn order_by_name_ignores_case() {
    let mut names: HashMap<String, String> = HashMap::new();
    names.insert("!b:example.org".into(), "apple".into());
    names.insert("!a:example.org".into(), "Banana".into());
    // "!c:example.org" is named nowhere, so it orders on its own ID.
    let mut ids: Vec<String> = vec![
        "!c:example.org".into(),
        "!a:example.org".into(),
        "!b:example.org".into(),
    ];
    order_by_name(&mut ids, &names);
    assert_eq!(
        ids,
        vec!["!c:example.org", "!b:example.org", "!a:example.org"]
    );
}

#[test]
fn order_by_name_breaks_ties() {
    let mut names: HashMap<String, String> = HashMap::new();
    names.insert("!z:example.org".into(), "Work".into());
    names.insert("!y:example.org".into(), "work".into());
    let mut ids: Vec<String> = vec!["!z:example.org".into(), "!y:example.org".into()];
    order_by_name(&mut ids, &names);
    assert_eq!(ids, vec!["!y:example.org", "!z:example.org"]);
}

#[test]
fn order_children_key_then_name() {
    let mut names: HashMap<String, String> = HashMap::new();
    names.insert("!a:example.org".into(), "Alpha".into());
    names.insert("!b:example.org".into(), "Beta".into());
    names.insert("!c:example.org".into(), "Gamma".into());
    names.insert("!d:example.org".into(), "Delta".into());
    let mut orders: HashMap<String, String> = HashMap::new();
    orders.insert("!c:example.org".into(), "a".into());
    orders.insert("!b:example.org".into(), "b".into());
    let mut ids: Vec<String> = vec![
        "!a:example.org".into(),
        "!b:example.org".into(),
        "!c:example.org".into(),
        "!d:example.org".into(),
    ];
    order_children(&mut ids, &names, &orders);
    assert_eq!(
        ids,
        vec![
            "!c:example.org",
            "!b:example.org",
            "!a:example.org",
            "!d:example.org"
        ]
    );
}

#[test]
fn order_key_code_point_compare() {
    let names = HashMap::new();
    let mut orders: HashMap<String, String> = HashMap::new();
    orders.insert("!x:example.org".into(), "a".into());
    orders.insert("!y:example.org".into(), "B".into());
    let mut ids: Vec<String> = vec!["!x:example.org".into(), "!y:example.org".into()];
    order_children(&mut ids, &names, &orders);
    assert_eq!(ids, vec!["!y:example.org", "!x:example.org"]);
}

fn set(ids: &[&str]) -> HashSet<String> {
    ids.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn invert_child_map_dedups_parents() {
    let mut children: HashMap<String, HashSet<String>> = HashMap::new();
    children.insert("!spaceA".into(), set(&["!room1", "!room2"]));
    children.insert("!spaceB".into(), set(&["!room2"])); // room2 in two spaces
    let inverted = invert_child_map(&children);
    assert_eq!(inverted.get("!room1"), Some(&vec!["!spaceA".to_string()]));
    // A room with several parents lists them sorted and deduped.
    assert_eq!(
        inverted.get("!room2"),
        Some(&vec!["!spaceA".to_string(), "!spaceB".to_string()])
    );
    assert!(invert_child_map(&HashMap::new()).is_empty());
}

#[test]
fn primary_parent_prefers_declared_joined() {
    let joined = set(&["!spaceA", "!spaceB"]);
    assert_eq!(
        primary_parent(&set(&["!spaceB"]), &["!spaceA".into()], &joined),
        Some("!spaceB".into())
    );
    assert_eq!(
        primary_parent(
            &HashSet::new(),
            &["!spaceA".into(), "!spaceB".into()],
            &joined
        ),
        Some("!spaceA".into())
    );
    assert_eq!(
        primary_parent(&set(&["!notjoined"]), &["!spaceB".into()], &joined),
        Some("!spaceB".into())
    );
    assert_eq!(
        primary_parent(&set(&["!notjoined"]), &["!alsonot".into()], &joined),
        None
    );
    assert_eq!(primary_parent(&HashSet::new(), &[], &joined), None);
}
