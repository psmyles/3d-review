//! The manual's page of checks names every check there is, as the catalog and so
//! the screen names it.

use review_audit::RuleId;

const PAGE: &str = include_str!("../../../docs/book/src/en/aud/checks.md");

#[test]
fn the_manual_lists_every_check() {
    // A name may be broken over two lines.
    let page = PAGE.split_whitespace().collect::<Vec<_>>().join(" ");
    let missing: Vec<&str> = RuleId::ALL
        .iter()
        .map(|rule| rule.rule().title.as_str())
        .filter(|title| !page.contains(&format!("**{title}**")))
        .collect();
    assert!(
        missing.is_empty(),
        "docs/book/src/en/aud/checks.md does not mention: {missing:?}"
    );
}
