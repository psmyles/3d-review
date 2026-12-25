//! Posing a subject on one frame of one of its clips, with the skeleton and the
//! animation curves over it: what the viewer's transport, its curve toggle and
//! an Outliner selection draw, for looking at them without a window.

use std::path::PathBuf;
use std::sync::Arc;

use review_batch::load::Loaded;
use review_batch::render::{Clip, Drawing, Event};
use review_model::{
    AnimContext, AttachedAnimation, Bounds, ClipId, Clips, DeformPose, ModelData, NodeKind,
    NodePath, Pose, anim,
};

use crate::keys::snapshot as k;
use crate::subjects::Subject;

/// A subject's model in the pose it is drawn in, and what the overlays draw over it.
#[derive(Clone, Default)]
pub struct Posed {
    /// `None` for a static model, whose buffers are drawn as they are.
    pub deform: Option<DeformPose>,
    /// The clip's whole motion - what the viewer frames on while a clip is
    /// selected, so the views do too.
    pub envelope: Option<Bounds>,
    /// The clip's motion paths; empty without `--curves`.
    pub paths: Vec<NodePath>,
    /// Which of `paths` the selection leaves showing, by the viewer's own rule.
    pub shown: Vec<u32>,
    /// The `--select` names, split as an Outliner click would split them.
    pub selected_bones: Vec<u32>,
    pub selected_nodes: Vec<u32>,
}

/// Put `subject` in the pose `drawing` asks for, sample its curves, and find what is
/// selected. Its hidden nodes take their curves with them, as they do in the viewer.
/// With no clip it rests as the viewer opens it.
pub fn pose(
    subject: &Subject,
    attached: &[(PathBuf, Loaded)],
    drawing: &Drawing,
    say: &dyn Fn(Event),
) -> Result<Posed, String> {
    let model = &*subject.model;
    let (selected_bones, selected_nodes) = selected(model, &drawing.select)?;
    let rest = Posed {
        selected_bones,
        selected_nodes,
        ..Posed::default()
    };
    let Some(clip) = drawing.clip else {
        return Ok(Posed {
            deform: anim::rest_deform(model),
            ..rest
        });
    };
    let attached = attach(subject, attached, say);
    let clips = Clips::new(model, &attached);
    let Some(animation) = nth_clip(clips, clip.index).and_then(|id| clips.get(id)) else {
        let total: usize = (0..=attached.len())
            .map(|file| clips.of_file(file).len())
            .sum();
        return Err(k::NoSuchClip {
            clip: clip.index.to_string(),
            count: total as f64,
        }
        .text());
    };
    let ctx = AnimContext::new(model);
    let last = animation.frame_count().saturating_sub(1);
    let Clip { index, frame } = clip;
    let frame = frame.min(last);
    let mut pose = Pose::new(model);
    anim::evaluate_pose(
        model,
        &ctx,
        Some(animation),
        animation.frame_time(frame),
        &mut pose,
    );
    let mut deform = DeformPose::default();
    anim::build_palette(model, &ctx, &pose, &mut deform);
    say(Event::Say(
        k::Posed {
            clip: index.to_string(),
            name: animation.name.clone(),
            frame: frame.to_string(),
            last: last.to_string(),
        }
        .text(),
    ));

    let paths = match drawing.curves {
        Some(_) => anim::clip_paths(model, &ctx, animation),
        None => Vec::new(),
    };
    let shown = anim::selected_paths(
        model,
        &paths,
        &rest.selected_bones,
        &rest.selected_nodes,
        &subject.hidden,
    );
    if drawing.curves.is_some() {
        say(Event::Say(
            k::Curves {
                shown: shown.len() as f64,
                count: paths.len() as f64,
            }
            .text(),
        ));
    }
    Ok(Posed {
        deform: Some(deform),
        envelope: anim::clip_bounds(model, &ctx, animation),
        paths,
        shown,
        ..rest
    })
}

/// The bones and the other nodes that `names` are, sorted. The viewer never holds both
/// at once - a click on either kind clears the other - so a mixed list keeps the bones.
fn selected(model: &ModelData, names: &[String]) -> Result<(Vec<u32>, Vec<u32>), String> {
    let mut bones = Vec::new();
    let mut nodes = Vec::new();
    for (index, node) in model.nodes.iter().enumerate() {
        if names.contains(&node.name) {
            match node.kind {
                NodeKind::Bone => bones.push(index as u32),
                _ => nodes.push(index as u32),
            }
        }
    }
    let there = |name: &&String| model.nodes.iter().any(|node| node.name == **name);
    if let Some(missing) = names.iter().find(|name| !there(name)) {
        return Err(k::no_such_part(missing.clone()));
    }
    if !bones.is_empty() {
        nodes.clear();
    }
    Ok((bones, nodes))
}

/// `files` attached to `subject`'s model, as the viewer's File > Add Animations attaches
/// them - every one of them, whether or not it binds, so `--clip` numbers the same clips
/// whatever the subject.
fn attach(
    subject: &Subject,
    files: &[(PathBuf, Loaded)],
    say: &dyn Fn(Event),
) -> Vec<Arc<AttachedAnimation>> {
    files
        .iter()
        .map(|(path, source)| {
            let name = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default();
            let attached = AttachedAnimation::new(&subject.model, source.model.clone(), name);
            let bones = &attached.report.bones;
            let file = path.display().to_string();
            say(Event::Say(
                k::Attached {
                    file: file.clone(),
                    clips: attached.clips.len() as f64,
                    animated: bones.animated as f64,
                    bones: bones.total as f64,
                }
                .text(),
            ));
            if attached.report.has_warnings() {
                say(Event::Warn(
                    k::AttachMismatch {
                        file,
                        model: subject.label.clone(),
                    }
                    .text(),
                ));
            }
            Arc::new(attached)
        })
        .collect()
}

/// Clip `index` of every clip on offer, counting the model's own first and then
/// each attached file's in order — the Animations tab's order.
fn nth_clip(clips: Clips<'_>, index: usize) -> Option<ClipId> {
    let mut remaining = index;
    for file in 0..=clips.attached.len() {
        let count = clips.of_file(file).len();
        if remaining < count {
            return Some(ClipId {
                file,
                clip: remaining,
            });
        }
        remaining -= count;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use review_model::demo_skinned_cube_model;

    /// Without `--clip` a skinned subject stands as the viewer opens it, which is not
    /// how its buffers hold it.
    #[test]
    fn a_subject_with_no_clip_is_drawn_at_rest() {
        let subject = Subject::of(demo_skinned_cube_model());
        let posed = pose(&subject, &[], &Drawing::default(), &|_| {}).expect("posed");
        let deform = posed.deform.expect("a pose");
        // The palette ends with what the skin moves by.
        let skin = deform
            .palette
            .last()
            .expect("a skinned model has a palette");
        assert_eq!(skin.w_axis.truncate(), Vec3::X * 10.0);
    }

    /// `--select` marks a part with or without a clip, and one that is not there is
    /// said rather than left out of the picture.
    #[test]
    fn what_is_selected_is_found_by_name() {
        let model = demo_skinned_cube_model();
        let bone = model
            .nodes
            .iter()
            .position(|node| node.kind == NodeKind::Bone)
            .expect("a bone");
        let subject = Subject::of(model.clone());
        let select = |name: &str| {
            let drawing = Drawing {
                select: vec![name.to_owned()],
                ..Drawing::default()
            };
            pose(&subject, &[], &drawing, &|_| {})
        };
        let posed = select(&model.nodes[bone].name).expect("posed");
        assert_eq!(posed.selected_bones, [bone as u32]);
        assert!(select("no such bone").is_err());
    }
}
