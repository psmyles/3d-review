//! The same input and settings give the same bytes: on every run, at any thread
//! count, and on every OS (D27).
//!
//! `optimize` runs over the committed fixtures, through stacks that between them
//! hold every operation there is, and over the glb fixture written as glb, cut at
//! its CAD faces. Every file written is hashed against `determinism.sha256`, which
//! was recorded on another OS. A mismatch means this OS's compiler or maths library
//! rounds something differently from the one that recorded it, and names the files
//! it shows in.
//!
//! Every file is written as if by [`WRITTEN_VERSION`], so a release, which
//! changes the version the files carry, changes no hash.
//!
//! `REVIEW_RECORD_HASHES=1` rewrites the file instead of checking it. Do that
//! only for a change that is *meant* to change the output, say so in the commit,
//! and check the new hashes on the other OS before relying on them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use review_optimize::{
    BakeAoParams, BakeSource, BakeWearParams, HullParams, LodLevel, LodParams, NormalParams,
    NormalWeighting, OpKind, OptStack, QualityLimits, ReduceParams, RemeshParams, RemeshTopology,
    ShrinkwrapMethod, ShrinkwrapParams, SimplifyAlgorithm, SimplifyFlags, SimplifySettings,
    UnwrapParams, WeldParams, preset,
};
use sha2::{Digest, Sha256};

const BINARY: &str = env!("CARGO_BIN_EXE_review3d-cli");

/// Relative to the repository root. All of them are committed, so none skips.
const FIXTURES: &[&str] = &[
    "assets/test_models/meter_cube.fbx",
    "assets/test_models/monkey.fbx",
    "assets/test_models/SM_Wall_Break_4x3m.fbx",
];

const EXPECTED: &str = "tests/determinism.sha256";

/// The version every file written here says made it (`REVIEW_WRITTEN_VERSION`):
/// the glb's `generator` and the FBX's application version. Otherwise each
/// release would change every hash. 0.9.4 is the version the hashes were
/// recorded with; any value works, as long as recording and checking use the
/// same one.
const WRITTEN_VERSION: &str = "0.9.4";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The glb fixture (`make_hierarchy_glb.py`): two materials, a 16-bit palette
/// colour and an integer `_CAD_FACE`, as Blender writes them.
const GLB: &[&str] = &["assets/test_models/hierarchy.glb"];

/// The stacks, by name, with the models each runs on and the options beside
/// the preset. Each name is the folder its files are hashed under, so renaming
/// one is a change to the expected file.
fn stacks() -> Vec<(&'static str, OptStack, Vec<&'static str>, Vec<&'static str>)> {
    // What a game-ready chain does: weld, cut to a budget evening the triangles
    // out, re-derive the normals, a LOD chain, bake AO into the vertex colour,
    // then the three reorders.
    let mut chain = OptStack::default();
    chain.push_op(OpKind::Weld(WeldParams::default()));
    chain.push_op(OpKind::Reduce(ReduceParams {
        simplify: SimplifySettings {
            flags: SimplifyFlags {
                regularize: true,
                ..SimplifyFlags::default()
            },
            ..SimplifySettings::default()
        },
        target: LodLevel {
            target_ratio: 0.25,
            ..LodLevel::default()
        },
    }));
    chain.push_op(OpKind::RecalculateNormals(NormalParams::default()));
    chain.push_op(OpKind::SimplifyLod(LodParams {
        levels: vec![
            LodLevel {
                target_ratio: 0.5,
                ..LodLevel::default()
            },
            LodLevel {
                target_ratio: 0.25,
                target_error: 1.0,
                ..LodLevel::default()
            },
        ],
        ..LodParams::default()
    }));
    chain.push_op(OpKind::BakeAo(BakeAoParams::default()));
    chain.push_op(OpKind::VertexCache);
    chain.push_op(OpKind::Overdraw { threshold: 1.05 });
    chain.push_op(OpKind::VertexFetch);

    // The two rebuilds, which are this repository's own parallel code: a closed
    // shell, then retopology of it. Not over the wall, whose 94 separate pieces
    // each get a shell of their own: two minutes in a debug build, and nothing
    // the monkey and the cube do not already cover.
    let mut rebuild = OptStack::default();
    rebuild.push_op(OpKind::Shrinkwrap(ShrinkwrapParams::default()));
    rebuild.push_op(OpKind::Remesh(RemeshParams::default()));

    // The glb run's chain also unwraps every level into CAD-face islands, the
    // xatlas and as-rigid-as-possible paths among them, and bakes edge wear.
    let mut glb_chain = OptStack::default();
    for op in &chain.ops {
        glb_chain.push_op(op.kind.clone());
        if matches!(op.kind, OpKind::SimplifyLod(_)) {
            glb_chain.push_op(OpKind::Unwrap(UnwrapParams::cad_islands("_CAD_FACE")));
        }
        if matches!(op.kind, OpKind::BakeAo(_)) {
            glb_chain.push_op(OpKind::BakeWear(BakeWearParams::default()));
        }
    }

    // A fresh atlas with no seams given: xatlas's charts merged back by this
    // repository's LSCM and as-rigid-as-possible flattening, then packed.
    let mut unwrap = OptStack::default();
    unwrap.push_op(OpKind::Unwrap(UnwrapParams {
        reference_set: None,
        ..UnwrapParams::default()
    }));

    // What a scan or a kitbash is cleaned up with: loose bits dropped, a budget the
    // quality limits hold back, normals weighted the other way, and both bakes
    // taken from the original and carried to each level.
    let mut clean = OptStack::default();
    // Normals out of the weld: these models are flat shaded, and a simplifier
    // cannot collapse an edge that is a seam on both sides.
    clean.push_op(OpKind::Weld(WeldParams {
        compare_normals: false,
        ..WeldParams::default()
    }));
    clean.push_op(OpKind::FilterTriangles);
    clean.push_op(OpKind::PruneComponents { error: 0.02 });
    clean.push_op(OpKind::Reduce(ReduceParams {
        simplify: SimplifySettings {
            limits: QualityLimits {
                max_volume_change: Some(0.02),
                max_distance: Some(0.01),
            },
            ..SimplifySettings::default()
        },
        target: LodLevel {
            target_ratio: 0.1,
            target_error: 1.0,
            ..LodLevel::default()
        },
    }));
    clean.push_op(OpKind::RecalculateNormals(NormalParams {
        weighting: NormalWeighting::AreaAndAngle,
        ..NormalParams::default()
    }));
    clean.push_op(OpKind::SimplifyLod(LodParams {
        simplify: SimplifySettings {
            algorithm: SimplifyAlgorithm::Sloppy,
            ..SimplifySettings::default()
        },
        levels: vec![LodLevel {
            target_error: 1.0,
            ..LodLevel::default()
        }],
    }));
    clean.push_op(OpKind::BakeAo(BakeAoParams {
        source: BakeSource::Original,
        ..BakeAoParams::default()
    }));
    clean.push_op(OpKind::BakeWear(BakeWearParams {
        source: BakeSource::Original,
        ..BakeWearParams::default()
    }));

    // The other shell and the other topology: meshoptimizer's voxel remesher, then
    // quads over it.
    let mut voxel = OptStack::default();
    voxel.push_op(OpKind::Shrinkwrap(ShrinkwrapParams {
        method: ShrinkwrapMethod::Voxel,
        ..ShrinkwrapParams::default()
    }));
    voxel.push_op(OpKind::Remesh(RemeshParams {
        topology: RemeshTopology::Quads,
        ..RemeshParams::default()
    }));

    // A convex collision mesh for every object.
    let mut hull = OptStack::default();
    hull.push_op(OpKind::ConvexHull(HullParams {
        objects: vec!["*".to_owned()],
        ..HullParams::default()
    }));

    let rebuildable = vec![
        "assets/test_models/meter_cube.fbx",
        "assets/test_models/monkey.fbx",
    ];
    // The two with enough triangles to lose some.
    let reducible = vec![
        "assets/test_models/monkey.fbx",
        "assets/test_models/SM_Wall_Break_4x3m.fbx",
    ];
    vec![
        ("chain", chain, FIXTURES.to_vec(), Vec::new()),
        ("rebuild", rebuild, rebuildable.clone(), Vec::new()),
        ("clean", clean, reducible.clone(), Vec::new()),
        ("voxel", voxel, rebuildable, Vec::new()),
        ("hull", hull, FIXTURES.to_vec(), Vec::new()),
        // The glb writer, and custom attributes through every operation.
        ("glb", glb_chain, GLB.to_vec(), vec!["--format", "glb"]),
        ("unwrap", unwrap, reducible, Vec::new()),
    ]
}

/// `<stack>/<file>` -> SHA-256 hex of every file `optimize` wrote.
fn hash_outputs(scratch: &Path) -> BTreeMap<String, String> {
    let mut hashes = BTreeMap::new();
    for (name, stack, models, options) in stacks() {
        let preset_path = scratch.join(format!("{name}.json"));
        std::fs::write(
            &preset_path,
            preset::to_json(&stack).expect("the preset serializes"),
        )
        .expect("write the preset");
        let out = scratch.join(name);
        let output = Command::new(BINARY)
            .current_dir(repo())
            .env("REVIEW_WRITTEN_VERSION", WRITTEN_VERSION)
            .arg("optimize")
            .args(models)
            .args(["--progress-bar", "off", "--packaging", "file-per-lod"])
            .args(options)
            .arg("--preset")
            .arg(&preset_path)
            .arg("--out")
            .arg(&out)
            .output()
            .expect("the binary runs");
        assert!(
            output.status.success(),
            "optimize with the {name} stack failed:\n{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        for entry in std::fs::read_dir(&out).expect("the output folder") {
            let path = entry.expect("a folder entry").path();
            let file = path.file_name().unwrap().to_string_lossy().into_owned();
            let digest = Sha256::digest(std::fs::read(&path).expect("read an output"));
            let hex = digest.iter().map(|byte| format!("{byte:02x}")).collect();
            hashes.insert(format!("{name}/{file}"), hex);
        }
    }
    hashes
}

/// An operation in none of the stacks would be one whose bytes nothing here
/// checks.
#[test]
fn every_operation_is_in_one_of_the_stacks() {
    let held: Vec<OpKind> = stacks()
        .into_iter()
        .flat_map(|(_, stack, _, _)| stack.ops)
        .map(|op| op.kind)
        .collect();
    for make in OpKind::ALL {
        let kind = make();
        assert!(
            held.iter()
                .any(|held| std::mem::discriminant(held) == std::mem::discriminant(&kind)),
            "no stack has {}",
            kind.label()
        );
    }
}

#[test]
fn the_same_input_and_settings_write_the_same_bytes_on_every_os() {
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cli-determinism");
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).expect("scratch folder");
    let hashes = hash_outputs(&scratch);
    assert!(!hashes.is_empty(), "optimize wrote nothing");

    let expected_path = Path::new(env!("CARGO_MANIFEST_DIR")).join(EXPECTED);
    if std::env::var_os("REVIEW_RECORD_HASHES").is_some_and(|value| value != "0") {
        let mut text = String::from(
            "# SHA-256 of every file tests/determinism.rs makes `optimize` write.\n\
             # Recorded on one OS, checked on every other; see that file before\n\
             # rewriting this one.\n",
        );
        for (file, hex) in &hashes {
            text.push_str(&format!("{hex}  {file}\n"));
        }
        std::fs::write(&expected_path, text).expect("record the hashes");
        return;
    }

    let text = std::fs::read_to_string(&expected_path).unwrap_or_else(|error| {
        panic!(
            "no expected hashes at {} ({error}); record them with REVIEW_RECORD_HASHES=1",
            expected_path.display()
        )
    });
    let expected: BTreeMap<String, String> = text
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .map(|line| {
            let (hex, file) = line.split_once("  ").expect("`<hex>  <file>` lines");
            (file.to_owned(), hex.to_owned())
        })
        .collect();

    let mut problems = Vec::new();
    for (file, hex) in &expected {
        match hashes.get(file) {
            None => problems.push(format!("{file}: expected, not written")),
            Some(actual) if actual != hex => problems.push(format!("{file}: different bytes")),
            Some(_) => {}
        }
    }
    for file in hashes.keys().filter(|file| !expected.contains_key(*file)) {
        problems.push(format!("{file}: written, not expected"));
    }
    assert!(
        problems.is_empty(),
        "{} of {} outputs differ from the recorded ones (kept in {} for comparison):\n  {}",
        problems.len(),
        expected.len(),
        scratch.display(),
        problems.join("\n  ")
    );
}
