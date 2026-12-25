//! The render engine as `review3d-cli render` drives it: started, given a job, and
//! judged by the events it answers with and the pictures it writes.
//!
//! The tests that draw take the graphics device this machine has.
//! `REVIEW_GPU_TESTS=require` makes having none a failure and `skip` leaves them out,
//! as for `review-render`'s own (`crates/render/tests/gpu.rs`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use review_batch::load::load;
use review_batch::outputs::IfExists;
use review_batch::render::{Asked, Drawing, Event, Frame, Job, Level, Look, Stack, VERSION};
use review_batch::stack::Target;
use review_optimize::preset::to_json;
use review_optimize::{NodeOverride, OpKind, OptStack, ReduceParams};
use serde_json::Value;

const ENGINE: &str = env!("CARGO_BIN_EXE_review3d-render");

fn fixture(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/test_models")
        .join(name);
    assert!(path.is_file(), "{} is a fixture", path.display());
    path
}

/// A fresh folder for one test.
fn scratch(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("engine-{name}"));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("scratch folder");
    folder
}

fn asked(path: &Path) -> Asked {
    Asked {
        path: path.to_path_buf(),
        name: path.file_name().expect("a name").display().to_string(),
        stack: None,
        level: Level::Whole,
    }
}

/// Run the engine on `sent`, as the CLI does.
fn start(sent: &[u8]) -> Output {
    let mut engine = Command::new(ENGINE)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the engine starts");
    let mut stdin = engine.stdin.take().expect("a pipe");
    stdin.write_all(sent).expect("the engine reads its job");
    drop(stdin);
    engine.wait_with_output().expect("the engine ends")
}

/// Every event of a run, its opening one checked and taken off.
fn events(job: &Job) -> Vec<Event> {
    let output = start(&serde_json::to_vec(job).expect("a job is JSON"));
    assert!(output.status.success());
    let answer = String::from_utf8(output.stdout).expect("events are UTF-8");
    let mut events = answer
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|_| panic!("an event: {line}")));
    assert_eq!(events.next(), Some(Event::Started { version: VERSION }));
    events.collect()
}

/// The events of a run that draws, or `None` (and the test skips) where there is
/// nothing to draw with.
fn drawn(models: Vec<Asked>, drawing: Drawing) -> Option<Vec<Event>> {
    let asked_for = std::env::var("REVIEW_GPU_TESTS").ok();
    if asked_for.as_deref() == Some("skip") {
        eprintln!("skipped: REVIEW_GPU_TESTS says so");
        return None;
    }
    let events = events(&Job {
        version: VERSION,
        models,
        inspect: false,
        drawing: Some(drawing),
    });
    if let [Event::Stopped(problem)] = &events[..] {
        assert_ne!(asked_for.as_deref(), Some("require"), "{problem}");
        eprintln!("skipped: {problem}");
        return None;
    }
    assert_eq!(events.last(), Some(&Event::Finished));
    Some(events)
}

/// A run that measures and draws nothing, which needs no graphics device.
fn measured(models: Vec<Asked>, inspect: bool) -> Vec<Event> {
    events(&Job {
        version: VERSION,
        models,
        inspect,
        drawing: None,
    })
}

/// Every model's subjects, in order, from what its report entry is given.
fn subjects(events: &[Event]) -> Vec<Value> {
    let sets = events.iter().filter_map(|event| match event {
        Event::Set(key, Value::Array(subjects)) if key == "subjects" => Some(subjects.clone()),
        _ => None,
    });
    sets.flatten().collect()
}

/// What each model came to, `Ok` or the problem.
fn came_to(events: &[Event]) -> Vec<Result<(), &str>> {
    let ends = events.iter().filter_map(|event| match event {
        Event::Done => Some(Ok(())),
        Event::Failed(problem) => Some(Err(problem.as_str())),
        _ => None,
    });
    ends.collect()
}

/// The CLI looks for `review3d-render` beside itself (`crates/cli/src/render/engine.rs`),
/// in a checkout's `target` folder as in an install, so that is what every build has to
/// make. Someone who finds it there and runs it is told what to run instead.
#[test]
fn started_by_hand_it_names_the_command_to_run() {
    let by_hand = Command::new(ENGINE).arg("--help").output();
    for output in [by_hand.expect("the engine runs"), start(b"no job at all")] {
        assert_eq!(output.status.code(), Some(2));
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(said.contains("review3d-cli render"), "{said}");
        assert!(output.stdout.is_empty());
    }
}

/// A CLI of another version hears which one this is, and nothing else happens.
#[test]
fn a_job_of_another_version_is_not_guessed_at() {
    let output = start(br#"{"version": 0, "models": "?"}"#);
    let answer = String::from_utf8(output.stdout).expect("events are UTF-8");
    let started: Vec<Event> = answer
        .lines()
        .map(|line| serde_json::from_str(line).expect("an event"))
        .collect();
    assert_eq!(started, [Event::Started { version: VERSION }]);
}

/// A model that can't be opened costs itself, wherever it is in the list, and the
/// others are numbered as if it had not been there.
#[test]
fn a_broken_model_stops_no_other() {
    let broken = scratch("broken").join("broken.fbx");
    std::fs::write(&broken, "not a model").expect("a file");
    let (cube, monkey) = (fixture("meter_cube.fbx"), fixture("monkey.fbx"));
    let events = measured(vec![asked(&broken), asked(&cube), asked(&monkey)], false);
    let ends = came_to(&events);
    assert!(matches!(ends[..], [Err(_), Ok(()), Ok(())]), "{ends:?}");
    let subjects = subjects(&events);
    let numbers: Vec<_> = subjects.iter().map(|subject| &subject["index"]).collect();
    assert_eq!(numbers, [0, 1]);
    assert_eq!(subjects[0]["triangles"], 12);
    assert_eq!(
        subjects[0]["bounds_m"]["size"],
        serde_json::json!([1.0, 1.0, 1.0])
    );
    assert_eq!(events.last(), Some(&Event::Finished));
}

/// What `--inspect` measures against has to be there, and not be the only one.
#[test]
fn measuring_against_a_first_model_that_is_not_there_is_a_problem() {
    let cube = fixture("meter_cube.fbx");
    let gone = cube.with_file_name("gone.fbx");
    for models in [vec![asked(&gone), asked(&cube)], vec![asked(&cube)]] {
        let events = measured(models, true);
        let problems = events
            .iter()
            .filter(|event| matches!(event, Event::Problem(_)));
        assert_eq!(problems.count(), 1, "{events:?}");
    }
    let events = measured(vec![asked(&cube), asked(&cube)], true);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, Event::Problem(_)))
    );
    let subjects = subjects(&events);
    assert_eq!(subjects[0]["inspection"], Value::Null);
    let measured = &subjects[1]["inspection"];
    assert_eq!(measured["on_a_position_percent"], 100.0);
    assert_eq!(measured["kept_normal_degrees"]["max"], 0.0);
}

#[test]
fn a_level_that_is_not_there_is_said() {
    let cube = fixture("meter_cube.fbx");
    let level = |level| Asked {
        level,
        ..asked(&cube)
    };
    let events = measured(vec![level(Level::One(3)), level(Level::Each)], false);
    let ends = came_to(&events);
    assert!(
        matches!(ends[..], [Err(problem), Ok(())] if problem.contains("LOD3")),
        "{ends:?}"
    );
}

/// What the import could not read as it is meant is said of the model, as every other
/// command says it.
#[test]
fn what_an_import_leaves_out_is_said() {
    let folder = scratch("warning");
    let corners: Vec<u8> = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    std::fs::write(folder.join("lines.bin"), corners).expect("a file");
    let primitive =
        |mode: u32| serde_json::json!({ "attributes": { "POSITION": 0 }, "mode": mode });
    let gltf = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0 }],
        // Triangles, and lines, which are not drawn.
        "meshes": [{ "primitives": [primitive(4), primitive(1)] }],
        "buffers": [{ "uri": "lines.bin", "byteLength": 36 }],
        "bufferViews": [{ "buffer": 0, "byteLength": 36 }],
        "accessors": [{
            "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
            "min": [0, 0, 0], "max": [1, 1, 0],
        }],
    });
    let path = folder.join("lines.gltf");
    std::fs::write(&path, gltf.to_string()).expect("a file");
    let events = measured(vec![asked(&path)], false);
    assert_eq!(came_to(&events), [Ok(())]);
    let warnings = events
        .iter()
        .filter(|event| matches!(event, Event::Warn(_)))
        .count();
    assert_eq!(warnings, 1, "{events:?}");
}

/// A preset's per-object settings name objects of the model it was saved from. They are
/// matched to this one's by name, not by where they stood in the other.
#[test]
fn a_presets_settings_for_an_object_find_it_by_its_name() {
    let path = fixture("hierarchy.glb");
    let model = load(&path, &|_| {}).expect("the fixture loads").model;
    let part = &model.mesh_group_stats()[0];

    let folder = scratch("preset");
    let reduced = |name: &str, overrides: Vec<NodeOverride>| {
        let mut stack = OptStack::default();
        let mut reduce = ReduceParams::default();
        reduce.target.target_ratio = 0.3;
        reduce.target.target_error = 1.0;
        stack.push_op(OpKind::Reduce(reduce));
        stack.overrides = overrides;
        let preset = folder.join(name);
        std::fs::write(&preset, to_json(&stack).expect("a preset")).expect("a file");
        Asked {
            stack: Some(Stack::Preset(preset)),
            ..asked(&path)
        }
    };
    // Saved from a bigger model, whose part of this name stood past the last of these.
    let kept = NodeOverride {
        node: model.nodes.len(),
        name: model.nodes[part.node as usize].name.clone(),
        exclude: true,
        ..NodeOverride::default()
    };
    let models = vec![
        reduced("every.json", Vec::new()),
        reduced("but-one.json", vec![kept]),
    ];
    let subjects = subjects(&measured(models, false));
    let triangles = |subject: usize| subjects[subject]["triangles"].as_u64().expect("a count");
    let whole = part.triangle_count as u64;
    assert!(triangles(0) < whole * 2, "every part was reduced");
    assert!(
        triangles(1) > triangles(0) + whole / 2,
        "all but one were: {} and {}",
        triangles(0),
        triangles(1)
    );
}

/// A marked part shows, with no animation to go with it; and what is drawn over the
/// models is no part of what `--compare` measures of them.
#[test]
fn what_is_drawn_over_the_models_is_seen_and_not_measured() {
    let path = fixture("monkey.fbx");
    let nodes = load(&path, &|_| {}).expect("the fixture loads").model.nodes;
    let part = nodes.iter().find(|node| node.mesh_part.is_some());
    let whole = asked(&path);
    let reduced = Asked {
        stack: Some(Stack::Lods(vec![Target::Share(0.3)], Some(1.0))),
        level: Level::One(1),
        ..whole.clone()
    };
    let run = |name: &str, drawing: Drawing| {
        let drawing = Drawing {
            out: scratch(name),
            looks: vec![Look::Matte],
            compare: true,
            size: (160, 120),
            ..drawing
        };
        let events = drawn(vec![whole.clone(), reduced.clone()], drawing.clone())?;
        let comparison = subjects(&events)[1]["comparison"].clone();
        assert!(comparison.is_object(), "{comparison}");
        let sheet = image::open(drawing.sheet("matte", 1)).expect("a sheet");
        Some((comparison, sheet.into_rgba8()))
    };
    let marked = Drawing {
        select: vec![part.expect("a part").name.clone()],
        ..Drawing::default()
    };
    let more = Drawing {
        grid: true,
        skeleton: true,
        ..marked.clone()
    };
    let Some((measured, plain)) = run("plain", Drawing::default()) else {
        return;
    };
    let (measured_marked, marked) = run("marked", marked).expect("it drew before");
    assert!(marked != plain, "the part is marked");
    assert_eq!(measured_marked, measured);
    assert_eq!(run("more", more).expect("it drew before").0, measured);
}

/// Every model that can be drawn is on the sheet, and one that can't costs itself: the
/// others' rows are there, and its own is not.
#[test]
fn a_sheet_has_a_row_for_every_model_that_can_be_drawn() {
    let folder = scratch("sheet");
    let broken = folder.join("broken.fbx");
    std::fs::write(&broken, "not a model").expect("a file");
    let drawing = Drawing {
        out: folder.join("out"),
        looks: vec![Look::Matte, Look::Wire],
        singles: true,
        size: (64, 48),
        ..Drawing::default()
    };
    let models = ["meter_cube.fbx", "monkey.fbx"].map(|name| asked(&fixture(name)));
    let [cube, monkey] = models;
    for (frame, held) in [(Frame::All, "all"), (Frame::Each, "each")] {
        let drawing = Drawing {
            frame,
            name: held.to_owned(),
            ..drawing.clone()
        };
        let models = vec![cube.clone(), asked(&broken), monkey.clone()];
        let Some(events) = drawn(models, drawing.clone()) else {
            return;
        };
        let ends = came_to(&events);
        assert!(matches!(ends[..], [Ok(()), Err(_), Ok(())]), "{ends:?}");
        let pictures: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                Event::Picture(picture) => Some(picture),
                _ => None,
            })
            .collect();
        let sheets: Vec<_> = pictures.iter().filter(|one| one.view.is_none()).collect();
        assert_eq!(sheets.len(), 2, "one for each look");
        assert_eq!(pictures.len(), 2 + 2 * 2 * 2, "and every view by itself");
        for (sheet, look) in sheets.iter().zip(&drawing.looks) {
            assert_eq!(sheet.subjects, [0, 1]);
            assert_eq!(sheet.file, drawing.sheet(look.name(), 1));
        }
        for picture in &pictures {
            let image = image::open(&picture.file).expect("a picture").into_rgba8();
            let colors: std::collections::HashSet<_> = image.pixels().collect();
            assert!(colors.len() > 1, "{} is empty", picture.file.display());
            if picture.view.is_some() {
                assert_eq!(image.dimensions(), drawing.size);
            }
        }
    }
}

/// Every file is asked about as it is written: the CLI has seen to the sheets before
/// the engine starts, but not to these.
#[test]
fn a_picture_that_is_there_already_is_left_unless_it_may_be_replaced() {
    let out = scratch("there");
    let drawing = |if_exists| Drawing {
        out: out.clone(),
        looks: vec![Look::Matte],
        singles: true,
        size: (32, 32),
        if_exists,
        ..Drawing::default()
    };
    let there = drawing(IfExists::Fail).single(Look::Matte, 0, 1);
    let cube = asked(&fixture("meter_cube.fbx"));
    let mine = || std::fs::write(&there, "mine").expect("a file");
    let untouched = || std::fs::read(&there).expect("still there") == b"mine";
    let draw = |if_exists| {
        mine();
        let _ = std::fs::remove_file(drawing(if_exists).sheet("matte", 1));
        drawn(vec![cube.clone()], drawing(if_exists))
    };
    let Some(events) = draw(IfExists::Fail) else {
        return;
    };
    assert!(matches!(came_to(&events)[..], [Err(_)]), "{events:?}");
    assert!(untouched());
    // Its other pictures are still to be had.
    let events = draw(IfExists::Skip).expect("it drew before");
    assert_eq!(came_to(&events), [Ok(())]);
    assert!(untouched() && drawing(IfExists::Skip).sheet("matte", 1).is_file());
    let events = draw(IfExists::Replace).expect("it drew before");
    assert_eq!(came_to(&events), [Ok(())]);
    assert!(!untouched());
}

/// A sheet stops at a size that can still be opened, and the rows go on in the next.
#[test]
fn a_sheet_that_is_full_goes_on_in_another() {
    let drawing = Drawing {
        out: scratch("full"),
        looks: vec![Look::Matte],
        views: Drawing::default().views[..1].to_vec(),
        size: (16, 8192),
        ..Drawing::default()
    };
    let cube = asked(&fixture("meter_cube.fbx"));
    let Some(events) = drawn(vec![cube.clone(), cube], drawing.clone()) else {
        return;
    };
    let sheets: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::Picture(picture) => Some((picture.file.clone(), picture.subjects.clone())),
            _ => None,
        })
        .collect();
    let on = |number: usize| (drawing.sheet("matte", number), vec![number - 1]);
    assert_eq!(sheets, [on(1), on(2)]);
}
