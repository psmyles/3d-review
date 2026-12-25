//! Density: how many texture pixels each object gets per meter, and whether
//! its triangles are too small for the size it will be on screen.
//!
//! The triangle-density figure is an estimate. An object seen at screen size
//! `S` — its bounding-sphere diameter `D` over the screen height `H` pixels —
//! is drawn at `k = S·H/D` pixels per meter. A convex surface of area `A`
//! projects on average to `A/4` (Cauchy), and about half its `T` triangles
//! face the camera, so the average visible triangle covers `A·k²/(2T)` pixels.
//! Setting that equal to the profile's minimum `a` gives the screen size below
//! which the object should switch to a LOD:
//!
//! ```text
//! S = (D / H) · √(2·T·a / A)
//! ```
//!
//! When `S > 1` the triangles are too small even with the object filling the
//! screen, and a LOD cannot help — the mesh itself wants reducing.

use review_model::measure::SurfaceMeasure;

use super::{Outcome, count_param, largest};
use crate::context::Context;
use crate::finding::{Measured, Offender, Threshold};
use crate::profile::RuleConfig;

pub(super) fn texel(ctx: &Context<'_>, config: &RuleConfig) -> Outcome {
    let texture_size = count_param(config, "texture_size", 1024) as f32;
    let target = config.number("target").unwrap_or(1024.0);
    let tolerance = config.number("tolerance").unwrap_or(2.0).max(1.0);
    let (low, high) = (target / tolerance, target * tolerance);
    let measure = SurfaceMeasure::new(ctx.model, 0);
    let offenders: Vec<Offender> = ctx
        .node_triangles()
        .iter()
        .enumerate()
        .filter(|(_, triangles)| !triangles.is_empty())
        .filter_map(|(node, triangles)| {
            let density = f64::from(
                measure.texel_density(triangles.iter().map(|&t| t as usize), texture_size)?,
            );
            // An object with no UV area has nothing to judge; `uv.missing`
            // reports it.
            (density > 0.0 && (density < low || density > high))
                .then(|| Offender::node(node, Some(Measured::PxPerMeter(density))))
        })
        .collect();
    let measured = largest(&offenders, |m| match m {
        Measured::PxPerMeter(d) => Some((d / target).ln().abs()),
        _ => None,
    });
    Outcome::judged(
        offenders,
        Threshold::Range {
            min: Measured::PxPerMeter(low),
            max: Measured::PxPerMeter(high),
        },
    )
    .with_measured(measured)
}

/// One object's triangle-density figures.
pub(crate) struct TriangleDensity {
    /// Triangles per square meter of surface.
    pub per_square_meter: f64,
    /// The screen size below which the object should switch to a LOD.
    pub lod_screen_size: f64,
}

/// The triangle-density figures of the triangles `triangles` spanning a
/// sphere of diameter `diameter`, or `None` for a surface with no area.
pub(crate) fn triangle_density(
    measure: &SurfaceMeasure,
    triangles: &[u32],
    diameter: f64,
    min_pixel_area: f64,
    screen_height: f64,
) -> Option<TriangleDensity> {
    let area: f64 = triangles
        .iter()
        .map(|&t| f64::from(measure.world_area.get(t as usize).copied().unwrap_or(0.0)))
        .sum();
    if area <= 0.0 || diameter <= 0.0 || screen_height <= 0.0 {
        return None;
    }
    let count = triangles.len() as f64;
    Some(TriangleDensity {
        per_square_meter: count / area,
        lod_screen_size: (diameter / screen_height) * (2.0 * count * min_pixel_area / area).sqrt(),
    })
}

/// Which objects [`triangle_lod`] reports, by the screen size `S` below which
/// each should switch to a LOD.
#[derive(Clone, Copy)]
pub(super) enum LodScope {
    /// The LOD rule: `min_screen_size ≤ S ≤ 1`, and no LOD to switch to yet.
    Lod,
    /// The LOD rule while the reduce rule is off: with `S > 1` too, so an object
    /// too dense even at full screen is not a pass for want of the rule that would
    /// have reported it.
    LodAndReduce,
    /// The reduce rule: `S > 1`.
    Reduce,
}

/// The objects `scope` names. Every scope reads the LOD rule's parameters
/// (`config` is that rule's).
pub(super) fn triangle_lod(ctx: &Context<'_>, config: &RuleConfig, scope: LodScope) -> Outcome {
    let min_pixel_area = config.number("min_pixel_area").unwrap_or(10.0);
    let screen_height = config.number("screen_height").unwrap_or(1080.0);
    let min_screen_size = config.number("min_screen_size").unwrap_or(0.1);
    let measure = SurfaceMeasure::new(ctx.model, 0);
    let bounds = ctx.node_bounds();
    let offenders: Vec<Offender> = ctx
        .node_triangles()
        .iter()
        .enumerate()
        .filter(|(_, triangles)| !triangles.is_empty())
        .filter_map(|(node, triangles)| {
            let diameter = bounds
                .get(node)
                .filter(|bounds| !bounds.is_empty())
                .map_or(0.0, |bounds| f64::from(bounds.radius()) * 2.0);
            let density =
                triangle_density(&measure, triangles, diameter, min_pixel_area, screen_height)?;
            let size = density.lod_screen_size;
            let too_dense = size > 1.0;
            let needs_lod = !too_dense && size >= min_screen_size && !ctx.has_next_lod(node);
            let offends = match scope {
                LodScope::Lod => needs_lod,
                LodScope::LodAndReduce => needs_lod || too_dense,
                LodScope::Reduce => too_dense,
            };
            offends.then(|| {
                let mut offender = Offender::node(node, Some(Measured::ScreenSize(size)));
                offender.detail = Some(Measured::PerSquareMeter(density.per_square_meter));
                offender
            })
        })
        .collect();
    let measured = largest(&offenders, |m| match m {
        Measured::ScreenSize(s) => Some(*s),
        _ => None,
    });
    let threshold = match scope {
        LodScope::Lod | LodScope::LodAndReduce => {
            Threshold::Min(Measured::SquarePixels(min_pixel_area))
        }
        LodScope::Reduce => Threshold::Max(Measured::ScreenSize(1.0)),
    };
    Outcome::judged(offenders, threshold).with_measured(measured)
}

/// Objects over their LOD level's triangle budget, the level read from a
/// `_LOD<n>` name on the object or a parent (none is level 0); level 3's budget
/// holds for every level past it, and a budget of 0 is none.
pub(super) fn lod_budget(ctx: &Context<'_>, config: &RuleConfig) -> Outcome {
    let budgets = ["lod0", "lod1", "lod2", "lod3"].map(|key| count_param(config, key, 0));
    let model = ctx.model;
    let offenders: Vec<Offender> = ctx
        .node_triangles()
        .iter()
        .enumerate()
        .filter(|(_, triangles)| !triangles.is_empty())
        .filter_map(|(node, triangles)| {
            let level = review_model::naming::node_lod(model, node as u32).unwrap_or(0) as usize;
            let budget = budgets[level.min(3)];
            let count = triangles.len() as u64;
            (budget > 0 && count > budget).then(|| Offender {
                detail: Some(Measured::Count(budget)),
                ..Offender::node(node, Some(Measured::Count(count)))
            })
        })
        .collect();
    let measured = largest(&offenders, |m| match m {
        Measured::Count(count) => Some(*count as f64),
        _ => None,
    });
    Outcome::judged(offenders, Threshold::None).with_measured(measured)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_size_follows_the_formula() {
        // A 1 m² surface of 1000 triangles, 2 m across, at 1080 px with a
        // 10 px² minimum: S = (2/1080)·√(2·1000·10/1) = 0.2619...
        let measure = SurfaceMeasure {
            world_area: vec![0.001; 1000],
            uv_area: vec![0.0; 1000],
        };
        let triangles: Vec<u32> = (0..1000).collect();
        let density = triangle_density(&measure, &triangles, 2.0, 10.0, 1080.0).unwrap();
        assert!((density.per_square_meter - 1000.0).abs() < 1e-2);
        let expected = (2.0 / 1080.0) * (2.0_f64 * 1000.0 * 10.0).sqrt();
        assert!((density.lod_screen_size - expected).abs() < 1e-5);
    }
}
