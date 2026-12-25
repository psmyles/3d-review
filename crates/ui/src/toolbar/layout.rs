//! Where the toolbar's groups go: which ones a workspace has, how wide each is,
//! and which fold into one button when the window has no room for them all.
//!
//! The five workspace buttons are what has to be in reach at any width, and they
//! sit at one place in every workspace, so clicking one never moves the next from
//! under the pointer. That place is settled first ([`modes_left`]); the tools
//! either side of it then fold until they fit what is left ([`fold`]).

use super::{FoldedFace, diagnostic_views, folded_face, texture_channels};
use crate::state::{UiState, WorkspaceMode};
use crate::theme::size;
use crate::widgets::{group_width, icon_group_width};

/// A run of tools in one box on the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Group {
    Menu,
    Wireframe,
    Shading,
    Material,
    /// The normals and the UV seams.
    Geometry,
    /// Aud's and Opt's diagnostic views.
    Views,
    UvShading,
    TextureChannels,
    Tool,
    SidePanels,
    Projection,
    /// The bounding box, pivot, axis gizmo and grid, with the skeleton and the
    /// colliders of a model that has them.
    Display,
    UvSet,
    Help,
}

/// The groups that fold when there is no room for them all, the first to go
/// first. The groups of one tile have nothing to fold, and what decides how the
/// surface is painted stays on the bar the longest.
const FOLD_ORDER: [Group; 5] = [
    Group::Display,
    Group::Geometry,
    Group::Material,
    Group::Shading,
    Group::Views,
];

/// How much wider than its room a cluster may measure before it folds. A cluster
/// often fits its room exactly, since the workspace buttons are placed against
/// it, and the window's width is not a whole number of points on every display.
const ROUNDING: f32 = 0.5;

impl Group {
    /// How wide the group is in `mode` with all its tiles side by side.
    pub(super) fn width(self, mode: WorkspaceMode, state: &UiState) -> f32 {
        icon_group_width(match self {
            Group::Menu
            | Group::Wireframe
            | Group::Tool
            | Group::SidePanels
            | Group::Projection
            | Group::Help => 1,
            Group::Shading => 4,
            Group::Material => 4 + usize::from(state.has_skin),
            Group::Geometry | Group::UvShading => 3,
            Group::Views => diagnostic_views(mode).count(),
            Group::Display => 4 + usize::from(state.has_bones) + usize::from(state.has_colliders),
            Group::TextureChannels => {
                return group_width(
                    texture_channels(state).count(),
                    size::TEXTURE_CHANNEL_SEGMENT_WIDTH,
                );
            }
            Group::UvSet => return size::TOOLBAR_UV_DROPDOWN_WIDTH,
        })
    }
}

/// A group's place on the bar, with the button standing in for its tiles while
/// it is folded.
pub(super) struct Slot {
    pub(super) group: Group,
    pub(super) folded: Option<FoldedFace>,
}

impl Slot {
    fn width(&self, mode: WorkspaceMode, state: &UiState) -> f32 {
        if self.folded.is_some() {
            icon_group_width(1)
        } else {
            self.group.width(mode, state)
        }
    }
}

/// The bar for one frame. The clusters run from their end of the bar inwards, and
/// the workspace buttons' left edge is measured from the row's.
pub(super) struct Layout {
    pub(super) left: Vec<Slot>,
    pub(super) modes_left: f32,
    pub(super) right: Vec<Slot>,
}

/// Lay the bar out for the workspace on screen in a row `row_width` wide.
pub(super) fn arrange(state: &UiState, row_width: f32) -> Layout {
    let modes_left = modes_left(state, row_width);
    let spacing = size::TOOLBAR_GROUP_SPACING;
    let [left, right] = clusters(state.mode, state);
    Layout {
        left: fold(left, modes_left - spacing, state.mode, state),
        modes_left,
        right: fold(
            right,
            row_width - modes_left - modes_room() - spacing,
            state.mode,
            state,
        ),
    }
}

/// The width of the five workspace buttons, without the count Aud's may show.
pub(super) fn modes_width() -> f32 {
    group_width(WorkspaceMode::ALL.len(), size::MODE_SEGMENT_WIDTH)
}

/// The room kept for the workspace buttons. Always with the count, so nothing
/// moves when a check finds something.
fn modes_room() -> f32 {
    modes_width() + size::AUD_BUBBLE_ROOM
}

/// The groups `mode` has at the left end of the bar and at the right end, each
/// from its end inwards.
fn clusters(mode: WorkspaceMode, state: &UiState) -> [Vec<Slot>; 2] {
    let (left, right) = match mode {
        // The shading, material and overlay tools work on the 3D scene. The
        // diagnostic views follow them: they too change how the model is drawn.
        WorkspaceMode::ThreeD | WorkspaceMode::Opt | WorkspaceMode::Aud => {
            let mut left = vec![
                Group::Menu,
                Group::Wireframe,
                Group::Shading,
                Group::Material,
                Group::Geometry,
            ];
            if mode.shows_diagnostic_views() {
                left.push(Group::Views);
            }
            let right = vec![
                Group::Help,
                Group::Display,
                Group::Projection,
                Group::SidePanels,
                Group::Tool,
            ];
            (left, right)
        }
        // The 2D workspaces keep Help and the side panels, and UV adds the set it
        // lays out. Tex picks its image in the Outliner.
        WorkspaceMode::Uv => {
            let mut right = vec![Group::Help, Group::SidePanels];
            if !state.uv_sets.is_empty() {
                right.push(Group::UvSet);
            }
            (vec![Group::Menu, Group::UvShading], right)
        }
        WorkspaceMode::Texture => (
            vec![Group::Menu, Group::TextureChannels],
            vec![Group::Help, Group::SidePanels],
        ),
    };
    [left, right].map(|groups| {
        groups
            .into_iter()
            .map(|group| Slot {
                group,
                folded: None,
            })
            .collect()
    })
}

/// How wide `cluster` is, its groups and the spacing between them.
fn cluster_width(cluster: &[Slot], mode: WorkspaceMode, state: &UiState) -> f32 {
    let groups: f32 = cluster.iter().map(|slot| slot.width(mode, state)).sum();
    groups + cluster.len().saturating_sub(1) as f32 * size::TOOLBAR_GROUP_SPACING
}

/// Fold as many of the cluster's groups as it takes to fit `room`, and no more.
fn fold(mut cluster: Vec<Slot>, room: f32, mode: WorkspaceMode, state: &UiState) -> Vec<Slot> {
    for group in FOLD_ORDER {
        if cluster_width(&cluster, mode, state) <= room + ROUNDING {
            break;
        }
        if let Some(slot) = cluster.iter_mut().find(|slot| slot.group == group) {
            slot.folded = folded_face(group, state);
        }
    }
    cluster
}

/// Where the workspace buttons' left edge goes, measured from the row's: centred
/// while there is room for that, and otherwise as far right as clears Aud's tools,
/// the widest the left end gets, without pushing the right end off the bar.
///
/// It depends on the window and the model but not on the workspace, which is what
/// keeps the buttons where they are when one is clicked. The right end is given
/// room for all its tools as long as the 3D workspace then has room for all of
/// its own; past that it is given what it needs folded.
fn modes_left(state: &UiState, row_width: f32) -> f32 {
    let spacing = size::TOOLBAR_GROUP_SPACING;
    let width = |cluster: &[Slot], mode| cluster_width(cluster, mode, state);
    let leaving_room_for = |right: f32| row_width - right - spacing - modes_room();

    let [left_3d, right_3d] = clusters(WorkspaceMode::ThreeD, state);
    let [left_aud, _] = clusters(WorkspaceMode::Aud, state);
    let [_, right_uv] = clusters(WorkspaceMode::Uv, state);

    let whole = leaving_room_for(width(&right_3d, WorkspaceMode::ThreeD));
    let limit = if width(&left_3d, WorkspaceMode::ThreeD) + spacing <= whole + ROUNDING {
        whole
    } else {
        let folded = fold(right_3d, 0.0, WorkspaceMode::ThreeD, state);
        leaving_room_for(
            width(&folded, WorkspaceMode::ThreeD).max(width(&right_uv, WorkspaceMode::Uv)),
        )
    };
    let centred = (row_width - modes_width()) * 0.5;
    centred
        .max(width(&left_aud, WorkspaceMode::Aud) + spacing)
        .min(limit)
}
