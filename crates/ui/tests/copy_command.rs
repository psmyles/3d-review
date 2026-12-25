//! Copy review3d-cli command, in the Opt list and the audit's profile: off until
//! there is something to run, and named for the file it asks for first.

use std::path::PathBuf;
use std::sync::Arc;

use review_optimize::OpKind;
use review_ui::{AuditIntent, OptIntent, SavedFile, WorkspaceMode};

mod common;
use common::Harness;

const COPY: &str = "Copy review3d-cli command";
const SAVE_AND_COPY: &str = "Copy review3d-cli command...";

/// The interface with a model open, in `mode`.
fn open(mode: WorkspaceMode) -> Harness {
    let mut harness = Harness::new();
    harness.model = review_model::demo_cube_model();
    harness.state.bounds = harness.model.bounds;
    harness.state.mode = mode;
    settle(&mut harness);
    harness
}

fn settle(harness: &mut Harness) {
    for _ in 0..3 {
        harness.pass(Vec::new());
    }
}

#[test]
fn the_list_can_be_copied_as_a_command() {
    let mut harness = open(WorkspaceMode::Opt);
    let asked = |harness: &mut Harness, label: &str| {
        harness.outputs.clear();
        harness.click_text(label);
        let mut outputs = harness.outputs.iter();
        outputs.any(|output| output.opt == Some(OptIntent::CopyCommand))
    };
    assert!(!asked(&mut harness, COPY), "nothing to run");

    harness.state.opt.edit_stack(|stack| {
        stack.push_op(OpKind::VertexFetch);
    });
    settle(&mut harness);
    assert!(asked(&mut harness, SAVE_AND_COPY), "no file holds the list");

    let stack = Arc::clone(&harness.state.opt.stack);
    harness.state.opt.saved = Some(SavedFile::new(PathBuf::from("a.json"), stack));
    settle(&mut harness);
    assert!(!harness.painted(SAVE_AND_COPY));
    assert!(asked(&mut harness, COPY));

    harness.state.bounds = None;
    settle(&mut harness);
    assert!(!asked(&mut harness, COPY), "no model to run it on");
}

#[test]
fn the_profile_can_be_copied_as_a_command() {
    let mut harness = open(WorkspaceMode::Aud);
    harness.state.aud.profile_open = true;
    settle(&mut harness);
    let asked = |harness: &mut Harness, label: &str| {
        harness.outputs.clear();
        harness.click_text(label);
        let mut outputs = harness.outputs.iter();
        outputs.any(|output| output.audit == Some(AuditIntent::CopyCommand))
    };
    assert!(asked(&mut harness, COPY), "a built-in profile has a name");

    harness.state.aud.edit_profile(|profile| {
        let rule = profile.rules.values_mut().next().expect("it has rules");
        rule.enabled = !rule.enabled;
    });
    settle(&mut harness);
    assert!(
        asked(&mut harness, SAVE_AND_COPY),
        "no file holds the change"
    );

    let profile = Arc::clone(&harness.state.aud.profile);
    harness.state.aud.saved = Some(SavedFile::new(PathBuf::from("a.json"), profile));
    settle(&mut harness);
    assert!(asked(&mut harness, COPY));
}
