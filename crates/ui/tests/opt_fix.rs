//! A finding the Opt workspace can put right: its text names the operation, and
//! the button under it goes to Opt with that operation added and selected.

use review_audit::{ParamValue, RuleId, Status};
use review_optimize::OpKind;
use review_ui::{AuditFocus, StackItem, WorkspaceMode};

mod common;
use common::{Harness, failing};

/// The Inspector on a finding of `rule`, in a window tall enough to show all of
/// it without scrolling.
fn finding(rule: RuleId) -> Harness {
    let mut harness = Harness::new();
    harness.window.y = 1600.0;
    harness.state.aud.report = Some(failing(&[rule]));
    focus(&mut harness, rule);
    harness
}

fn focus(harness: &mut Harness, rule: RuleId) {
    harness.state.mode = WorkspaceMode::Aud;
    harness
        .state
        .select_audit_focus(Some(AuditFocus::Rule(rule)));
    for _ in 0..3 {
        harness.pass(Vec::new());
    }
}

fn name(kind: &OpKind) -> String {
    review_localization::tr(review_labels::opt::op_kind(kind)).into_owned()
}

fn add(kind: &OpKind) -> String {
    format!("Add {} in Opt", name(kind))
}

/// The kind of the one operation in the list, which must be the selected one.
fn only_operation(harness: &Harness) -> &OpKind {
    let opt = &harness.state.opt;
    let [op] = opt.stack.ops.as_slice() else {
        panic!("one operation is in the list: {:?}", opt.stack.ops);
    };
    assert_eq!(opt.selected, Some(StackItem::Op(op.id)));
    &op.kind
}

/// `review3d-cli` and Asset Check print the text where there is no button, so
/// the text alone has to say which operation it is - and a text that sends an
/// artist to Opt has a button that takes them there.
#[test]
fn a_finding_has_a_button_where_its_text_names_an_operation() {
    let kinds = OpKind::ALL.map(|make| make());
    let mut buttons = 0;
    for rule in RuleId::ALL {
        let harness = finding(rule);
        let text = review_labels::audit::rule_fix(rule);
        assert!(harness.painted(&text), "the fix of {rule:?} is on screen");
        let offered: Vec<String> = kinds
            .iter()
            .filter(|kind| harness.painted(&add(kind)))
            .map(name)
            .collect();
        assert_eq!(
            text.contains("Opt workspace"),
            offered.len() == 1,
            "{rule:?} has a button for {offered:?} and says: {text}"
        );
        if let [operation] = offered.as_slice() {
            assert!(text.contains(operation.as_str()), "{rule:?} says: {text}");
            buttons += 1;
        }
    }
    assert_eq!(buttons, 11);
}

#[test]
fn the_button_goes_to_opt_with_the_operation_added_and_selected() {
    let mut harness = finding(RuleId::DegenerateTriangles);
    harness.click_text("Add Filter Triangles in Opt");
    assert_eq!(harness.state.mode, WorkspaceMode::Opt);
    assert_eq!(*only_operation(&harness), OpKind::FilterTriangles);

    // Asked again, the one in the list is what the artist is after.
    harness.state.opt.selected = None;
    focus(&mut harness, RuleId::DegenerateTriangles);
    assert!(!harness.painted("Add Filter Triangles in Opt"));
    harness.click_text("Show Filter Triangles in Opt");
    assert_eq!(harness.state.mode, WorkspaceMode::Opt);
    assert_eq!(*only_operation(&harness), OpKind::FilterTriangles);
}

/// Adding from the finding is adding from Opt's own menu: the view follows.
#[test]
fn an_unwrap_added_from_a_finding_shows_its_uv_view() {
    let mut harness = finding(RuleId::UvStretch);
    harness.click_text("Add Unwrap UVs in Opt");
    assert!(matches!(only_operation(&harness), OpKind::Unwrap(_)));
    assert_eq!(harness.state.opt.layout, review_ui::OptLayout::Uv);
}

/// The collider check finds collision meshes by the profile's names and holds
/// them to its limit, so a hull made for other names or another limit would
/// leave the finding where it was.
#[test]
fn a_hull_is_made_for_the_colliders_and_the_limit_that_were_checked() {
    let mut harness = finding(RuleId::ColliderVertices);
    harness.state.aud.edit_profile(|profile| {
        let config = profile.rules.get_mut(&RuleId::ColliderVertices).unwrap();
        config.params.insert(
            "colliders".into(),
            ParamValue::Patterns(vec!["col_*".into()]),
        );
        config.params.insert("max".into(), ParamValue::Number(16.0));
    });
    harness.pass(Vec::new());
    harness.click_text("Add Convex Hull in Opt");
    let OpKind::ConvexHull(hull) = only_operation(&harness) else {
        panic!("a convex hull was added");
    };
    assert_eq!(hull.objects, ["col_*"]);
    assert_eq!(hull.max_vertices, 16);
}

#[test]
fn a_check_that_passed_offers_nothing() {
    let mut harness = finding(RuleId::DegenerateTriangles);
    let mut report = (**harness.state.aud.report.as_ref().unwrap()).clone();
    report.results[0].status = Status::Pass;
    harness.state.aud.report = Some(std::sync::Arc::new(report));
    harness.pass(Vec::new());
    assert!(!harness.says("in Opt"));
}
