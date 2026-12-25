//! Measuring how far one subject's shading normals are from another's, in the
//! pixels both of them cover.
//!
//! Both images come from the `normals` look — the interpolated vertex normal
//! written as `n * 0.5 + 0.5` with no lighting, tone map or occlusion in the way —
//! rendered from the same camera, so a pixel compares the normal each mesh would
//! shade that point of the screen with. That is the quantity a viewer reads as
//! "the shading looks different", which no vertex-to-vertex distance measures.

use glam::Vec3;
use image::{Rgba, RgbaImage};
use review_batch::report::figure;
use serde_json::{Value, json};

use crate::keys::snapshot as k;

/// Angles at or past this are drawn at the top of the heat ramp.
const HEAT_RANGE_DEGREES: f32 = 30.0;

/// A decoded normal is a surface pixel when its length is near one. The normals
/// look is rendered over black, which decodes to `(-1, -1, -1)` — length 1.73 —
/// and an antialiased edge blends towards it, so both fall outside this band.
const UNIT_BAND: std::ops::RangeInclusive<f32> = 0.9..=1.1;

/// What one comparison measured, over every view it was given.
#[derive(Default)]
pub struct NormalError {
    angles: Vec<f32>,
    /// Pixels exactly one of the two images covers.
    silhouette_only_one: usize,
    /// Pixels either image covers.
    silhouette_either: usize,
}

impl NormalError {
    /// Fold one view's pair of `normals` images in, returning its heat map.
    pub fn add_view(&mut self, reference: &RgbaImage, candidate: &RgbaImage) -> RgbaImage {
        let mut heat = RgbaImage::new(reference.width(), reference.height());
        for ((a, b), out) in reference
            .pixels()
            .zip(candidate.pixels())
            .zip(heat.pixels_mut())
        {
            let (a, b) = (decode(*a), decode(*b));
            *out = match (a, b) {
                (Some(a), Some(b)) => {
                    let angle = a
                        .normalize()
                        .dot(b.normalize())
                        .clamp(-1.0, 1.0)
                        .acos()
                        .to_degrees();
                    self.angles.push(angle);
                    self.silhouette_either += 1;
                    ramp(angle / HEAT_RANGE_DEGREES)
                }
                (Some(_), None) | (None, Some(_)) => {
                    self.silhouette_only_one += 1;
                    self.silhouette_either += 1;
                    Rgba([200, 0, 200, 255])
                }
                (None, None) => Rgba([24, 24, 24, 255]),
            };
        }
        heat
    }

    /// What was measured, or `None` when no pixel shows both.
    pub fn figures(mut self) -> Option<Figures> {
        self.angles.sort_by(f32::total_cmp);
        let count = self.angles.len();
        let at = |q: f32| Some(self.angles[(count.checked_sub(1)? as f32 * q) as usize]);
        let past = |limit: f32| {
            100.0 * self.angles.iter().filter(|&&angle| angle > limit).count() as f32 / count as f32
        };
        Some(Figures {
            median: at(0.5)?,
            p90: at(0.9)?,
            mean: self.angles.iter().sum::<f32>() / count as f32,
            past_10: past(10.0),
            past_20: past(20.0),
            silhouette: 100.0 * self.silhouette_only_one as f32 / self.silhouette_either as f32,
        })
    }
}

/// How far apart two subjects' normals are, in degrees, and their outlines.
pub struct Figures {
    pub mean: f32,
    pub median: f32,
    /// Nine tenths of the pixels are no further apart than this.
    pub p90: f32,
    /// The percentage of pixels more than 10 and 20 degrees apart.
    pub past_10: f32,
    pub past_20: f32,
    /// The percentage of pixels only one of the two covers.
    pub silhouette: f32,
}

impl Figures {
    /// As the report has them.
    pub fn json(&self) -> Value {
        json!({
            "mean_degrees": figure(self.mean),
            "median_degrees": figure(self.median),
            "p90_degrees": figure(self.p90),
            "past_10_percent": figure(self.past_10),
            "past_20_percent": figure(self.past_20),
            "silhouette_percent": figure(self.silhouette),
        })
    }

    /// In a line: subject `number` against the one called `reference`.
    pub fn text(&self, number: usize, reference: &str) -> String {
        k::CompareFigures {
            number: number.to_string(),
            reference: reference.to_owned(),
            mean: format!("{:.2}", self.mean),
            median: format!("{:.2}", self.median),
            p90: format!("{:.2}", self.p90),
            past: format!("{:.2}", self.past_20),
            silhouette: format!("{:.2}", self.silhouette),
        }
        .text()
    }
}

fn decode(pixel: Rgba<u8>) -> Option<Vec3> {
    let normal = Vec3::new(
        f32::from(pixel[0]) / 255.0 * 2.0 - 1.0,
        f32::from(pixel[1]) / 255.0 * 2.0 - 1.0,
        f32::from(pixel[2]) / 255.0 * 2.0 - 1.0,
    );
    UNIT_BAND.contains(&normal.length()).then_some(normal)
}

/// Dark blue for agreement through orange to red at the top of the range.
fn ramp(t: f32) -> Rgba<u8> {
    let t = t.clamp(0.0, 1.0);
    let stops = [
        (0.0, [16.0, 20.0, 48.0]),
        (0.33, [40.0, 120.0, 200.0]),
        (0.66, [240.0, 170.0, 40.0]),
        (1.0, [255.0, 40.0, 40.0]),
    ];
    let mut color = stops[stops.len() - 1].1;
    for pair in stops.windows(2) {
        let ((t0, c0), (t1, c1)) = (pair[0], pair[1]);
        if t <= t1 {
            let f = (t - t0) / (t1 - t0);
            color = [
                c0[0] + (c1[0] - c0[0]) * f,
                c0[1] + (c1[1] - c0[1]) * f,
                c0[2] + (c1[2] - c0[2]) * f,
            ];
            break;
        }
    }
    Rgba([color[0] as u8, color[1] as u8, color[2] as u8, 255])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A normal as the `normals` look draws it.
    fn drawn(normal: Vec3) -> Rgba<u8> {
        let channel = |x: f32| ((x * 0.5 + 0.5) * 255.0).round() as u8;
        Rgba([channel(normal.x), channel(normal.y), channel(normal.z), 255])
    }

    #[test]
    fn figures_are_measured_where_both_are_and_outlines_where_one_is() {
        let black = Rgba([0, 0, 0, 255]);
        let (up, side) = (drawn(Vec3::Y), drawn(Vec3::X));
        let picture = |pixels: [Rgba<u8>; 4]| RgbaImage::from_fn(4, 1, |x, _| pixels[x as usize]);
        let mut error = NormalError::default();
        error.add_view(
            &picture([up, up, up, black]),
            &picture([up, side, black, black]),
        );
        let figures = error.figures().expect("two pixels show both");
        assert!((figures.mean - 45.0).abs() < 0.5, "{}", figures.mean);
        assert_eq!(figures.past_20, 50.0);
        assert!((figures.silhouette - 100.0 / 3.0).abs() < 1e-3);

        let mut nothing = NormalError::default();
        nothing.add_view(&picture([up; 4]), &picture([black; 4]));
        assert!(nothing.figures().is_none());
    }
}
