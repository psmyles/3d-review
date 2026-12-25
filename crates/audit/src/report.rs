//! The JSON report: one document shared by the viewer's "Save report" and the
//! headless batch run.
//!
//! It names everything the way the artist's DCC does — objects by name, faces
//! by their polygon index within the mesh, vertices by their control-point
//! index — never by the viewer's internal triangle or corner numbering, so a
//! report can be followed in Maya or Blender. It carries ids and values only;
//! prose belongs to whoever renders the report.

use serde::Serialize;
use serde_json::{Value, json};

use crate::AuditError;
use crate::finding::{AuditReport, Axis, ElementSet, Offender, RuleResult};
use crate::profile::AuditProfile;
use crate::roles::collision_nodes;
use crate::rule::{ElementKind, RuleId};
use review_model::ModelData;
use review_model::extras::SourceExtras;

/// The report's schema id and version.
pub const REPORT_SCHEMA: &str = "3d-review.audit-report";
pub const REPORT_VERSION: u32 = 1;

/// How many elements of one offender the report lists. Counts stay exact.
pub const REPORT_ELEMENT_CAP: usize = 1000;

/// What the report says about where it came from.
#[derive(Debug, Clone, Default)]
pub struct ReportSource {
    /// The audited file's path as the user knows it.
    pub file: String,
    /// The program that wrote the report.
    pub generator: String,
    /// When, as seconds since the Unix epoch.
    pub created_unix: u64,
}

/// Serialize `report` (of `model`, judged against `profile`) as a
/// pretty-printed JSON document.
pub fn to_json(
    report: &AuditReport,
    model: &ModelData,
    extras: Option<&SourceExtras>,
    profile: &AuditProfile,
    source: &ReportSource,
) -> Result<String, AuditError> {
    let document = to_value(report, model, extras, profile, source)?;
    serde_json::to_string_pretty(&document).map_err(|error| AuditError::Report(error.to_string()))
}

/// [`to_json`]'s document as a value, for a caller that carries it inside a
/// document of its own - `review3d-cli`'s run report holds one per model.
pub fn to_value(
    report: &AuditReport,
    model: &ModelData,
    extras: Option<&SourceExtras>,
    profile: &AuditProfile,
    source: &ReportSource,
) -> Result<Value, AuditError> {
    let parts = PartNumbering::new(model, extras);
    Ok(json!({
        "schema": REPORT_SCHEMA,
        "version": REPORT_VERSION,
        "generator": source.generator,
        "created_unix": source.created_unix,
        "source": {
            "file": source.file,
            "unit_meters": figure(model.stats.source_unit_meters),
            // Spelled as the profile's `scene.up_axis` target is (`positive_y`),
            // so one document never names an axis two ways.
            "up_axis": extras
                .and_then(|extras| Axis::from_coordinate(extras.scene.axes[1]))
                .or_else(|| model.stats.source_axes.map(|axes| Axis::from_model(axes.up))),
            "counts": {
                "polygons": model.stats.polygon_count,
                "triangles": model.stats.triangle_count,
                "vertices": model.stats.vertex_count,
                "nodes": model.nodes.len(),
                "materials": model.materials.len(),
                "uv_sets": model.stats.uv_set_count,
                "bones": model.stats.bone_count,
            },
            // The parts the checks on UVs, shading and budgets left out.
            "collision_meshes": collision_nodes(model, profile)
                .into_iter()
                .zip(&model.nodes)
                .filter_map(|(collision, node)| collision.then_some(&node.name))
                .collect::<Vec<_>>(),
        },
        "profile": {
            "digest": format!("{:016x}", report.profile_digest),
            "resolved": serialized(profile)?,
        },
        "summary": {
            "failed": {
                "error": report.summary.failed[2],
                "warning": report.summary.failed[1],
                "info": report.summary.failed[0],
            },
            "passed": report.summary.passed,
            "not_evaluated": report.summary.not_evaluated,
            "worst": report.summary.worst,
        },
        "results": report
            .results
            .iter()
            .map(|result| result_value(result, &parts))
            .collect::<Result<Vec<_>, _>>()?,
    }))
}

/// A measured `f32` figure as the shortest number that reads back as it, rather
/// than the seventeen digits its widening to `f64` would print
/// (`0.009999999776482582` for a centimetre). `null` when it is not finite.
pub fn figure(value: f32) -> Value {
    match value.to_string().parse::<f64>() {
        Ok(number) if number.is_finite() => json!(number),
        _ => Value::Null,
    }
}

fn serialized(value: &impl Serialize) -> Result<Value, AuditError> {
    serde_json::to_value(value).map_err(|error| AuditError::Report(error.to_string()))
}

/// How the modelling program numbers polygons and vertices: from the start in
/// every part, where the model numbers the whole file's through.
struct PartNumbering<'a> {
    model: &'a ModelData,
    extras: Option<&'a SourceExtras>,
    /// Per node of a glTF file, its first vertex. A capture says it otherwise.
    gltf_first: Vec<u32>,
}

impl<'a> PartNumbering<'a> {
    fn new(model: &'a ModelData, extras: Option<&'a SourceExtras>) -> Self {
        let gltf_first = if model.gltf.is_some() {
            model
                .nodes
                .iter()
                .scan(0u32, |next, node| {
                    let first = *next;
                    *next = first.saturating_add(node.source_vertex_count as u32);
                    Some(first)
                })
                .collect()
        } else {
            Vec::new()
        };
        Self {
            model,
            extras,
            gltf_first,
        }
    }

    /// The first polygon and the first vertex of the part on `node`.
    fn first(&self, node: Option<usize>) -> (u32, u32) {
        let Some(node) = node else {
            return (0, 0);
        };
        match self
            .extras
            .and_then(|extras| extras.mesh_of_node(node as u32))
        {
            Some(mesh) => (mesh.face_first, mesh.logical_first),
            None => (0, self.gltf_first.get(node).copied().unwrap_or(0)),
        }
    }
}

fn result_value(result: &RuleResult, parts: &PartNumbering<'_>) -> Result<Value, AuditError> {
    Ok(json!({
        "rule": result.rule.as_str(),
        "category": result.rule.category(),
        "status": serialized(&result.status)?,
        "severity": result.severity,
        "measured": serialized(&result.measured)?,
        "threshold": serialized(&result.threshold)?,
        "total": result.total,
        "offenders": result
            .offenders
            .iter()
            .map(|offender| offender_value(result.rule, offender, parts))
            .collect::<Result<Vec<_>, _>>()?,
    }))
}

fn offender_value(
    rule: RuleId,
    offender: &Offender,
    parts: &PartNumbering<'_>,
) -> Result<Value, AuditError> {
    let model = parts.model;
    let node = offender.node.map(|node| node as usize);
    let (face_first, vertex_first) = parts.first(node);
    let in_part = |vertex: u32| vertex.saturating_sub(vertex_first);
    let control_point = |corner: u32| {
        model
            .corner_to_logical
            .get(corner as usize)
            .map_or(corner, |&vertex| in_part(vertex))
    };
    let elements = match &offender.elements {
        ElementSet::None => Value::Null,
        ElementSet::Triangles(set) => {
            let mut polygons: Vec<u32> = set
                .iter()
                .map(|triangle| {
                    model
                        .triangles
                        .to_face
                        .get(triangle as usize)
                        .map_or(triangle, |&face| face.saturating_sub(face_first))
                })
                .collect();
            polygons.dedup();
            polygons.truncate(REPORT_ELEMENT_CAP);
            json!({ "polygons": polygons })
        }
        ElementSet::Edges(edges) => json!({
            "edges": edges
                .iter()
                .take(REPORT_ELEMENT_CAP)
                .map(|[a, b]| [control_point(*a), control_point(*b)])
                .collect::<Vec<_>>(),
        }),
        ElementSet::Vertices(corners) => json!({
            "control_points": corners
                .iter()
                .take(REPORT_ELEMENT_CAP)
                .map(|&corner| control_point(corner))
                .collect::<Vec<_>>(),
        }),
        ElementSet::Points(points) => json!({
            "points": points
                .iter()
                .take(REPORT_ELEMENT_CAP)
                .map(|&(position, id)| {
                    // A pivot's or a bone's is its node.
                    let vertex = rule.element() == ElementKind::Vertex;
                    json!({ "position": position, "id": if vertex { in_part(id) } else { id } })
                })
                .collect::<Vec<_>>(),
        }),
    };
    Ok(json!({
        "node": node,
        "name": node.and_then(|node| model.nodes.get(node)).map(|node| node.name.clone()),
        "count": offender.count,
        "measured": serialized(&offender.measured)?,
        "detail": serialized(&offender.detail)?,
        "elements": elements,
    }))
}
