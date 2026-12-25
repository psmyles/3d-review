//! `review3d-cli info`: what each model holds, as the stats card shows it.
//!
//! The source's own counts (invariant 5): polygons, triangles and vertices as
//! the DCC counts them, and GPU vertices as an engine would build them - never
//! the viewer's corner-split buffer. A single model's figures are also the
//! report's top-level totals, so a tool reads `triangles` straight off it.

use review_audit::Axis;
use review_audit::report::figure;
use review_batch::Common;
use review_batch::console::{self, Bar};
use review_batch::report::{Entry, Report, Status};
use review_batch::{inputs, load};
use review_labels::units::{match_known_unit, meters_value};
use review_localization::tr;
use serde_json::json;

use crate::args::CommandName;
use crate::generator;
use crate::keys::cli as k;

pub(crate) fn run(common: &Common) -> bool {
    let bar = Bar::new(common.progress_bar);
    let mut report = Report::start(common.report.clone(), generator(), CommandName::Info.word());
    work(common, &bar, &mut report);
    bar.clear();
    let ok = !report.has_problem() && report.failed() == 0;
    report.finish(ok) && ok
}

fn work(common: &Common, bar: &Bar, report: &mut Report) {
    let models = inputs::gather(common, report);
    let count = models.len();
    let mut done = 0usize;
    let mut totals = [0usize; 4];
    for (index, model) in models.iter().enumerate() {
        console::heading(&format!("[{}/{count}] {}", index + 1, model.label()));
        let progress = |fraction: f32| bar.set((index as f32 + fraction) / count as f32);
        let mut entry = Entry::new(&model.label());
        let loaded = match load::load(&model.path, &progress) {
            Ok(loaded) => loaded,
            Err(problem) => {
                console::warn(&format!(
                    "  {}",
                    k::InfoFailed {
                        file: model.label(),
                        problem: problem.clone()
                    }
                    .text()
                ));
                report.add(Status::Failed, entry, Some(problem));
                continue;
            }
        };
        for warning in &loaded.warnings {
            console::warn(&format!("  {}", k::warning(warning.clone())));
            entry.notice(warning.clone());
        }
        let model_data = &loaded.model;
        let stats = model_data.stats;
        console::say(&format!(
            "  {}",
            k::InfoCounts {
                polygons: stats.polygon_count as f64,
                triangles: stats.triangle_count as f64,
                vertices: stats.vertex_count as f64,
                gpu_vertices: stats.gpu_vertex_count as f64
            }
            .text()
        ));
        console::say(&format!(
            "  {}",
            k::InfoParts {
                draws: stats.draw_count as f64,
                materials: stats.material_count as f64,
                uv_sets: stats.uv_set_count as f64,
                bones: stats.bone_count as f64,
                clips: stats.clip_count as f64
            }
            .text()
        ));
        // The stats card's Unit row: the file's authored unit, by its symbol
        // when it is a known one. A file that declares none has no row.
        let meters = stats.source_unit_meters;
        if meters > 0.0 {
            let unit = match match_known_unit(meters) {
                Some(unit) => tr(unit.symbol).into_owned(),
                None => meters_value(format!("{meters:.4}")),
            };
            console::say(&format!("  {}", k::info_unit(unit)));
        }
        // The file's up axis: what its capture declares (FBX), or what its
        // format fixes (glTF's +Y). A file that says nothing has no row.
        let up_axis = loaded
            .extras
            .as_ref()
            .and_then(|extras| Axis::from_coordinate(extras.scene.axes[1]))
            .or_else(|| stats.source_axes.map(|axes| Axis::from_model(axes.up)));
        if let Some(axis) = stats.source_axes.map(|axes| axes.up) {
            console::say(&format!("  {}", k::info_up(axis.label().to_owned())));
        }

        entry.set(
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
            console::say(&format!(
                "  {}",
                k::InfoSize {
                    x: format!("{:.4}", size.x),
                    y: format!("{:.4}", size.y),
                    z: format!("{:.4}", size.z)
                }
                .text()
            ));
        }
        entry.set(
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
        entry.set("node_bounds", json!(node_bounds));
        entry.set("unit_meters", figure(meters));
        // Spelled as the audit report and its profiles spell an axis
        // (`positive_y`); `null` when the file names none.
        entry.set("up_axis", json!(up_axis));
        report.add(Status::Done, entry, None);
        done += 1;
        for (total, value) in totals.iter_mut().zip([
            stats.polygon_count,
            stats.triangle_count,
            stats.vertex_count,
            stats.gpu_vertex_count,
        ]) {
            *total += value;
        }
        progress(1.0);
    }
    if count > 0 {
        console::say(
            &k::InfoDone {
                done: done as f64,
                failed: report.failed() as f64,
            }
            .text(),
        );
    }
    report.total("polygons", json!(totals[0]));
    report.total("triangles", json!(totals[1]));
    report.total("vertices", json!(totals[2]));
    report.total("gpu_vertices", json!(totals[3]));
}
