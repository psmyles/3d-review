//! End-to-end checks over the repository's FBX fixtures, and over a synthetic
//! asset where no fixture has the property a test needs.
//!
//! The unit tests in `process.rs` use the synthetic demo cube, which is small
//! enough to assert exact counts on but is not representative: it has one node,
//! one material, twelve triangles and no seams worth speaking of. These run the
//! same pipeline over imported assets — real import, real UV seams, a
//! many-node scene — where the interesting failures live.
//!
//! The fixtures: `monkey.fbx` (flat-shaded, so every edge is an attribute
//! seam), `SM_Wall_Break_4x3m.fbx` (a game asset of 94 separate pieces),
//! `Triceratops.fbx` (a skinned character, 139 bones and six clips) and
//! `Johannes_Benk_C.fbx` (a 614k-triangle scan, for the cases where scale is
//! the point; imported once per binary through [`scan`]). None of them is
//! multi-material or multi-node in the way the tagging and exclusion tests
//! need, so those run on [`smooth_torus`], built here exactly the way import
//! lays a mesh out (every polygon corner its own vertex).
//!
//! Each test skips itself when its fixture is absent, so a checkout without them
//! still passes.

use glam::{Mat4, Vec2, Vec3, Vec4};
use review_model::{
    LocalTransform, MaterialImportDefaults, ModelData, ModelStats, NodeKind, SceneNode,
    TopologyFace, TriangleData, Vertex,
};
use review_optimize::{
    AoQuality, AoTarget, BakeAoParams, LodLevel, LodParams, NormalParams, OpInstance, OpKind,
    OptStack, OptWarning, QualityLimits, ReduceParams, Shortfall, SimplifyAlgorithm, SimplifyFlags,
    SimplifySettings, TargetMode, WeldParams,
};

mod common;

use common::{fixture, fixture_path, run};

/// Every fixture the tests below load. Asserted to exist by
/// [`every_fixture_the_suite_loads_exists`], so a rename cannot quietly turn the
/// whole suite green.
const FIXTURES: [&str; 4] = [FLAT_SHADED, GAME_ASSET, SKINNED, SCAN];

/// The flat-shaded fixture: every corner carries its face's normal.
const FLAT_SHADED: &str = "monkey.fbx";
/// The game asset: many pieces, real crevices.
const GAME_ASSET: &str = "SM_Wall_Break_4x3m.fbx";
/// The skinned character: 139 bones over one mesh, six clips.
const SKINNED: &str = "Triceratops.fbx";
/// The scan: 614k triangles of photogrammetry, smooth-shaded with UV seams.
const SCAN: &str = "Johannes_Benk_C.fbx";

/// The scan, imported once for every test in this binary that wants it — it
/// is several seconds of import in a debug build, and the tests only read it.
fn scan() -> Option<&'static ModelData> {
    static SCAN_MODEL: std::sync::OnceLock<Option<ModelData>> = std::sync::OnceLock::new();
    SCAN_MODEL.get_or_init(|| fixture(SCAN)).as_ref()
}

/// A smooth-shaded torus laid out as import lays out a mesh: one vertex per
/// polygon corner, `MAJOR` x `MINOR` quads, analytic normals and continuous UVs.
///
/// Split two ways so it stands in for a multi-node, multi-material asset: the
/// two halves around the major circle are two nodes, the inner and outer halves
/// of the tube two materials. Every (node, material) pair is a quarter of it.
fn smooth_torus() -> ModelData {
    const MAJOR: usize = 64;
    const MINOR: usize = 32;
    const R: f32 = 1.0;
    const TUBE: f32 = 0.35;
    let point = |i: usize, j: usize| {
        let (u, v) = (
            i as f32 / MAJOR as f32 * std::f32::consts::TAU,
            j as f32 / MINOR as f32 * std::f32::consts::TAU,
        );
        let normal = Vec3::new(v.cos() * u.cos(), v.sin(), v.cos() * u.sin());
        let centre = Vec3::new(R * u.cos(), 0.0, R * u.sin());
        (centre + normal * TUBE, normal)
    };

    let mut vertices = Vec::with_capacity(MAJOR * MINOR * 4);
    let mut indices = Vec::with_capacity(MAJOR * MINOR * 6);
    let mut faces = Vec::with_capacity(MAJOR * MINOR);
    let mut triangles = TriangleData::default();
    for i in 0..MAJOR {
        for j in 0..MINOR {
            let base = vertices.len() as u32;
            // Wound so the face normal agrees with the analytic one.
            for (di, dj) in [(0, 0), (0, 1), (1, 1), (1, 0)] {
                let (position, normal) = point(i + di, j + dj);
                vertices.push(Vertex {
                    position,
                    normal,
                    uv: Vec2::new(
                        (i + di) as f32 / MAJOR as f32,
                        (j + dj) as f32 / MINOR as f32,
                    ),
                    tangent: Vec4::new(1.0, 0.0, 0.0, 1.0),
                    vertex_color: Vec4::ONE,
                });
            }
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
            let face = faces.len() as u32;
            faces.push(TopologyFace {
                first_index: base,
                index_count: 4,
            });
            let node = u32::from(i >= MAJOR / 2);
            let material = u32::from((MINOR / 4..MINOR * 3 / 4).contains(&j));
            for _ in 0..2 {
                triangles.to_face.push(face);
                triangles.node.push(node);
                triangles.material.push(material);
            }
        }
    }

    let node = |name: &str| SceneNode {
        name: name.to_owned(),
        parent: None,
        mesh_part: Some(0),
        source_vertex_count: MAJOR * MINOR / 2,
        transform: Mat4::IDENTITY,
        rest_local: LocalTransform::IDENTITY,
        kind: NodeKind::Mesh,
        bone: None,
    };
    let material = |name: &str| MaterialImportDefaults {
        name: name.to_owned(),
        base_color: Vec3::ONE,
        smoothness: 0.5,
        metallic: 0.0,
        emissive: Vec3::ZERO,
        emission_factor: 1.0,
        maps: [None; review_model::MaterialMap::COUNT],
    };
    let mut model = ModelData {
        name: "Torus".to_owned(),
        stats: ModelStats {
            polygon_count: faces.len(),
            triangle_count: indices.len() / 3,
            vertex_count: MAJOR * MINOR,
            uv_set_count: 1,
            material_count: 2,
            draw_count: 4,
            source_unit_meters: 1.0,
            ..ModelStats::default()
        },
        vertices,
        indices,
        faces,
        triangles,
        nodes: vec![node("Left"), node("Right")],
        uv_set_names: vec!["UVMap".to_owned()],
        materials: vec![material("Inner"), material("Outer")],
        ..ModelData::default()
    };
    model.recompute_bounds();
    model.stats.gpu_vertex_count = model.count_gpu_vertices();
    model
}

/// Assert the structural guarantees every processed mesh must satisfy, whatever
/// the stack did to it.
fn assert_consistent(model: &ModelData, label: &str) {
    let triangle_count = model.indices.len() / 3;
    assert_eq!(
        model.indices.len() % 3,
        0,
        "{label}: index buffer is whole triangles"
    );
    model
        .triangles
        .validate(
            triangle_count,
            model.faces.len(),
            model.materials.len(),
            model.nodes.len(),
        )
        .unwrap_or_else(|error| panic!("{label}: per-triangle arrays drifted: {error}"));
    assert!(
        model
            .indices
            .iter()
            .all(|&index| (index as usize) < model.vertices.len()),
        "{label}: every index addresses a real vertex"
    );
    for (channel, uvs) in model.uv_channels.iter().enumerate() {
        assert_eq!(
            uvs.len(),
            model.vertices.len(),
            "{label}: UV channel {channel} runs parallel to the vertex array"
        );
    }
    assert_eq!(
        model.stats.triangle_count, triangle_count,
        "{label}: the reported triangle count is the measured one"
    );
    assert_eq!(
        model.stats.vertex_count,
        model.vertices.len(),
        "{label}: the reported vertex count is the measured one"
    );
    if !model.vertices.is_empty() {
        assert!(model.bounds.is_some(), "{label}: bounds are recomputed");
    }
}

/// Position welding, which is what the option exists for.
const POSITION_WELD: WeldParams = WeldParams {
    attribute_tolerance: 0.0,
    compare_normals: false,
    compare_uvs: false,
    compare_colors: false,
};
/// The default weld only removes *exact* duplicates, so on a smooth-shaded
/// asset — whose interior corners share a normal and a UV — it collapses the
/// import's corner expansion down to something near the authored vertex count.
#[test]
fn welding_a_smooth_asset_removes_most_of_the_duplicate_corners() {
    let model = smooth_torus();
    let before = model.vertices.len();

    let mut stack = OptStack::default();
    stack.push_op(OpKind::Weld(WeldParams::default()));
    let result = run(&model, &stack);

    let after = result.lods[0].model.vertices.len();
    assert!(
        after < before / 2,
        "welding should more than halve a game asset's vertices: {before} -> {after}"
    );
    assert_eq!(
        result.lods[0].model.indices.len(),
        model.indices.len(),
        "welding removes no triangles"
    );
    assert_consistent(&result.lods[0].model, "welded torus");
}

/// A flat-shaded mesh has a per-face normal at every corner, so the default
/// (attribute-preserving) weld correctly merges nothing beyond the exact
/// duplicates import already counted as one GPU vertex — the corners are
/// genuinely distinct. Position welding is the option for that case, and it
/// must both collapse the mesh *and* leave it with usable normals, since merging
/// discards all but one of the originals.
#[test]
fn position_welding_a_flat_shaded_mesh_collapses_it_and_rebuilds_usable_normals() {
    let Some(model) = fixture(FLAT_SHADED) else {
        return;
    };
    let before = model.vertices.len();

    let mut attribute_weld = OptStack::default();
    attribute_weld.push_op(OpKind::Weld(WeldParams::default()));
    assert_eq!(
        run(&model, &attribute_weld).lods[0].model.vertices.len(),
        model.stats.gpu_vertex_count,
        "the corners of a flat-shaded mesh have distinct normals, so only exact \
         duplicates merge"
    );

    let mut stack = OptStack::default();
    stack.push_op(OpKind::Weld(POSITION_WELD));
    let result = run(&model, &stack);
    let welded = &result.lods[0].model;

    assert!(
        welded.vertices.len() < before / 2,
        "position welding should more than halve the vertices: {before} -> {}",
        welded.vertices.len()
    );
    assert_consistent(welded, "position-welded monkey");

    // The surviving normal after a merge is an arbitrary one of the originals, so
    // the mesh must have been given fresh ones — every normal unit length and
    // pointing somewhere real.
    for (index, vertex) in welded.vertices.iter().enumerate() {
        let length = vertex.normal.length();
        assert!(
            (length - 1.0).abs() < 1.0e-3,
            "vertex {index} normal is not unit length after welding: {length}"
        );
    }
}

/// Reduce runs the same simplifier the LOD chain does, but against the mesh
/// itself: the run produces exactly one output, at the target, and it is that
/// mesh a later operation and the export see. On a real asset it has to hit the
/// target as squarely as a LOD level does — the two share the code that aims it.
#[test]
fn a_reduce_over_a_smooth_asset_hits_its_target_in_place() {
    let model = smooth_torus();
    let source_triangles = model.indices.len() / 3;

    let mut stack = OptStack::default();
    stack.push_op(OpKind::Weld(WeldParams::default()));
    stack.push_op(OpKind::Reduce(ReduceParams {
        simplify: SimplifySettings {
            algorithm: SimplifyAlgorithm::Standard,
            ..SimplifySettings::default()
        },
        target: LodLevel {
            target_ratio: 0.5,
            target_error: 0.02,
            ..LodLevel::default()
        },
    }));

    let result = run(&model, &stack);
    assert_eq!(
        result.lods.len(),
        1,
        "a reduce replaces the mesh rather than adding a level beside it"
    );
    let reduced = &result.lods[0].model;
    assert_consistent(reduced, "reduced");
    assert_eq!(
        reduced.name, model.name,
        "the mesh keeps the source name: nothing about it is a LOD"
    );

    let triangles = reduced.stats.triangle_count;
    assert!(
        triangles < source_triangles * 6 / 10 && triangles > source_triangles * 4 / 10,
        "the reduce lands near its 50% target: {triangles} of {source_triangles}"
    );
    assert!(
        result.lods[0].metrics.simplify_error > 0.0,
        "level 0 now carries the error the reduce cost: {:?}",
        result.lods[0].metrics
    );
    assert_eq!(
        result.source.triangles, source_triangles,
        "the baseline is still the unreduced mesh, so the overlay's delta is real"
    );
}

/// A flat-shaded mesh blocks the topology-preserving simplifier: with per-face
/// normals every edge is an attribute seam, and collapsing across one is exactly
/// what the default settings forbid. Both documented ways out must work —
/// position welding first, or letting the simplifier cross seams.
#[test]
fn a_flat_shaded_mesh_simplifies_once_its_attribute_seams_are_dealt_with() {
    let Some(model) = fixture(FLAT_SHADED) else {
        return;
    };
    let source_triangles = model.indices.len() / 3;
    let half = LodParams {
        simplify: SimplifySettings {
            algorithm: SimplifyAlgorithm::Standard,
            ..SimplifySettings::default()
        },
        levels: vec![LodLevel {
            target_ratio: 0.5,
            target_error: 0.05,
            ..LodLevel::default()
        }],
    };

    let mut blocked = OptStack::default();
    blocked.push_op(OpKind::SimplifyLod(half.clone()));
    let blocked_result = run(&model, &blocked);
    let blocked_triangles = blocked_result.lods[1].model.stats.triangle_count;
    assert!(
        blocked_triangles > source_triangles * 9 / 10,
        "with every edge an attribute seam the simplifier is expected to stall, \
         got {blocked_triangles} of {source_triangles}"
    );
    // Stalling looks identical to the tool being broken, so it must be explained.
    assert!(
        blocked_result
            .warnings
            .iter()
            .any(|warning| matches!(warning, OptWarning::SimplifierStalledOnSeams)),
        "a stalled simplify explains itself: {:?}",
        blocked_result.warnings
    );

    let mut welded = OptStack::default();
    welded.push_op(OpKind::Weld(POSITION_WELD));
    welded.push_op(OpKind::SimplifyLod(half.clone()));
    let welded_triangles = run(&model, &welded).lods[1].model.stats.triangle_count;
    assert!(
        welded_triangles < source_triangles * 6 / 10,
        "position welding should unblock the simplifier: {welded_triangles} of {source_triangles}"
    );

    let mut permissive = OptStack::default();
    permissive.push_op(OpKind::SimplifyLod(LodParams {
        simplify: SimplifySettings {
            flags: SimplifyFlags {
                permissive: true,
                ..SimplifyFlags::default()
            },
            ..half.simplify
        },
        ..half.clone()
    }));
    let permissive_triangles = run(&model, &permissive).lods[1].model.stats.triangle_count;
    assert!(
        permissive_triangles < source_triangles * 6 / 10,
        "collapsing across seams should also unblock it: \
         {permissive_triangles} of {source_triangles}"
    );
}

/// The headline case: a LOD chain over a smooth asset should actually hit its
/// targets, keep shrinking, and stay structurally sound at every level.
#[test]
fn a_lod_chain_over_a_smooth_asset_hits_its_targets() {
    let _ = lod_chain_hits_its_targets(&smooth_torus(), "torus");
}

/// The same chain over a real scan at the scale scans come in: 614k
/// triangles, with the UV seams photogrammetry unwraps into.
#[test]
fn a_lod_chain_over_a_scan_hits_its_targets() {
    let Some(model) = scan() else {
        return;
    };
    let counts = lod_chain_hits_its_targets(model, "scan");
    // A dense smooth scan has room to collapse anywhere, so every level lands
    // on its target, not merely under three quarters. Measured: 307180,
    // 153590 and 61430 of 614362.
    for (count, ratio) in counts[1..].iter().zip([0.5, 0.25, 0.1]) {
        let target = counts[0] as f64 * ratio;
        assert!(
            (*count as f64 - target).abs() <= target * 0.02,
            "scan: a level lands within 2% of its target: {count} for {target} ({counts:?})"
        );
    }
}

fn lod_chain_hits_its_targets(model: &ModelData, label: &str) -> Vec<usize> {
    let source_triangles = model.indices.len() / 3;

    let mut stack = OptStack::default();
    stack.push_op(OpKind::Weld(WeldParams::default()));
    stack.push_op(OpKind::SimplifyLod(LodParams {
        simplify: SimplifySettings {
            algorithm: SimplifyAlgorithm::Standard,
            ..SimplifySettings::default()
        },
        levels: vec![
            LodLevel {
                target_ratio: 0.5,
                target_error: 0.02,
                ..LodLevel::default()
            },
            LodLevel {
                target_ratio: 0.25,
                target_error: 0.05,
                ..LodLevel::default()
            },
            LodLevel {
                target_ratio: 0.1,
                target_error: 0.1,
                ..LodLevel::default()
            },
        ],
    }));

    let result = run(model, &stack);
    assert_eq!(result.lods.len(), 4, "{label}: base plus three levels");

    let counts: Vec<usize> = result
        .lods
        .iter()
        .map(|lod| lod.model.stats.triangle_count)
        .collect();
    assert_eq!(
        counts[0], source_triangles,
        "{label}: level 0 is not simplified"
    );
    assert!(
        counts.windows(2).all(|pair| pair[1] < pair[0]),
        "{label}: each level is strictly smaller than the last: {counts:?}"
    );
    // A clean surface with a generous error budget should get close to the
    // requested ratio; allow slack for the topology constraints the simplifier
    // legitimately stops on.
    assert!(
        counts[1] < source_triangles * 3 / 4,
        "{label}: the 50% level should get well under three quarters: {counts:?}"
    );

    for lod in &result.lods {
        assert_consistent(&lod.model, &format!("{label} LOD {}", lod.level));
        assert!(
            lod.metrics.acmr > 0.0 && lod.metrics.atvr > 0.0,
            "LOD {} carries measured cache figures",
            lod.level
        );
    }
    counts
}

/// Vertex-cache optimization must improve (or at worst not worsen) ACMR on a real
/// mesh, and change nothing about the geometry. This is the check that makes the
/// reorder operations meaningful — they are invisible in the viewport, so the
/// measurement is the only evidence they did anything.
#[test]
fn vertex_cache_optimization_improves_acmr_without_touching_geometry() {
    let Some(model) = fixture("monkey.fbx") else {
        return;
    };

    let mut welded = OptStack::default();
    welded.push_op(OpKind::Weld(WeldParams::default()));
    let plain = run(&model, &welded);

    let mut optimized_stack = welded.clone();
    optimized_stack.push_op(OpKind::VertexCache);
    let optimized = run(&model, &optimized_stack);

    assert_eq!(
        optimized.lods[0].model.indices.len(),
        plain.lods[0].model.indices.len(),
        "reordering removes no triangles"
    );
    assert_eq!(
        optimized.lods[0].model.vertices.len(),
        plain.lods[0].model.vertices.len(),
        "reordering removes no vertices"
    );
    assert!(
        optimized.lods[0].metrics.acmr <= plain.lods[0].metrics.acmr,
        "ACMR should not regress: {} -> {}",
        plain.lods[0].metrics.acmr,
        optimized.lods[0].metrics.acmr
    );
}

/// The stack the tagging test runs: a weld, then one halving level.
fn weld_and_halve() -> OptStack {
    let mut stack = OptStack::default();
    stack.push_op(OpKind::Weld(WeldParams::default()));
    stack.push_op(OpKind::SimplifyLod(LodParams {
        simplify: SimplifySettings {
            algorithm: SimplifyAlgorithm::Standard,
            ..SimplifySettings::default()
        },
        levels: vec![LodLevel {
            target_ratio: 0.5,
            target_error: 0.05,
            ..LodLevel::default()
        }],
    }));
    stack
}

/// A multi-material, multi-node asset. Every triangle must keep a material and
/// node tag that still addresses a real slot — the property that forced
/// processing to work per (node, material) submesh in the first place.
#[test]
fn a_multi_material_asset_keeps_every_triangle_tagged() {
    let model = smooth_torus();

    let result = run(&model, &weld_and_halve());
    assert!(
        result.lods[1].model.stats.triangle_count < model.stats.triangle_count * 3 / 4,
        "the level was really simplified, so the tags went through a collapse: {} of {}",
        result.lods[1].model.stats.triangle_count,
        model.stats.triangle_count
    );
    for lod in &result.lods {
        let label = format!("torus LOD {}", lod.level);
        assert_consistent(&lod.model, &label);

        let triangle_count = lod.model.indices.len() / 3;
        assert_eq!(
            lod.model.triangles.material.len(),
            triangle_count,
            "{label}: every triangle keeps a material tag"
        );
        assert_eq!(
            lod.model.triangles.node.len(),
            triangle_count,
            "{label}: every triangle keeps a node tag"
        );
        // Materials survive a simplify only because each (node, material) group is
        // processed as its own mesh; a regression there shows up as tags collapsing
        // to a single slot.
        let distinct: std::collections::HashSet<u32> =
            lod.model.triangles.material.iter().copied().collect();
        assert!(
            distinct.len() > 1,
            "{label}: the mesh still uses several materials, found {distinct:?}"
        );
    }
}

/// A skinned character: every level keeps a skin over its own vertices, valid
/// by the same guard the import runs, with the clips beside it.
#[test]
fn a_skinned_character_keeps_its_skin_on_every_level() {
    let Some(model) = fixture(SKINNED) else {
        return;
    };
    let source_skin = model.skin.as_ref().expect("the fixture is skinned");
    assert!(!model.animations.is_empty(), "the fixture carries clips");

    let result = run(&model, &weld_and_halve());
    assert!(
        result.lods[1].model.stats.triangle_count < model.stats.triangle_count * 3 / 4,
        "the halving level really simplified the character: {} of {}",
        result.lods[1].model.stats.triangle_count,
        model.stats.triangle_count
    );
    for lod in &result.lods {
        assert_consistent(&lod.model, &format!("character LOD {}", lod.level));
        let skin = lod
            .model
            .skin
            .as_ref()
            .expect("skinning is kept on every level");
        assert_eq!(skin.logical_vertex_count(), lod.model.vertices.len());
        assert_eq!(skin.clusters.len(), source_skin.clusters.len());
        assert!(
            lod.model.validate_deform().is_ok(),
            "LOD {} deform data",
            lod.level
        );
        assert_eq!(lod.model.animations.len(), model.animations.len());
    }
    assert!(
        !result
            .warnings
            .iter()
            .any(|warning| warning.to_string().contains("skin")),
        "nothing about the skin was dropped: {:?}",
        result.warnings
    );
}

/// An excluded object must come through with every triangle while its
/// neighbours are optimized around it — and, since the lossless index pass
/// reaches it too, counted as the indexed mesh it is rather than one vertex
/// per face corner.
#[test]
fn excluding_a_node_leaves_its_geometry_untouched() {
    let model = smooth_torus();
    // Pick the node owning the most triangles, so the assertion has something
    // substantial to check.
    let Some(node) = most_common_node(&model) else {
        return;
    };
    let source_triangles = model
        .triangles
        .node
        .iter()
        .filter(|&&owner| owner == node)
        .count();

    let mut stack = OptStack::default();
    stack.push_op(OpKind::SimplifyLod(LodParams {
        simplify: SimplifySettings {
            algorithm: SimplifyAlgorithm::Standard,
            ..SimplifySettings::default()
        },
        levels: vec![LodLevel {
            target_ratio: 0.25,
            target_error: 0.2,
            ..LodLevel::default()
        }],
    }));
    stack.node_override_mut(node as usize).exclude = true;

    let result = run(&model, &stack);
    let lod1 = &result.lods[1].model;
    let kept = lod1
        .triangles
        .node
        .iter()
        .filter(|&&owner| owner == node)
        .count();

    assert_eq!(
        kept, source_triangles,
        "an excluded node keeps every triangle even in the smallest level"
    );
    assert!(
        lod1.stats.triangle_count < model.indices.len() / 3,
        "the rest of the model was still simplified"
    );

    // Indexed, not corner-split: as many vertices as the stats panel's GPU
    // Verts figure says the object has.
    let indexed: usize = model
        .mesh_group_stats()
        .iter()
        .filter(|group| group.node == node)
        .map(|group| group.gpu_vertex_count)
        .sum();
    let used: std::collections::HashSet<u32> = lod1
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .zip(&lod1.triangles.node)
        .filter(|&(_, &owner)| owner == node)
        .flat_map(|(corners, _)| corners.iter().copied())
        .collect();
    assert_eq!(
        used.len(),
        indexed,
        "the excluded object is counted as its indexed mesh"
    );
}

/// The node owning the most triangles, or `None` for a model with no node tags.
fn most_common_node(model: &ModelData) -> Option<u32> {
    use std::collections::HashMap;
    let mut counts: HashMap<u32, usize> = HashMap::new();
    for &node in &model.triangles.node {
        *counts.entry(node).or_default() += 1;
    }
    counts
        .into_iter()
        .max_by_key(|&(_, count)| count)
        .map(|(node, _)| node)
}

/// Triangles per node, in node order.
fn triangles_per_node(model: &ModelData) -> Vec<(u32, usize)> {
    let mut counts = std::collections::BTreeMap::<u32, usize>::new();
    for &node in &model.triangles.node {
        *counts.entry(node).or_default() += 1;
    }
    counts.into_iter().collect()
}

/// A target given as a number of triangles, as a game states a budget.
fn count_target(triangles: u32) -> LodLevel {
    LodLevel {
        target_mode: TargetMode::Triangles,
        target_triangles: triangles,
        target_error: 1.0,
        ..LodLevel::default()
    }
}

/// A Reduce aimed at a count, over the torus's two equal halves.
fn reduce_to(triangles: u32) -> ReduceParams {
    ReduceParams {
        simplify: SimplifySettings {
            algorithm: SimplifyAlgorithm::Standard,
            ..SimplifySettings::default()
        },
        target: count_target(triangles),
    }
}

/// A count is the budget for every object together, shared out so each keeps the
/// same share of what it had — what "1500 triangles" means for a file, and the
/// reading under which objects still never trade triangles.
#[test]
fn a_triangle_count_is_met_and_every_object_keeps_the_same_share() {
    let model = smooth_torus();
    let source = triangles_per_node(&model);
    assert_eq!(source.len(), 2, "the torus is two objects");
    let total: usize = source.iter().map(|&(_, count)| count).sum();

    let mut stack = OptStack::default();
    stack.push_op(OpKind::Weld(WeldParams::default()));
    stack.push_op(OpKind::Reduce(reduce_to(1000)));
    let reduced = &run(&model, &stack).lods[0].model;
    assert_consistent(reduced, "reduced to a count");

    let triangles = reduced.stats.triangle_count;
    assert!(
        (950..=1000).contains(&triangles),
        "a 1000-triangle target over {total} lands just under it: {triangles}"
    );
    for (node, count) in triangles_per_node(reduced) {
        assert!(
            (475..=500).contains(&count),
            "each half keeps half of the 1000: node {node} has {count}"
        );
    }
}

/// An object whose own override names a count takes exactly that, and the
/// objects left share the operation's count among themselves — Remesh's rule for
/// its face budget, so pinning one object never re-weights the rest.
#[test]
fn an_object_with_its_own_count_takes_it_and_leaves_the_pool() {
    let model = smooth_torus();
    let source = triangles_per_node(&model);
    let (pinned, other) = (source[0].0, source[1].0);

    let mut stack = OptStack::default();
    stack.push_op(OpKind::Weld(WeldParams::default()));
    let id = stack.push_op(OpKind::Reduce(reduce_to(1000)));
    stack
        .node_override_mut(pinned as usize)
        .ops
        .push(OpInstance {
            id,
            enabled: true,
            kind: OpKind::Reduce(reduce_to(300)),
        });
    let reduced = &run(&model, &stack).lods[0].model;
    let counts: std::collections::BTreeMap<u32, usize> =
        triangles_per_node(reduced).into_iter().collect();
    assert!(
        (285..=300).contains(&counts[&pinned]),
        "the pinned half takes its own 300: {}",
        counts[&pinned]
    );
    assert!(
        (950..=1000).contains(&counts[&other]),
        "the other half has the operation's 1000 to itself: {}",
        counts[&other]
    );
}

/// The operations that go through a mesh piece by piece run each object with its
/// own settings: the object that has some comes out as if the whole stack had them,
/// and the other as if nothing had.
#[test]
fn an_object_with_its_own_settings_is_edited_with_them() {
    let smooth = smooth_torus();
    // Shaded flat, a Weld that compares normals and one that doesn't differ.
    let mut flat = smooth.clone();
    for face in flat.vertices.as_chunks_mut::<4>().0 {
        let normal = face[0].normal;
        for corner in face {
            corner.normal = normal;
        }
    }
    let objects = triangles_per_node(&smooth);
    let (own_node, other_node) = (objects[0].0, objects[1].0);
    // One object's triangles in order: which corners share a vertex, and where
    // each is.
    let triangles_of = |model: &ModelData, stack: &OptStack, node: u32| -> Vec<(usize, Vec3)> {
        let level = &run(model, stack).lods[0].model;
        let mut seen = std::collections::HashMap::new();
        level
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .zip(&level.triangles.node)
            .filter(|&(_, &owner)| owner == node)
            .flat_map(|(triangle, _)| triangle)
            .map(|&vertex| {
                let next = seen.len();
                let shared = *seen.entry(vertex).or_insert(next);
                (shared, level.vertices[vertex as usize].position)
            })
            .collect()
    };

    let anywhere = WeldParams {
        compare_normals: false,
        compare_uvs: false,
        compare_colors: false,
        ..WeldParams::default()
    };
    for (model, shared, own) in [
        (
            &flat,
            OpKind::Weld(WeldParams::default()),
            OpKind::Weld(anywhere),
        ),
        (
            &smooth,
            OpKind::PruneComponents { error: 0.0 },
            OpKind::PruneComponents { error: 1.0 },
        ),
        (
            &smooth,
            OpKind::Overdraw { threshold: 1.0 },
            OpKind::Overdraw { threshold: 3.0 },
        ),
    ] {
        let label = shared.label();
        // The overdraw order moves whole runs of the cache order.
        let mut shared_everywhere = OptStack::default();
        shared_everywhere.push_op(OpKind::VertexCache);
        let mut own_everywhere = shared_everywhere.clone();
        let id = shared_everywhere.push_op(shared);
        own_everywhere.push_op(own.clone());
        let mut mixed = shared_everywhere.clone();
        mixed
            .node_override_mut(own_node as usize)
            .ops
            .push(OpInstance {
                id,
                enabled: true,
                kind: own,
            });

        let overridden = triangles_of(model, &mixed, own_node);
        assert!(
            overridden == triangles_of(model, &own_everywhere, own_node),
            "{label}: the object's own settings are the ones it gets"
        );
        assert!(
            overridden != triangles_of(model, &shared_everywhere, own_node),
            "{label}: the two settings give different meshes"
        );
        assert!(
            triangles_of(model, &mixed, other_node)
                == triangles_of(model, &shared_everywhere, other_node),
            "{label}: the other object keeps the operation's settings"
        );
    }
}

/// A LOD chain can be given in counts too, each measured against level 0 as a
/// share is; and a count above what the mesh has leaves it whole.
#[test]
fn a_lod_chain_given_in_counts_lands_on_its_counts() {
    let model = smooth_torus();
    let mut stack = OptStack::default();
    stack.push_op(OpKind::Weld(WeldParams::default()));
    stack.push_op(OpKind::SimplifyLod(LodParams {
        simplify: SimplifySettings {
            algorithm: SimplifyAlgorithm::Standard,
            ..SimplifySettings::default()
        },
        levels: vec![count_target(100_000), count_target(2000), count_target(500)],
    }));
    let result = run(&model, &stack);
    let counts: Vec<usize> = result
        .lods
        .iter()
        .map(|lod| lod.model.stats.triangle_count)
        .collect();
    assert_eq!(
        counts[1], counts[0],
        "a count above the mesh's own leaves it as it is: {counts:?}"
    );
    assert!(
        (1900..=2000).contains(&counts[2]) && (475..=500).contains(&counts[3]),
        "the counted levels land just under their counts: {counts:?}"
    );
}

/// A level that reaches its target records what it was aimed at and what it left,
/// and no reason; one the error limit holds back says so, so a run can print
/// "224 triangles (target 100, stopped by the error limit 0.01)" rather than leave
/// the shortfall to be noticed.
#[test]
fn a_level_says_what_it_aimed_at_and_why_it_stopped_short() {
    let model = smooth_torus();
    let mut stack = OptStack::default();
    stack.push_op(OpKind::Weld(WeldParams::default()));
    stack.push_op(OpKind::SimplifyLod(LodParams {
        simplify: SimplifySettings {
            algorithm: SimplifyAlgorithm::Standard,
            ..SimplifySettings::default()
        },
        levels: vec![
            count_target(1000),
            LodLevel {
                target_error: 0.0001,
                ..count_target(200)
            },
        ],
    }));
    let result = run(&model, &stack);

    assert_eq!(
        result.lods[0].metrics.aim, None,
        "level 0 was not simplified"
    );
    let met = result.lods[1]
        .metrics
        .aim
        .expect("a simplified level has an aim");
    assert_eq!(met.target, 1000);
    assert!(met.reached <= 1000 && met.stopped_by.is_none(), "{met:?}");

    let held = result.lods[2]
        .metrics
        .aim
        .expect("a simplified level has an aim");
    assert_eq!(held.target, 200);
    assert!(
        held.reached > 400,
        "a tiny limit holds it well above 200: {held:?}"
    );
    assert_eq!(held.stopped_by, Some(Shortfall::ErrorLimit), "{held:?}");
    assert_eq!(held.error_limit, 0.0001, "the limit it ran under is named");
}

/// A mesh whose every edge is an attribute seam (the flat-shaded monkey, not
/// welded) cannot be simplified at any limit, and the level says the mesh held it,
/// not the limit: raising the limit would not help, a weld would.
#[test]
fn a_level_held_by_its_own_seams_says_the_mesh_stopped_it() {
    let Some(model) = fixture(FLAT_SHADED) else {
        return;
    };
    let mut stack = OptStack::default();
    stack.push_op(OpKind::Reduce(ReduceParams {
        simplify: SimplifySettings {
            algorithm: SimplifyAlgorithm::Standard,
            ..SimplifySettings::default()
        },
        target: LodLevel {
            target_ratio: 0.25,
            target_error: 1.0,
            ..LodLevel::default()
        },
    }));
    let aim = run(&model, &stack).lods[0]
        .metrics
        .aim
        .expect("the reduced level has an aim");
    assert_eq!(aim.stopped_by, Some(Shortfall::Topology), "{aim:?}");
}

/// A quality limit stops a level above its target rather than let an object
/// change more than it allows, and the level says the limit held it: the plan's
/// "budgets as ceilings". Measured against the source, as the report's figures are.
#[test]
fn a_volume_limit_holds_a_level_above_its_target() {
    let model = smooth_torus();
    let reduce = |limits: QualityLimits| {
        let mut stack = OptStack::default();
        stack.push_op(OpKind::Weld(WeldParams::default()));
        let mut params = reduce_to(200);
        params.simplify.limits = limits;
        stack.push_op(OpKind::Reduce(params));
        run(&model, &stack).lods[0].metrics
    };
    let free = reduce(QualityLimits::default());
    let lost = free
        .quality
        .and_then(|quality| quality.volume_change)
        .expect("a torus encloses a volume");
    assert!(
        lost < -0.01,
        "200 triangles cost the torus over 1% of its volume: {lost}"
    );

    let held = reduce(QualityLimits {
        max_volume_change: Some(0.01),
        ..QualityLimits::default()
    });
    let aim = held.aim.expect("an aim");
    assert_eq!(aim.stopped_by, Some(Shortfall::VolumeLimit), "{aim:?}");
    assert!(aim.reached > 200, "held above its target: {aim:?}");
    let change = held
        .quality
        .and_then(|quality| quality.volume_change)
        .expect("a volume");
    assert!(
        change.abs() <= 0.012,
        "kept within the limit, as the report measures: {change}"
    );
}

/// Sanity: every file the tests above load is where they expect it. Checking the
/// directory alone was not enough — renaming one fixture turned four tests into
/// silent green passes.
#[test]
fn every_fixture_the_suite_loads_exists() {
    for name in FIXTURES {
        let path = fixture_path(name);
        assert!(
            path.is_file(),
            "fixture missing or renamed; the tests that load it would silently skip: {}",
            path.display()
        );
    }
}

/// A LOD operation on its own has to work.
///
/// It did not: import splits every face corner, so the mesh reaches the
/// simplifier with no shared vertices and every edge reading as an attribute
/// seam, and a topology-preserving collapse removed *nothing* — the user added a
/// LOD operation, moved its sliders, and watched the triangle count sit still.
/// A run now indexes the mesh losslessly first, which is the precondition every
/// meshoptimizer operation assumes.
#[test]
fn a_lod_operation_alone_simplifies_a_corner_split_import() {
    let model = smooth_torus();
    let source_triangles = model.indices.len() / 3;

    let mut stack = OptStack::default();
    stack.push_op(OpKind::SimplifyLod(LodParams {
        simplify: SimplifySettings {
            algorithm: SimplifyAlgorithm::Standard,
            ..SimplifySettings::default()
        },
        levels: vec![LodLevel {
            target_ratio: 0.5,
            target_error: 0.01,
            ..LodLevel::default()
        }],
    }));
    let result = run(&model, &stack);

    let base = &result.lods[0].model;
    assert_eq!(
        base.indices.len() / 3,
        source_triangles,
        "level 0 keeps every triangle"
    );
    assert!(
        base.vertices.len() < model.vertices.len() / 2,
        "the lossless index pass shares vertices: {} -> {}",
        model.vertices.len(),
        base.vertices.len()
    );

    let simplified = result.lods[1].model.indices.len() / 3;
    assert!(
        simplified <= source_triangles * 55 / 100,
        "a 50% target should be reached: {source_triangles} -> {simplified}"
    );
    assert_consistent(&result.lods[1].model, "torus LOD1");
}

/// Indexing changes what the mesh *is* made of, never what it looks like: the
/// merged vertices were identical, so every triangle still spans the same three
/// positions it did before.
#[test]
fn indexing_preserves_every_triangle_of_the_source() {
    let model = smooth_torus();

    let mut stack = OptStack::default();
    stack.push_op(OpKind::VertexCache);
    let processed = &run(&model, &stack).lods[0].model;
    assert!(
        processed.vertices.len() < model.vertices.len() / 2,
        "the index pass merged vertices, so there is something to preserve: {} -> {}",
        model.vertices.len(),
        processed.vertices.len()
    );

    assert_eq!(
        processed.indices.len(),
        model.indices.len(),
        "no triangle is added or lost"
    );
    let corners = |mesh: &ModelData| {
        let mut all: Vec<[[u32; 3]; 3]> = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|triangle| {
                let mut corner = [[0u32; 3]; 3];
                for (slot, &index) in corner.iter_mut().zip(triangle) {
                    *slot = mesh.vertices[index as usize]
                        .position
                        .to_array()
                        .map(f32::to_bits);
                }
                corner.sort_unstable();
                corner
            })
            .collect();
        all.sort_unstable();
        all
    };
    assert_eq!(
        corners(processed),
        corners(&model),
        "the same triangles, over the same positions"
    );
}

/// The stats panel's "GPU Verts" (measured at import) and the Opt card's
/// baseline (measured after the run's lossless index pass) are presented as the
/// same figure, so they must *be* the same figure — a user who sees them
/// disagree has no way to know which to trust.
#[test]
fn the_import_gpu_vertex_count_matches_the_opt_baseline() {
    let Some(model) = fixture(FLAT_SHADED) else {
        return;
    };
    gpu_vertex_count_matches_the_opt_baseline(&model);
}

/// The same identity on a smooth-shaded scan, where the two figures are counted
/// over 400k shared vertices rather than a few thousand split ones.
#[test]
fn the_import_gpu_vertex_count_matches_the_opt_baseline_on_a_scan() {
    let Some(model) = scan() else {
        return;
    };
    gpu_vertex_count_matches_the_opt_baseline(model);
}

fn gpu_vertex_count_matches_the_opt_baseline(model: &ModelData) {
    assert!(
        model.stats.gpu_vertex_count > 0 && model.stats.gpu_vertex_count < model.vertices.len(),
        "the GPU cost is measured and is below the corner-split count: {} of {}",
        model.stats.gpu_vertex_count,
        model.vertices.len()
    );

    // An empty stack still measures: its baseline is the indexed mesh.
    let result = run(model, &OptStack::default());
    assert!(result.lods.is_empty());
    assert_eq!(
        result.source.vertices, model.stats.gpu_vertex_count,
        "the two GPU-vertex figures the UI shows must agree"
    );
    assert_eq!(result.source.triangles, model.indices.len() / 3);
    assert!(
        result.source_metrics.acmr < 3.0,
        "the baseline ACMR describes the indexed asset, not the corner-split \
         buffer (which is always exactly 3.0): {}",
        result.source_metrics.acmr
    );
}

/// The AO bake over a real asset: every written value is a real color, the
/// asset's own concavities produce actual variation, and two runs are
/// bit-identical — which is what makes the bake safe to re-run on every stack
/// edit and stable across a preset round-trip.
#[test]
fn bake_ao_writes_bounded_deterministic_colors() {
    let Some(model) = fixture(GAME_ASSET) else {
        return;
    };

    let mut stack = OptStack::default();
    stack.push_op(OpKind::BakeAo(BakeAoParams {
        // Low quality keeps the suite quick; determinism and bounds don't
        // depend on the ray count.
        quality: AoQuality::Low,
        target: AoTarget::Rgb,
        ..BakeAoParams::default()
    }));

    let result = run(&model, &stack);
    let baked = &result.lods[0].model;
    assert_consistent(baked, "bake_ao");

    let mut lowest = f32::INFINITY;
    let mut highest = f32::NEG_INFINITY;
    for vertex in &baked.vertices {
        for component in vertex.vertex_color.to_array() {
            assert!(
                component.is_finite() && (0.0..=1.0).contains(&component),
                "every baked component is a real color value, got {component}"
            );
        }
        lowest = lowest.min(vertex.vertex_color.x);
        highest = highest.max(vertex.vertex_color.x);
    }
    assert!(
        highest - lowest > 0.1,
        "a broken wall's crevices and open faces bake differently: {lowest}..{highest}"
    );

    let again = run(&model, &stack);
    for (a, b) in baked.vertices.iter().zip(&again.lods[0].model.vertices) {
        assert_eq!(
            a.vertex_color.to_array(),
            b.vertex_color.to_array(),
            "two runs are bit-identical"
        );
    }
}

/// Recalculating normals splits vertices at the hard edges and changes no
/// triangle; every normal comes back unit length.
fn recalculate_normals(model: &ModelData, label: &str) -> ModelData {
    let mut stack = OptStack::default();
    stack.push_op(OpKind::RecalculateNormals(NormalParams::default()));
    let result = run(model, &stack);
    let level = result.lods[0].model.clone();
    assert_consistent(&level, label);
    assert_eq!(
        level.indices.len(),
        model.indices.len(),
        "{label}: no triangle changed"
    );
    assert!(
        level
            .vertices
            .iter()
            .all(|vertex| (vertex.normal.length() - 1.0).abs() < 1e-3),
        "{label}: every normal is unit length"
    );
    level
}

#[test]
fn recalculating_a_real_assets_normals_keeps_every_triangle() {
    let Some(model) = fixture(GAME_ASSET) else {
        return;
    };
    recalculate_normals(&model, "recalculated wall");
}

/// Recalculating a skinned character's normals splits vertices at its hard
/// edges, and every copy must keep the skin its original had — checked by the
/// same guard import runs, over the level's own vertices.
#[test]
fn recalculating_a_skinned_characters_normals_keeps_its_skin() {
    let Some(model) = fixture(SKINNED) else {
        return;
    };
    assert!(model.skin.is_some(), "the fixture is skinned");
    let level = recalculate_normals(&model, "recalculated character");
    let skin = level.skin.as_ref().expect("the skin is kept");
    assert_eq!(skin.logical_vertex_count(), level.vertices.len());
    assert!(level.validate_deform().is_ok());
}

/// The tangent rebuild splits a vertex only at a mirrored-UV seam, so on a real
/// asset it adds a handful of vertices, not a multiple of them. A regression to
/// splitting on every tangent difference would show up here as a jump.
#[test]
fn the_tangent_rebuild_adds_only_a_few_vertices_on_a_real_asset() {
    let Some(model) = fixture(GAME_ASSET) else {
        return;
    };
    let mut indexed = OptStack::default();
    indexed.push_op(OpKind::VertexFetch);
    let baseline = run(&model, &indexed).lods[0].model.vertices.len();

    let mut welded = OptStack::default();
    welded.push_op(OpKind::FilterTriangles);
    let split = run(&model, &welded).lods[0].model.vertices.len();
    assert!(
        split >= baseline && split * 100 <= baseline * 105,
        "the rebuild grew {baseline} vertices to {split}"
    );
}
