//! The parameters each operation carries.
//!
//! The two operations that simplify share one [`SimplifySettings`], flattened on
//! the wire so older presets still load.

use serde::{Deserialize, Serialize};

use crate::meshopt::options::simplify as simplify_options;
use crate::quality::QualityLimits;

use super::*;

/// Vertex welding settings.
///
/// meshoptimizer always requires positions to match *exactly* to merge two
/// vertices; the tolerance applies to the other attributes. That is the useful
/// knob in practice: it rejoins a seam that was split only because a normal or
/// UV differs in the last few digits, without moving any geometry.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeldParams {
    /// Maximum per-component attribute difference still considered equal.
    /// `0.0` means exact binary equality (the fast path).
    pub attribute_tolerance: f32,
    /// Include normals in the equality test. Turning this off merges across
    /// hard edges, which flattens their shading — but it is what you want when
    /// normals will be recomputed downstream.
    pub compare_normals: bool,
    /// Include UVs in the equality test. Off merges across UV seams.
    pub compare_uvs: bool,
    /// Include vertex colors in the equality test — every colour set, not only
    /// the first.
    pub compare_colors: bool,
}

impl Default for WeldParams {
    fn default() -> Self {
        Self {
            attribute_tolerance: 0.0,
            compare_normals: true,
            compare_uvs: true,
            compare_colors: true,
        }
    }
}

/// Which simplifier runs, and what it is asked to preserve.
///
/// Every one of them works an object at a time: a node's material pieces are
/// simplified together toward one budget (`ops::simplify_object`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SimplifyAlgorithm {
    /// Topology-preserving, position error only. Every surviving vertex keeps
    /// its exact source position, normal, UVs and colour — which is also why its
    /// shading degrades: a survivor's normal describes the faces it had at full
    /// detail, not the larger ones the collapses leave it with.
    Standard,
    /// Topology-preserving, weighing how far normals / UVs / colours would drift
    /// beside the position error, and moving every survivor to the point that
    /// best fits its surface with those attributes refit there. The default: the
    /// refit is what keeps a simplified level shading like its source (see
    /// `ops::simplify_appearance` for the measurements). The serialized name
    /// predates the refit and is kept so presets still load.
    #[default]
    WithAttributes,
    /// Ignores topology: much faster and hits the target far more reliably, but
    /// can close holes and merge nearby shells. Best for the smallest levels.
    Sloppy,
}

impl SimplifyAlgorithm {
    pub const ALL: [SimplifyAlgorithm; 3] = [
        SimplifyAlgorithm::Standard,
        SimplifyAlgorithm::WithAttributes,
        SimplifyAlgorithm::Sloppy,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SimplifyAlgorithm::Standard => "Standard",
            SimplifyAlgorithm::WithAttributes => "Preserve Attributes",
            SimplifyAlgorithm::Sloppy => "Sloppy (fast)",
        }
    }
}

/// How much each attribute resists being distorted, used only by
/// [`SimplifyAlgorithm::WithAttributes`]. Higher weights preserve the attribute
/// harder at the cost of geometric accuracy. `0.0` stops an attribute steering
/// which edges collapse; it is still refit wherever a survivor moves, so it
/// stays attached to the surface.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AttributeWeights {
    pub normal: f32,
    pub uv: f32,
    pub color: f32,
}

impl Default for AttributeWeights {
    fn default() -> Self {
        // Measured with `review3d-cli render --compare` over ten real assets, three
        // levels each, at equal triangle counts (mean shading-normal error /
        // silhouette mismatch against the source): normal 1.0 gave 4.51 deg /
        // 2.83 %, 0.5 gave 4.76 / 2.72, 0.25 gave 4.73 / 2.68 and 0.1 gave
        // 5.18 / 2.54. Most of the shading comes from the refit itself; weighing
        // normals harder than this buys little and costs silhouette. The UV
        // weight barely moved either figure (0.1 to 1.0); colours matter least
        // for silhouette, and are refit whenever they vary anyway.
        Self {
            normal: 0.25,
            uv: 0.5,
            color: 0.0,
        }
    }
}

/// How the simplifier is configured, shared by the two operations that run it:
/// [`OpKind::SimplifyLod`], which fans the mesh out into a chain, and
/// [`OpKind::Reduce`], which rewrites the mesh in place. One struct rather than
/// two copies of the same three fields, so a setting added here reaches both.
///
/// Flattened into both parameter structs on the wire, so a preset's JSON keeps
/// naming these settings at the operation's top level.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SimplifySettings {
    pub algorithm: SimplifyAlgorithm,
    pub attribute_weights: AttributeWeights,
    pub flags: SimplifyFlags,
    /// Limits on how much an object may change, whatever its target: off unless
    /// set (see [`QualityLimits`]).
    pub limits: QualityLimits,
}

/// LOD chain settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LodParams {
    #[serde(flatten)]
    pub simplify: SimplifySettings,
    /// One entry per generated level, in order. Level 0 is always the
    /// unsimplified mesh and is not listed here.
    pub levels: Vec<LodLevel>,
}

impl Default for LodParams {
    fn default() -> Self {
        // Every level starts at the same error limit, [`LodLevel::default`]'s:
        // the ratio is what a chain steps down, and a limit that loosened per
        // level let the smallest ones reach their counts by giving up shape.
        Self {
            simplify: SimplifySettings::default(),
            levels: [0.5, 0.25, 0.125]
                .into_iter()
                .map(|target_ratio| LodLevel {
                    target_ratio,
                    ..LodLevel::default()
                })
                .collect(),
        }
    }
}

/// How a simplify run's triangle target is given: as a share of what each object
/// has, or as a number of triangles.
///
/// Both are read per object in the end — objects never trade triangles, so none
/// vanishes to pay for another — and both keep every object's relative detail. They
/// differ in what the user states: "half of it" against "1500 triangles", which is
/// how a game states a budget.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TargetMode {
    /// [`LodLevel::target_ratio`] of each object's triangles.
    #[default]
    Ratio,
    /// [`LodLevel::target_triangles`] for every object the target applies to,
    /// together, shared out in proportion to their own counts — so every one of
    /// them keeps the same share, as under [`Self::Ratio`]. An object whose own
    /// override names a count takes exactly that and leaves the pool, as Remesh's
    /// face budget does.
    Triangles,
}

impl TargetMode {
    pub const ALL: [TargetMode; 2] = [TargetMode::Ratio, TargetMode::Triangles];

    /// A stable English identifier for logs and reports; the chrome shows the
    /// catalog's name (`ui`'s `labels.rs`).
    pub fn label(self) -> &'static str {
        match self {
            TargetMode::Ratio => "ratio",
            TargetMode::Triangles => "triangles",
        }
    }
}

/// How far one simplify run is asked to go: a LOD level's target, and equally
/// [`ReduceParams`]'s single one.
///
/// Measured against the mesh the operation starts from: what Reduce is handed,
/// and level 0 for every LOD level.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LodLevel {
    /// Target triangle count as a fraction of the level-0 mesh, in `0.0..=1.0`,
    /// when [`Self::target_mode`] is [`TargetMode::Ratio`].
    pub target_ratio: f32,
    /// Error the simplifier may not exceed, relative to the mesh extent (or in
    /// world units when [`SimplifyFlags::error_absolute`] is set). The
    /// simplifier stops short of its target rather than exceed this.
    pub target_error: f32,
    /// Which of [`Self::target_ratio`] and [`Self::target_triangles`] is the
    /// target. Both are kept, so switching between them gives back what each was;
    /// a preset written before counts existed reads as [`TargetMode::Ratio`].
    pub target_mode: TargetMode,
    /// The triangles to keep, when [`Self::target_mode`] is
    /// [`TargetMode::Triangles`]. A ceiling, like the ratio: the error limit still
    /// stops the simplifier short of it, and an object never gains triangles.
    pub target_triangles: u32,
}

impl Default for LodLevel {
    fn default() -> Self {
        Self {
            target_ratio: 0.5,
            target_error: 0.01,
            target_mode: TargetMode::Ratio,
            target_triangles: 1000,
        }
    }
}

/// Settings for the in-place [`OpKind::Reduce`] operation: the same simplifier
/// configuration a LOD chain uses, against a single target.
///
/// The difference from [`LodParams`] is entirely in what [`crate::process`](mod@crate::process) does
/// with the result. A LOD operation fans out, leaving the mesh it simplified
/// from untouched as level 0; Reduce is an ordinary stack step, so its output
/// *is* the mesh every later operation sees, every LOD level starts from, and
/// the export writes in the source mesh's place.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReduceParams {
    #[serde(flatten)]
    pub simplify: SimplifySettings,
    /// The target and error limit, read exactly as a LOD level's are.
    #[serde(flatten)]
    pub target: LodLevel,
}

/// The `meshopt_Simplify*` option flags, as individually-labelled toggles. Kept
/// as named booleans rather than a raw bitmask so a preset stays readable and
/// survives upstream renumbering the bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SimplifyFlags {
    /// Never move vertices on an open boundary — keeps pieces that must stay
    /// aligned with neighbouring meshes from pulling away.
    pub lock_border: bool,
    /// Interpret `target_error` in world units instead of as a fraction of the
    /// mesh extent.
    pub error_absolute: bool,
    /// Let the simplifier delete disconnected parts as it goes.
    pub prune: bool,
    /// Even out triangle size and shape, at some cost to accuracy.
    pub regularize: bool,
    /// A gentler [`Self::regularize`].
    pub regularize_light: bool,
    /// Allow collapses across attribute discontinuities (UV/normal seams).
    pub permissive: bool,
    /// Keep the fold line of a double-sided sheet (two opposite-facing
    /// triangles sharing an edge) from eroding. Experimental upstream.
    pub preserve_folds: bool,
    /// Clamp the attribute error to the position error's scale. Only has an
    /// effect with [`SimplifyAlgorithm::WithAttributes`]. Experimental upstream.
    pub clamp_attribute_error: bool,
}

impl SimplifyFlags {
    /// The bitmask meshoptimizer expects.
    pub fn bits(self) -> u32 {
        let mut bits = 0;
        if self.lock_border {
            bits |= simplify_options::LOCK_BORDER;
        }
        if self.error_absolute {
            bits |= simplify_options::ERROR_ABSOLUTE;
        }
        if self.prune {
            bits |= simplify_options::PRUNE;
        }
        if self.regularize {
            bits |= simplify_options::REGULARIZE;
        }
        if self.regularize_light {
            bits |= simplify_options::REGULARIZE_LIGHT;
        }
        if self.permissive {
            bits |= simplify_options::PERMISSIVE;
        }
        if self.preserve_folds {
            bits |= simplify_options::PRESERVE_FOLDS;
        }
        if self.clamp_attribute_error {
            bits |= simplify_options::ERROR_CLAMPED;
        }
        bits
    }
}

/// A per-object deviation from the global stack.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NodeOverride {
    /// Index into `ModelData::nodes`.
    pub node: usize,
    /// The node's name as the model carried it when the preset was written —
    /// what [`super::OptStack::rebind_to_model`] matches on when the preset is
    /// loaded against another file, since an index alone says nothing about
    /// *which* object it meant. Empty at runtime and in presets written before
    /// this field existed, which is why those load by position instead.
    pub name: String,
    /// Pass this object through untouched. It still appears in every output
    /// level, at full detail — the way to keep a hero prop or a collision shell
    /// out of the optimization.
    pub exclude: bool,
    /// Replacement settings for specific operations, matched by
    /// [`OpInstance::id`]. Operations not listed here use the global settings.
    pub ops: Vec<OpInstance>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_simplify_flag_sets_exactly_its_own_bit() {
        assert_eq!(SimplifyFlags::default().bits(), 0);
        let one = |set: fn(&mut SimplifyFlags)| {
            let mut flags = SimplifyFlags::default();
            set(&mut flags);
            flags.bits()
        };
        assert_eq!(one(|f| f.lock_border = true), simplify_options::LOCK_BORDER);
        assert_eq!(
            one(|f| f.error_absolute = true),
            simplify_options::ERROR_ABSOLUTE
        );
        assert_eq!(one(|f| f.prune = true), simplify_options::PRUNE);
        assert_eq!(one(|f| f.regularize = true), simplify_options::REGULARIZE);
        assert_eq!(
            one(|f| f.regularize_light = true),
            simplify_options::REGULARIZE_LIGHT
        );
        assert_eq!(one(|f| f.permissive = true), simplify_options::PERMISSIVE);
        assert_eq!(
            one(|f| f.preserve_folds = true),
            simplify_options::PRESERVE_FOLDS
        );
        assert_eq!(
            one(|f| f.clamp_attribute_error = true),
            simplify_options::ERROR_CLAMPED
        );
    }
}
