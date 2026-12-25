//! Picking a target engine in the profile editor, through the real picker and the
//! box it raises. The editor names the engine at the top of the profile, so the
//! values under it have to be that engine's.

use egui::Key;
use review_audit::{AuditProfile, Engine, RuleId, Severity};
use review_ui::{UiState, WorkspaceMode};

mod common;
use common::Harness;

const QUESTION: &str = "Switch to Unreal?";

/// The profile editor, open on the Generic profile.
fn editor() -> Harness {
    let mut harness = Harness::new();
    harness.state.mode = WorkspaceMode::Aud;
    harness.state.aud.profile_open = true;
    assert_eq!(harness.state.aud.profile.base, Engine::Generic);
    harness.pass(Vec::new());
    harness.pass(Vec::new());
    harness
}

/// The editor on a Generic profile with one change of the user's: n-gons are an
/// error.
fn changed_editor() -> Harness {
    let mut harness = editor();
    harness.state.aud.edit_profile(|profile| {
        profile.name = "Studio".into();
        profile.rules.get_mut(&RuleId::Ngons).unwrap().severity = Severity::Error;
    });
    harness.pass(Vec::new());
    harness
}

fn pick(harness: &mut Harness, engine: &str) {
    harness.click_text("Generic");
    harness.click_text(engine);
}

fn named(engine: Engine, name: &str) -> AuditProfile {
    AuditProfile {
        name: name.into(),
        ..AuditProfile::builtin(engine)
    }
}

#[test]
fn an_unchanged_profile_takes_the_values_of_the_engine_picked() {
    let mut harness = editor();
    pick(&mut harness, "Unreal");
    assert_eq!(
        *harness.state.aud.profile,
        AuditProfile::builtin(Engine::Unreal)
    );
    assert!(!harness.painted(QUESTION), "there is nothing to ask about");
}

#[test]
fn a_changed_profile_is_left_alone_until_the_question_is_answered() {
    let mut harness = changed_editor();
    let before = harness.state.aud.profile.clone();
    pick(&mut harness, "Unreal");
    assert!(harness.painted(QUESTION));
    assert_eq!(harness.state.aud.profile, before);

    harness.click_text("Keep my changes");
    let mut kept = named(Engine::Unreal, "Studio");
    kept.rules.get_mut(&RuleId::Ngons).unwrap().severity = Severity::Error;
    assert_eq!(*harness.state.aud.profile, kept);
    assert!(!harness.painted(QUESTION));
}

#[test]
fn replacing_the_changes_leaves_the_engines_own_values() {
    let mut harness = changed_editor();
    pick(&mut harness, "Unreal");
    harness.click_text("Replace my changes");
    assert_eq!(*harness.state.aud.profile, named(Engine::Unreal, "Studio"));
    assert!(!harness.painted(QUESTION));
}

/// A profile already at the built-in values has nothing to put back, so the
/// button neither checks the model again nor takes an undo step.
#[test]
fn reset_puts_changes_back_and_is_no_edit_without_any() {
    let mut harness = editor();
    let revision = harness.state.aud.profile_revision;
    harness.click_text("Reset to Generic");
    assert_eq!(harness.state.aud.profile_revision, revision);

    let mut harness = changed_editor();
    harness.click_text("Reset to Generic");
    assert_eq!(*harness.state.aud.profile, named(Engine::Generic, "Studio"));
}

#[test]
fn cancel_and_escape_change_nothing() {
    let answers: [fn(&mut Harness); 2] = [
        |harness| harness.click_text("Cancel"),
        |harness| harness.press(Key::Escape),
    ];
    for answer in answers {
        let mut harness = changed_editor();
        let UiState { aud, .. } = &harness.state;
        let (before, revision) = (aud.profile.clone(), aud.profile_revision);
        pick(&mut harness, "Unreal");
        assert!(harness.painted(QUESTION));
        answer(&mut harness);
        assert!(!harness.painted(QUESTION));
        assert_eq!(harness.state.aud.profile, before);
        assert_eq!(harness.state.aud.profile_revision, revision);
    }
}
