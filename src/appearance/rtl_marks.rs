//! A mark on the left side of a row needs a mirrored twin for right-to-left text.

// Skips rules inside a block such as `@keyframes`, whose selectors are percentages.
fn rules(css: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for block in css.split('}') {
        let Some((head, body)) = block.split_once('{') else {
            continue;
        };
        let head = head.rsplit("*/").next().unwrap_or(head).trim();
        if head.starts_with('@') || head.ends_with('%') || head.contains('{') {
            continue;
        }
        found.push((head.to_owned(), body.to_owned()));
    }
    found
}

fn left_mark(body: &str) -> bool {
    [
        "border-left:",
        "inset 3px 0 0",
        "inset 2px 0 0",
        "margin-left: calc(-",
        "margin-left: -",
        "border-top-left-radius",
    ]
    .iter()
    .any(|mark| body.contains(mark))
        || uneven_padding(body)
}

// The content edge: a wider left side. A difference of a few pixels shows no misalignment.
fn uneven_padding(body: &str) -> bool {
    let Some(value) = body
        .split("padding:")
        .nth(1)
        .and_then(|v| v.split(';').next())
    else {
        return false;
    };
    let sides: Vec<f64> = value
        .split("px")
        .filter_map(|part| part.rsplit(['(', ' ']).next()?.parse().ok())
        .collect();
    matches!(sides[..], [_, right, _, left] if left - right > 4.0)
}

#[test]
fn left_mark_has_rtl_twin() {
    for (name, css) in [
        ("log.css", include_str!("../style/log.css")),
        ("list.css", include_str!("../style/list.css")),
        ("roster.css", include_str!("../style/roster.css")),
        ("composer.css", include_str!("../style/composer.css")),
        ("about.css", include_str!("../style/about.css")),
        ("breve.css", include_str!("../skins/breve.css")),
    ] {
        let all = rules(css);
        let twins: Vec<String> = all
            .iter()
            .flat_map(|(head, _)| head.split(','))
            .map(|selector| selector.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|selector| selector.ends_with(":dir(rtl)"))
            .collect();
        for (head, body) in &all {
            if !left_mark(body) || head.contains(":dir(") {
                continue;
            }
            for selector in head.split(',') {
                let selector = selector.split_whitespace().collect::<Vec<_>>().join(" ");
                let twin = format!("{selector}:dir(rtl)");
                assert!(twins.contains(&twin), "{name}: {selector} has no {twin}");
            }
        }
    }
}
