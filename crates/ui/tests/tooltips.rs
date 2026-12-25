//! What the toolbar's buttons say when the pointer rests on them. A short word or an
//! icon is all there is room for on the button itself.

use std::sync::Arc;

use review_audit::{AuditReport, AuditSummary, Severity};

mod common;
use common::Harness;

/// What the primary modifier is called here.
const PRIMARY: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};

#[test]
fn each_workspace_button_says_what_it_is_for_and_which_key_it_has() {
    let mut harness = Harness::new();
    harness.pass(Vec::new());
    for (button, purpose, number) in [
        ("3D", "Look at the model itself", 1),
        ("UV", "Look at the texture layout", 2),
        ("Tex", "Look at the texture images", 3),
        ("Opt", "Make the model lighter", 4),
        ("Aud", "Check the model for problems", 5),
    ] {
        let button = harness.text(button).expect("a workspace button");
        harness.hover(button.center());
        assert!(harness.says(purpose), "{purpose}: {:?}", harness.texts);
        let shortcut = format!("Shortcut: {PRIMARY}+{number}");
        assert!(harness.painted(&shortcut), "{shortcut}");
    }
}

#[test]
fn the_audit_button_says_what_its_number_counts() {
    let mut harness = Harness::new();
    harness.pass(Vec::new());
    let aud = harness.text("Aud").expect("the Aud button").center();
    harness.hover(aud);
    assert!(
        harness.painted("Audit"),
        "nothing to count without a report"
    );

    harness.state.aud.report = Some(Arc::new(AuditReport {
        summary: AuditSummary {
            failed: [5, 9, 1],
            worst: Some(Severity::Error),
            ..Default::default()
        },
        ..Default::default()
    }));
    harness.hover(aud);
    assert!(harness.painted("10"));
    assert!(harness.painted("Audit: One error, 9 warnings"));
}
