//! UI state for the Aud workspace: the audit profile the user edits, the last
//! report `app` handed over, and how the Issues list and the viewport present
//! it.
//!
//! Ownership follows Opt's convention. `UiState` holds the profile, the chrome
//! edits it in place, and bumping [`AudUiState::profile_revision`] is what tells
//! `app` to re-run the audit and what the undo snapshot compares. Only the
//! actions that reach outside the app — the file dialogs behind profile and
//! report IO — travel as [`AuditIntent`]s.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use review_audit::{
    AuditProfile, AuditReport, Category, DiagnosticView, Engine, RuleConfig, RuleId,
};

use crate::state::SavedFile;

/// What the audit is focused on: the Issues-list row the user picked, and so
/// what the viewport highlights and the Inspector explains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditFocus {
    /// A whole check: every object that fails it.
    Rule(RuleId),
    /// One object's share of a check.
    Offender(RuleId, usize),
    /// Every finding of one object (the By object grouping's object rows).
    Object(usize),
}

impl AuditFocus {
    /// The rule in focus, if the focus is on one.
    pub fn rule(self) -> Option<RuleId> {
        match self {
            AuditFocus::Rule(rule) | AuditFocus::Offender(rule, _) => Some(rule),
            AuditFocus::Object(_) => None,
        }
    }

    /// The object in focus, if the focus is narrowed to one.
    pub fn node(self) -> Option<usize> {
        match self {
            AuditFocus::Offender(_, node) | AuditFocus::Object(node) => Some(node),
            AuditFocus::Rule(_) => None,
        }
    }
}

/// How the Issues list is grouped.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AudGrouping {
    /// Category → check → the objects that fail it.
    #[default]
    ByCheck,
    /// Object → its findings, with scene-wide findings in their own group.
    ByObject,
}

/// One collapsible group of the Issues list, remembered across frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum IssueGroup {
    Category(Category),
    Rule(RuleId),
    /// An object in the By object grouping; `None` is the scene-wide group.
    Object(Option<usize>),
}

/// Everything the Aud workspace keeps in the UI.
#[derive(Debug, Clone)]
pub struct AudUiState {
    /// The active profile. Behind an `Arc` so `app` can hand it to the audit
    /// worker and the undo snapshot can hold it without cloning.
    pub profile: Arc<AuditProfile>,
    /// Bumped on every edit of `profile`; `app` re-runs the audit when it moves
    /// and the undo snapshot compares it.
    pub profile_revision: u64,
    /// The file the profile was last saved to or loaded from.
    pub saved: Option<SavedFile<AuditProfile>>,
    /// The engine picked for a profile with changes of the user's own, while the
    /// box asking what should become of them is up.
    pub engine_question: Option<Engine>,
    /// The newest completed report for the model on screen, from `app`.
    pub report: Option<Arc<AuditReport>>,
    /// A run is in flight.
    pub running: bool,
    /// What the Issues list has selected, and the viewport highlights.
    pub focus: Option<AuditFocus>,
    /// Whether the Inspector is showing the profile editor (the Issues tab's
    /// Profile row) rather than the focus.
    pub profile_open: bool,
    /// The diagnostic view painting the model, shared with Opt (which has no
    /// Issues view; `UiState::diagnostic_view` reads it per workspace). `None`
    /// while a material tile paints it instead: the two groups are one choice.
    /// Selecting a finding sets it to that finding's related view.
    pub view: Option<DiagnosticView>,
    pub grouping: AudGrouping,
    /// Whether checks that passed (or did not run) are listed too.
    pub show_passed: bool,
    /// Groups the user has flipped from their default: categories and objects
    /// start open, a check's list of objects starts closed.
    pub toggled: BTreeSet<IssueGroup>,
}

impl Default for AudUiState {
    fn default() -> Self {
        Self {
            profile: Arc::new(AuditProfile::default()),
            profile_revision: 0,
            saved: None,
            engine_question: None,
            report: None,
            running: false,
            focus: None,
            profile_open: false,
            view: None,
            grouping: AudGrouping::default(),
            show_passed: false,
            toggled: BTreeSet::new(),
        }
    }
}

impl AudUiState {
    /// The file that holds the profile as it stands.
    pub fn profile_file(&self) -> Option<&Path> {
        self.saved.as_ref()?.holding(&self.profile)
    }

    /// Edit the profile through `edit` and bump the revision. Every profile edit
    /// goes through here so no caller can forget the bump.
    pub fn edit_profile(&mut self, edit: impl FnOnce(&mut AuditProfile)) {
        edit(Arc::make_mut(&mut self.profile));
        self.profile_revision = self.profile_revision.saturating_add(1);
    }

    /// Name the profile, as saving it to a file does. Not an edit: the name
    /// changes no finding, so it neither re-runs the audit nor takes an undo
    /// step.
    pub fn rename_profile(&mut self, name: String) {
        Arc::make_mut(&mut self.profile).name = name;
    }

    /// Replace the profile wholesale (a loaded file, a built-in, an undo).
    pub fn set_profile(&mut self, profile: Arc<AuditProfile>) {
        self.profile = profile;
        self.profile_revision = self.profile_revision.saturating_add(1);
    }

    /// Aim the profile at another engine. A profile nobody has changed becomes
    /// that engine's built-in one; for one with changes the answer is the user's
    /// ([`Self::engine_question`]). Moving `base` alone would name the engine
    /// while still checking against the other one's values.
    pub fn pick_engine(&mut self, engine: Engine) {
        if engine == self.profile.base {
            return;
        }
        if self.profile.is_builtin() {
            self.load_builtin(engine);
        } else {
            self.engine_question = Some(engine);
        }
    }

    /// Put every setting at `engine`'s built-in value, whatever has been changed.
    /// The profile keeps its name.
    pub fn load_builtin(&mut self, engine: Engine) {
        self.edit_profile(|profile| {
            let name = std::mem::take(&mut profile.name);
            *profile = AuditProfile {
                name,
                ..AuditProfile::builtin(engine)
            };
        });
    }

    /// Aim the profile at `engine` and keep what the user changed: a setting
    /// still at the old engine's value takes the new one's, any other stays.
    pub fn load_builtin_around_changes(&mut self, engine: Engine) {
        self.edit_profile(|profile| {
            let old = AuditProfile::builtin(profile.base);
            for (rule, new) in AuditProfile::builtin(engine).rules {
                let config = profile.rules.entry(rule).or_insert_with(|| new.clone());
                if let Some(old) = old.rules.get(&rule) {
                    follow_builtin(config, old, new);
                }
            }
            profile.base = engine;
        });
    }

    /// Drop everything that describes the outgoing model: its report, the focus
    /// into it, and the groups folded under its objects. The profile and the
    /// list's presentation stay — a category or a check folded away is a choice
    /// about the list, and means the same over any model.
    ///
    /// An object group is keyed on a node index, which on the incoming model
    /// names some other object, so keeping its fold would start that object the
    /// wrong way round. The scene-wide group (`Object(None)`) names no node and
    /// stays with the rest.
    pub fn reset_for_new_model(&mut self) {
        self.report = None;
        self.running = false;
        self.focus = None;
        self.view = None;
        self.toggled
            .retain(|group| !matches!(group, IssueGroup::Object(Some(_))));
    }

    /// Whether the active adapter can draw `view` (invariant 4): the overdraw
    /// views need a blendable half-float target; the rest need nothing special.
    pub fn view_supported(
        &self,
        view: DiagnosticView,
        capabilities: &crate::state::Capabilities,
    ) -> bool {
        match view {
            DiagnosticView::Overdraw | DiagnosticView::QuadOverdraw => capabilities.overdraw,
            DiagnosticView::Issues
            | DiagnosticView::TexelDensity
            | DiagnosticView::TriangleDensity
            | DiagnosticView::UvStretch => true,
        }
    }

    /// Whether the viewport is split into the model and its UV layout: a UV
    /// finding is focused in the Issues view.
    pub fn split(&self) -> bool {
        self.view == Some(DiagnosticView::Issues)
            && self
                .focus
                .and_then(AuditFocus::rule)
                .is_some_and(RuleId::is_uv)
    }

    /// Whether a group is open.
    pub fn is_open(&self, group: IssueGroup) -> bool {
        let open_by_default = !matches!(group, IssueGroup::Rule(_));
        open_by_default != self.toggled.contains(&group)
    }

    pub fn toggle(&mut self, group: IssueGroup) {
        if !self.toggled.remove(&group) {
            self.toggled.insert(group);
        }
    }
}

/// Move each of a rule's settings from `old`, the built-in it came from, to
/// `new`, leaving the ones that are not at `old` any more. The note is always the
/// user's own.
fn follow_builtin(config: &mut RuleConfig, old: &RuleConfig, new: RuleConfig) {
    let RuleConfig {
        enabled,
        severity,
        params,
        note: _,
    } = new;
    if config.enabled == old.enabled {
        config.enabled = enabled;
    }
    if config.severity == old.severity {
        config.severity = severity;
    }
    for (key, value) in params {
        if config.params.get(&key) == old.params.get(&key) {
            config.params.insert(key, value);
        }
    }
}

/// An Aud action `app` must carry out: the file dialogs behind the profile and
/// the report. Everything else is a plain [`AudUiState`] field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditIntent {
    SaveProfile,
    LoadProfile,
    /// Put the `review3d-cli` command that checks this model against this profile
    /// on the clipboard, saving the profile first if it needs a file and no file
    /// holds it as it stands.
    CopyCommand,
    SaveReport,
    /// The chrome put the summary on the clipboard; `app` says so.
    SummaryCopied,
}

#[cfg(test)]
mod tests {
    use super::*;
    use review_audit::{ParamValue, Severity};

    /// A fold on an object is a fold on a node index, which the next model
    /// gives to something else; folds on categories and checks carry over.
    #[test]
    fn a_new_model_keeps_the_list_folds_but_not_the_object_ones() {
        let mut aud = AudUiState::default();
        let category = IssueGroup::Category(Category::ALL[0]);
        let rule = IssueGroup::Rule(RuleId::NonManifoldEdges);
        let object = IssueGroup::Object(Some(3));
        let scene_wide = IssueGroup::Object(None);
        for group in [category, rule, object, scene_wide] {
            aud.toggle(group);
        }
        assert!(!aud.is_open(object));

        aud.reset_for_new_model();
        assert!(aud.is_open(object), "object 3 starts open on the new model");
        assert!(!aud.is_open(category));
        assert!(aud.is_open(rule), "a check's list stays opened");
        assert!(!aud.is_open(scene_wide));
    }

    /// Keeping the changes keeps those and nothing else: what the user never
    /// touched is the new engine's, down to a check the old engine leaves off.
    #[test]
    fn keeping_changes_moves_every_other_setting_to_the_new_engine() {
        let mut aud = AudUiState::default();
        aud.set_profile(Arc::new(AuditProfile::builtin(Engine::Generic)));
        aud.rename_profile("Studio".into());
        aud.edit_profile(|profile| {
            let budget = profile.rules.get_mut(&RuleId::TriangleBudget).unwrap();
            budget
                .params
                .insert("max_per_object".into(), ParamValue::Number(500.0));
            let ngons = profile.rules.get_mut(&RuleId::Ngons).unwrap();
            ngons.severity = Severity::Error;
            ngons.note = Some("No n-gons on props".into());
        });

        aud.load_builtin_around_changes(Engine::Unreal);

        let mut expected = AuditProfile::builtin(Engine::Unreal);
        expected.name = "Studio".into();
        let budget = expected.rules.get_mut(&RuleId::TriangleBudget).unwrap();
        budget
            .params
            .insert("max_per_object".into(), ParamValue::Number(500.0));
        let ngons = expected.rules.get_mut(&RuleId::Ngons).unwrap();
        ngons.severity = Severity::Error;
        ngons.note = Some("No n-gons on props".into());
        assert_eq!(*aud.profile, expected);
        assert!(
            !AuditProfile::builtin(Engine::Generic).rules[&RuleId::Unit].enabled
                && aud.profile.rules[&RuleId::Unit].enabled,
            "the scene unit is checked for Unreal, though Generic leaves it off"
        );
    }
}
