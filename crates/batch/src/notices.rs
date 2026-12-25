//! What an import, a stack or an export has to say, one line for each thing that is
//! wrong rather than for each object it is wrong with.
//!
//! A warning is about one object, so a character of eighty skinned parts gives the
//! same one eighty times, and whatever else was said is lost above them. It is said
//! once, for the first of them, with how many more it goes for and the names of a
//! few.

use std::mem::discriminant;

use review_import::ImportWarning;
use review_labels::import::explain_import_warning;
use review_labels::opt::{explain_export_note, explain_opt_warning};
use review_localization::tr;
use review_optimize::{ExportNote, OptWarning};

use crate::keys::batch as k;

/// The most names a line gives.
const NAMES: usize = 4;

/// What a warning is about: the object's name, and the reason where the warning
/// carries one, since the same warning for another reason is another thing to say.
/// `None` for one that is about the whole model, which is said as it is.
type About<'a> = Option<(String, &'a str)>;

/// What a file opened without.
pub fn import_warnings(warnings: &[ImportWarning]) -> Vec<String> {
    said(warnings, explain_import_warning, |warning| {
        let (name, reason) = match warning {
            ImportWarning::ClipKeys { clip: name, .. }
            | ImportWarning::ClipRange { clip: name }
            | ImportWarning::BlendShape { shape: name }
            | ImportWarning::BlendWeight { channel: name }
            | ImportWarning::InBetweens { channel: name, .. }
            | ImportWarning::BindMatrix { bone: name }
            | ImportWarning::GltfNotTriangles { mesh: name }
            | ImportWarning::GltfTriangles { mesh: name, .. }
            | ImportWarning::GltfAttribute { attribute: name }
            | ImportWarning::GltfSharedNode { node: name } => (name.clone(), ""),
            ImportWarning::GltfPrimitive { mesh, reason } => (mesh.clone(), reason.as_str()),
            ImportWarning::GltfImage { image } => (image.to_string(), ""),
            _ => return None,
        };
        Some((name, reason))
    })
}

/// A warning in the words of the command line, where the viewer's would send the
/// reader to a control that is not there.
fn explain(warning: &OptWarning) -> String {
    match warning {
        OptWarning::SimplifierStalledOnSeams => tr(k::SIMPLIFIER_STALLED).into_owned(),
        _ => explain_opt_warning(warning),
    }
}

/// What a stack could not do, or did in a way worth knowing.
pub fn opt_warnings(warnings: &[OptWarning]) -> Vec<String> {
    said(warnings, explain, |warning| {
        let (name, reason) = match warning {
            OptWarning::NormalsKeptForBlendShapes { object }
            | OptWarning::ShrinkwrapKeptDeforming { object }
            | OptWarning::HullKeptDeforming { object }
            | OptWarning::HullFlat { object }
            | OptWarning::ShrinkwrapTooFewTriangles { object, .. }
            | OptWarning::ShrinkwrapEmptyField { object, .. }
            | OptWarning::ShrinkwrapEmptyVoxels { object, .. }
            | OptWarning::ShrinkwrapResolutionLowered { object, .. }
            | OptWarning::RemeshKeptDeforming { object }
            | OptWarning::RemeshTooFewTriangles { object, .. }
            | OptWarning::RemeshBudgetAboveInput { object, .. }
            | OptWarning::RemeshEmpty { object }
            | OptWarning::RemeshStubborn { object, .. }
            | OptWarning::RemeshFewQuads { object, .. } => (object, ""),
            OptWarning::NormalsFailed { object, detail }
            | OptWarning::UnwrapFailed { object, detail }
            | OptWarning::UnwrapSeamAttributeMissing {
                object,
                attribute: detail,
            }
            | OptWarning::HullFailed { object, detail }
            | OptWarning::ShrinkwrapVoxelFailed { object, detail }
            | OptWarning::ShrinkwrapFailed { object, detail }
            | OptWarning::RemeshFailed { object, detail } => (object, detail.as_str()),
            _ => return None,
        };
        Some((name.clone(), reason))
    })
}

/// What an export left out, or wrote in another way than the source had it.
pub fn export_notes(notes: &[ExportNote]) -> Vec<String> {
    said(notes, explain_export_note, |note| match note {
        ExportNote::UnplacedClusters { mesh, .. } => Some((mesh.clone(), "")),
        _ => None,
    })
}

/// Each of `warnings` once, for every object it goes for.
fn said<W>(
    warnings: &[W],
    explain: fn(&W) -> String,
    about: for<'a> fn(&'a W) -> About<'a>,
) -> Vec<String> {
    /// One thing to say.
    struct Line<'a, W> {
        first: &'a W,
        reason: &'a str,
        names: Vec<String>,
    }
    let mut lines: Vec<Line<'_, W>> = Vec::new();
    for warning in warnings {
        let about = about(warning);
        let same = about.as_ref().and_then(|(_, reason)| {
            lines.iter_mut().find(|line| {
                discriminant(line.first) == discriminant(warning) && line.reason == *reason
            })
        });
        let (name, reason) = about.unzip();
        match same {
            // The same object again: every LOD level says it of its own copy.
            Some(line) => line
                .names
                .extend(name.filter(|name| !line.names.contains(name))),
            None => lines.push(Line {
                first: warning,
                reason: reason.unwrap_or_default(),
                names: name.into_iter().collect(),
            }),
        }
    }
    lines
        .into_iter()
        .map(|line| {
            let text = explain(line.first);
            let more = line.names.get(1..).unwrap_or_default();
            if more.is_empty() {
                return text;
            }
            k::SameForMore {
                text,
                count: more.len() as f64,
                names: few(more),
            }
            .text()
        })
        .collect()
}

/// `names` in a line: all of them, or the first few and how many more there are.
pub fn few(names: &[String]) -> String {
    if names.len() <= NAMES {
        return names.join(", ");
    }
    // One fewer, so that what is left over is never a single one.
    k::AndOthers {
        names: names[..NAMES - 1].join(", "),
        count: (names.len() - (NAMES - 1)) as f64,
    }
    .text()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skinned(objects: &[&str]) -> Vec<OptWarning> {
        let kept = |object: &&str| OptWarning::RemeshKeptDeforming {
            object: (*object).to_owned(),
        };
        objects.iter().map(kept).collect()
    }

    #[test]
    fn a_warning_about_many_objects_is_said_once_with_a_few_of_their_names() {
        let alone = opt_warnings(&skinned(&["Head"]));
        assert_eq!(alone, [explain_opt_warning(&skinned(&["Head"])[0])]);
        let all = |objects: &[&str]| {
            let mut said = opt_warnings(&skinned(objects));
            assert_eq!(said.len(), 1, "{said:?}");
            said.remove(0).split_off(alone[0].len())
        };
        assert_eq!(all(&["Head", "Arm"]), " The same goes for Arm.");
        assert_eq!(
            all(&["Head", "Arm", "Leg", "Hand", "Foot"]),
            " The same goes for 4 more: Arm, Leg, Hand, Foot."
        );
        assert_eq!(
            all(&["Head", "Arm", "Leg", "Hand", "Foot", "Eye"]),
            " The same goes for 5 more: Arm, Leg, Hand and 2 others."
        );
        assert_eq!(
            all(&["Head", "Arm", "Head", "Arm"]),
            " The same goes for Arm.",
            "once an object, however many levels say it"
        );
    }

    /// There is no "simplifier options" on a command line; there is an option.
    #[test]
    fn a_stalled_simplifier_is_told_of_the_option_that_helps() {
        let said = opt_warnings(&[OptWarning::SimplifierStalledOnSeams]);
        assert_eq!(said.len(), 1);
        assert!(said[0].contains("--simplify-flags"), "{said:?}");
    }

    /// Two objects that failed for two reasons are two things to look at.
    #[test]
    fn another_reason_or_another_warning_is_said_on_its_own() {
        let failed = |object: &str, detail: &str| OptWarning::RemeshFailed {
            object: object.to_owned(),
            detail: detail.to_owned(),
        };
        let mut warnings = vec![
            failed("Head", "no faces"),
            OptWarning::BakeBeforeSimplify,
            failed("Arm", "out of memory"),
            failed("Leg", "no faces"),
            OptWarning::BakeBeforeSimplify,
        ];
        warnings.extend(skinned(&["Hand"]));
        let said = opt_warnings(&warnings);
        assert_eq!(said.len(), 5, "{said:?}");
        assert!(said[0].contains("Head") && said[0].ends_with("The same goes for Leg."));
        assert!(said[2].contains("Arm") && !said[2].contains("same goes"));
    }
}
