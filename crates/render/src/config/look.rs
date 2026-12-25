//! How a scene is drawn, apart from what is in it.

use super::*;

/// Everything a host chooses about how a scene is drawn, owned, with the viewer's
/// defaults.
///
/// Three hosts draw scenes: the viewer builds a look from its interface each frame,
/// the render engine one per look it was asked for, and the file-browser previews
/// use one of their own. Each hands it to [`crate::SceneFrame::new`] and then adds
/// what only it has - a selection, hidden parts, a pose.
///
/// A new setting goes here (or in one of the groups below) with the default the
/// viewer starts with. The viewer spells every field out, so it does not compile
/// until its interface answers for the new one; the other hosts start from the
/// default and so draw as the viewer does.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SceneLook {
    /// The shading, the material shown, the overlays and the diagnostic views.
    pub debug: SceneDebugOptions,
    pub projection: CameraProjection,
    pub environment: EnvironmentSettings,
    pub gtao: GtaoSettings,
    pub tonemap: TonemapSettings,
    pub anti_aliasing: AntiAliasing,
    pub background: ViewportBackground,
    /// Leave the background out: the frame's alpha is the scene's coverage and
    /// its colour the surface's own (straight alpha), for an image composited
    /// over something else - a file thumbnail. Never on in the viewer, whose
    /// swapchain shows no alpha.
    pub transparent_background: bool,
    /// The palette [`VertexColorMode::Indexed`] looks indices up in, as gamma rgb,
    /// entry 0 first; empty for the built-in one
    /// ([`crate::default_palette_color`]).
    pub palette: Vec<[f32; 3]>,
}
