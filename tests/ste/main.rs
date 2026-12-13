// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The prose gate: filler, Latin abbreviations and British spelling. `docs/ste/STYLE.md` holds the rules
//! and `docs/ste/terms.md` the term list. One test per tier; a tier only reports until [`scan::Tier::enforced`] is on.

mod scan;

use scan::Tier;

fn report(tier: Tier) -> usize {
    let grouped = tier.findings();
    let total: usize = grouped.iter().map(|(_, findings)| findings.len()).sum();
    println!(
        "\nSTE tier \"{}\": {total} findings in {} files{}",
        tier.name(),
        grouped.len(),
        if tier.enforced() {
            " (enforced)"
        } else {
            " (report only)"
        }
    );
    let cap = per_file_cap();
    for (path, findings) in &grouped {
        println!("  {path} ({} findings)", findings.len());
        for finding in findings.iter().take(cap) {
            println!(
                "    {}:{} rule {} - {}\n      {}",
                path,
                finding.line,
                finding.rule,
                finding.what,
                truncate(&finding.quote)
            );
        }
        if findings.len() > cap {
            println!("    ... {} more in this file", findings.len() - cap);
        }
    }
    total
}

// Findings printed per file. Raise `STE_MAX` to see every finding while working through a tier.
fn per_file_cap() -> usize {
    std::env::var("STE_MAX")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(6)
}

fn truncate(text: &str) -> String {
    const LIMIT: usize = 110;
    if text.chars().count() <= LIMIT {
        return text.to_owned();
    }
    let head: String = text.chars().take(LIMIT).collect();
    format!("{head}...")
}

// Fails only for an enforced tier; a tier in progress doesn't keep the build red.
fn assert_tier(tier: Tier) {
    let total = report(tier);
    assert!(
        !(tier.enforced() && total > 0),
        "STE tier \"{}\" is enforced and has {total} findings",
        tier.name()
    );
}

#[test]
fn user_strings_obey_rules() {
    assert_tier(Tier::Strings);
}

#[test]
fn app_metadata_obeys_rules() {
    assert_tier(Tier::Metadata);
}

// The help pages. `just help-apply` runs this after it writes them.
#[test]
fn the_help_obeys_the_rules() {
    assert_tier(Tier::Help);
}

#[test]
fn documents_obey_rules() {
    assert_tier(Tier::Docs);
}

#[test]
fn gate_reports_total() {
    let total: usize = Tier::ALL.into_iter().map(report).sum();
    println!("\nSTE total: {total} findings");
    // No assertion; the per-tier tests own the failure.
}
