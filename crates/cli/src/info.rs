//! `review3d-cli info`: what each model holds, as the stats card shows it.
//!
//! The source's own counts (invariant 5): polygons, triangles and vertices as
//! the DCC counts them, and GPU vertices as an engine would build them - never
//! the viewer's corner-split buffer. A single model's figures are also the
//! report's top-level totals, so a tool reads `triangles` straight off it.

use review_audit::Axis;
use review_audit::report::figure;
use review_batch::inputs::Model;
use review_batch::report::Status;
use review_batch::run::{Job, Run, Stopped, Turn};
use review_batch::{Common, console, load};
use review_labels::units::{match_known_unit, meters_value};
use review_localization::{Key, tr};
use serde_json::json;

use crate::args::ModelCommand;
use crate::keys::cli as k;

#[derive(Debug, Default)]
pub(crate) struct Info;

impl ModelCommand for Info {
    const WORD: &'static str = "info";
    const SUMMARY: Key = k::HELP_COMMAND_INFO;
    const USAGE: &'static [Key] = &[k::HELP_USAGE_INFO];
    const FAILED: fn(String, String) -> String =
        |file, problem| k::InfoFailed { file, problem }.text();

    fn run(&self, common: &Common, run: &mut Run) -> Result<bool, String> {
        let jobs: Vec<Job<Model>> = run
            .models(common)
            .into_iter()
            .map(|model| Job::new(&model.clone(), model))
            .collect();
        // Polygons, triangles, vertices and GPU vertices, over every model read.
        let mut totals = [0usize; 4];
        run.each(&jobs, describe, |_, counts| {
            for (total, count) in totals.iter_mut().zip(counts.unwrap_or_default()) {
                *total += count;
            }
        });
        if !jobs.is_empty() {
            console::say(
                &k::InfoDone {
                    done: run.count(Status::Done) as f64,
                    failed: run.count(Status::Failed) as f64,
                }
                .text(),
            );
        }
        run.total("polygons", json!(totals[0]));
        run.total("triangles", json!(totals[1]));
        run.total("vertices", json!(totals[2]));
        run.total("gpu_vertices", json!(totals[3]));
        Ok(true)
    }
}

/// Say what one model holds, and record it: its polygons, triangles, vertices and
/// GPU vertices, for the run's totals.
fn describe(model: &Model, turn: &Turn<'_>) -> Result<[usize; 4], Stopped> {
    let loaded = load::load(&model.path, &|fraction| turn.progress(fraction))?;
    for warning in &loaded.warnings {
        turn.warn(warning.clone());
    }
    let model_data = &loaded.model;
    let stats = model_data.stats;
    turn.say(
        k::InfoCounts {
            polygons: stats.polygon_count as f64,
            triangles: stats.triangle_count as f64,
            vertices: stats.vertex_count as f64,
            gpu_vertices: stats.gpu_vertex_count as f64,
        }
        .text(),
    );
    turn.say(
        k::InfoParts {
            draws: stats.draw_count as f64,
            materials: stats.material_count as f64,
            uv_sets: stats.uv_set_count as f64,
            bones: stats.bone_count as f64,
            clips: stats.clip_count as f64,
        }
        .text(),
    );
    // The stats card's Unit row: the file's authored unit, by its symbol
    // when it is a known one. A file that declares none has no row.
    let meters = stats.source_unit_meters;
    if meters > 0.0 {
        let unit = match match_known_unit(meters) {
            Some(unit) => tr(unit.symbol).into_owned(),
            None => meters_value(format!("{meters:.4}")),
        };
        turn.say(k::info_unit(unit));
    }
    // The file's up axis: what its capture declares (FBX), or what its
    // format fixes (glTF's +Y). A file that says nothing has no row.
    let up_axis = loaded
        .extras
        .as_ref()
        .and_then(|extras| Axis::from_coordinate(extras.scene.axes[1]))
        .or_else(|| stats.source_axes.map(|axes| Axis::from_model(axes.up)));
    if let Some(axis) = stats.source_axes.map(|axes| axes.up) {
        turn.say(k::info_up(axis.label().to_owned()));
    }

    turn.set(
        "counts",
        json!({
            "polygons": stats.polygon_count,
            "triangles": stats.triangle_count,
            "vertices": stats.vertex_count,
            "gpu_vertices": stats.gpu_vertex_count,
            "draws": stats.draw_count,
            "materials": stats.material_count,
            "uv_sets": stats.uv_set_count,
            "bones": stats.bone_count,
            "clips": stats.clip_count,
            "nodes": model_data.nodes.len(),
        }),
    );
    // The model's extent, in metres and the file's own axes: import scales every
    // file to metres and leaves its axes as they are, so this is the same box
    // a game reading the file would see, with up as `up_axis` says.
    let bounds_json = |bounds: review_model::Bounds| {
        let triple = |v: [f32; 3]| json!(v.map(figure));
        json!({
            "min": triple(bounds.min.to_array()),
            "max": triple(bounds.max.to_array()),
            "size": triple(bounds.size().to_array()),
        })
    };
    let bounds = model_data.bounds.filter(|bounds| !bounds.is_empty());
    if let Some(bounds) = bounds {
        let size = bounds.size();
        turn.say(
            k::InfoSize {
                x: format!("{:.4}", size.x),
                y: format!("{:.4}", size.y),
                z: format!("{:.4}", size.z),
            }
            .text(),
        );
    }
    turn.set(
        "bounds_m",
        bounds.map_or(serde_json::Value::Null, bounds_json),
    );
    // Each object's own box: what an assembly step needs to place parts, and
    // what a whole robot's file is made of. Only nodes that own triangles.
    let node_bounds: Vec<serde_json::Value> = review_model::measure::node_bounds(model_data)
        .into_iter()
        .enumerate()
        .filter(|(_, bounds)| !bounds.is_empty())
        .map(|(index, bounds)| {
            let mut value = bounds_json(bounds);
            value["node"] = json!(index);
            value["name"] = json!(model_data.nodes[index].name);
            value
        })
        .collect();
    turn.set("node_bounds", json!(node_bounds));
    turn.set("unit_meters", figure(meters));
    // Spelled as the audit report and its profiles spell an axis
    // (`positive_y`); `null` when the file names none.
    turn.set("up_axis", json!(up_axis));
    Ok([
        stats.polygon_count,
        stats.triangle_count,
        stats.vertex_count,
        stats.gpu_vertex_count,
    ])
}
