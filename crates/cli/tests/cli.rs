//! The console tool as a caller sees it: the binary run with a command line,
//! judged by its exit status, what it prints and the report it writes.
//!
//! This is the contract Launcher and any script are written against
//! (`docs/cli.md`), so each test pins one clause of it. The model tests skip
//! themselves when the fixture is absent; everything else needs nothing.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use asset_rules::catalog::Catalog;
use asset_rules::git::Repo;
use asset_rules::results::{
    FileResult, Results, Severity as FindingSeverity, Status as FileStatus,
};
use asset_rules::rules::{FileMatch, Mode, NoProperties, RulesRepo};
use review_audit::profile::{Engine, envelope};
use review_audit::{AuditProfile, RuleId};
use review_batch::starters::STARTERS;
use review_optimize::preset::to_json;
use review_optimize::{OpKind, OptStack, ReduceParams};
use serde_json::{Map, Value, json};

const BINARY: &str = env!("CARGO_BIN_EXE_review3d-cli");

fn run(args: &[&str]) -> Output {
    Command::new(BINARY)
        .args(args)
        .output()
        .expect("the binary runs")
}

fn run_in(folder: &Path, args: &[&str]) -> Output {
    Command::new(BINARY)
        .args(args)
        .current_dir(folder)
        .output()
        .expect("the binary runs")
}

fn status(output: &Output) -> i32 {
    output.status.code().expect("exited, not killed")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// A fresh folder for one test.
fn scratch(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-{name}"));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("scratch folder");
    folder
}

/// A small real model, or `None` (and the test skips) without the fixtures.
fn cube() -> Option<PathBuf> {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/test_models/meter_cube.fbx");
    path.is_file().then_some(path)
}

fn report(path: &Path) -> Value {
    let text = std::fs::read_to_string(path).expect("a report was written");
    serde_json::from_str(&text).expect("the report is JSON")
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a UTF-8 path")
}

/// Several models are worked on at once, and what is said, reported and listed
/// reads as if they had been done one after another. The first one here takes far
/// longer than all the rest.
#[test]
fn models_worked_on_at_once_are_said_and_reported_in_their_order() {
    let Some(cube) = cube() else { return };
    let folder = scratch("at-once");
    let mut models = vec![cube.with_file_name("Triceratops.fbx")];
    for name in ["d", "c", "b", "a"] {
        let copy = folder.join(format!("{name}.fbx"));
        std::fs::copy(&cube, &copy).expect("a copy of the cube");
        models.push(copy);
    }
    let out = folder.join("out");
    let report_path = folder.join("report.json");
    let mut line = vec!["optimize", "--lods", "50%", "--out", text(&out)];
    line.extend(["--report", text(&report_path)]);
    line.extend(models.iter().map(|model| text(model)));
    let output = run(&line);
    assert_eq!(status(&output), 0, "{}", stdout(&output));

    let wrote = |model: &PathBuf| {
        let name = model.file_name().expect("a name");
        out.join(name).display().to_string()
    };
    let said = stdout(&output);
    let mut lines = said.lines().skip(1);
    for (index, model) in models.iter().enumerate() {
        let heading = format!("[{}/5] {}", index + 1, model.display());
        assert_eq!(lines.next(), Some(heading.as_str()), "{said}");
        for start in ["  LOD0: ", "  LOD1: "] {
            let level = lines.next().unwrap_or_default();
            assert!(level.starts_with(start), "{level}: {said}");
        }
        let written = format!("  Wrote {}", wrote(model));
        assert_eq!(lines.next(), Some(written.as_str()), "{said}");
    }
    assert!(lines.next().is_some_and(|done| done.starts_with("Done: 5")));

    let report = report(&report_path);
    let files: Vec<&str> = report["results"]
        .as_array()
        .expect("results")
        .iter()
        .filter_map(|result| result["file"].as_str())
        .collect();
    assert_eq!(files, models.iter().map(|m| text(m)).collect::<Vec<_>>());
    let outputs: Vec<String> = models.iter().map(wrote).collect();
    assert_eq!(report["outputs"], json!(outputs));
}

/// A whole set of parts in one call: each line of a `--jobs` list is a model with
/// its own target and folder, on top of the command line's options; and a line
/// that cannot be followed stops the run before any model is read, naming it.
#[test]
fn a_jobs_list_runs_each_model_with_its_own_options() {
    let Some(cube) = cube() else { return };
    let folder = scratch("jobs");
    let jobs = folder.join("jobs.txt");
    let report_path = folder.join("report.json");
    std::fs::write(
        &jobs,
        format!(
            "# two jobs\n\n\"{cube}\" --suffix _a\n\"{cube}\" --suffix _b --out \"{}\"\n",
            folder.join("b").display(),
            cube = cube.display()
        ),
    )
    .expect("a job list");
    let output = run(&[
        "optimize",
        "--jobs",
        text(&jobs),
        "--out",
        text(&folder.join("a")),
        "--reduce",
        "0.5",
        "--report",
        text(&report_path),
    ]);
    assert_eq!(
        status(&output),
        0,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        folder.join("a/meter_cube_a.fbx").is_file(),
        "the command line's --out"
    );
    assert!(
        folder.join("b/meter_cube_b.fbx").is_file(),
        "the line's own --out"
    );
    let report = report(&report_path);
    assert_eq!(
        (report["models"].clone(), report["done"].clone()),
        (2.into(), 2.into())
    );

    std::fs::write(
        &jobs,
        format!("\"{}\" --if-exists replace\n", cube.display()),
    )
    .expect("a bad list");
    let output = run(&[
        "optimize",
        "--jobs",
        text(&jobs),
        "--out",
        text(&folder.join("c")),
        "--reduce",
        "0.5",
    ]);
    assert_eq!(status(&output), 1);
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(
        said.contains("line 1") && said.contains("--if-exists"),
        "{said}"
    );
    assert!(!folder.join("c").exists(), "nothing ran");
}

/// A preset's setting that this version doesn't know and an option that no model has a
/// use for are said, once however many models there are, and stop nothing.
#[test]
fn what_a_run_has_no_use_for_is_said_once() {
    let Some(cube) = cube() else { return };
    let folder = scratch("no-use");
    let [preset, list, out] = ["preset.json", "list.txt", "out"].map(|name| folder.join(name));
    let mut stack = OptStack::default();
    stack.push_op(OpKind::VertexCache);
    let json = to_json(&stack).expect("a preset");
    let mut document: Value = serde_json::from_str(&json).expect("a preset is JSON");
    document["stack"]["ops"][0]["ratoi"] = json!(0.5);
    std::fs::write(&preset, document.to_string()).expect("the preset");
    let cube = text(&cube);
    std::fs::write(
        &list,
        format!("\"{cube}\" --suffix _a\n\"{cube}\" --suffix _b\n"),
    )
    .expect("a list");
    let said = |more: &[&str]| {
        let line = ["optimize", "--jobs", text(&list), "--out", text(&out)];
        let options = ["--preset", text(&preset), "--if-exists", "replace"];
        let output = run(&[&line[..], &options, more].concat());
        assert_eq!(status(&output), 0, "{more:?}");
        String::from_utf8_lossy(&output.stderr).into_owned()
    };
    let idle = ["--tangents", "mikktspace", "--target-error", "0.1"];
    let lines = said(&idle);
    let naming = |word: &str| lines.lines().filter(|line| line.contains(word)).count();
    for word in ["ratoi", "--tangents", "--target-error"] {
        assert_eq!(naming(word), 1, "{word}: {lines}");
    }
    let lines = said(&[&idle[..], &["--reduce", "0.5", "--format", "glb"]].concat());
    assert!(!lines.contains("does nothing without"), "{lines}");
}

/// A preset with an operation that was removed is refused by name: what the rest of it
/// writes is not what the preset is for.
#[test]
fn a_preset_with_an_operation_this_version_does_not_have_runs_nothing() {
    let Some(cube) = cube() else { return };
    let folder = scratch("removed-operation");
    let [preset, out] = ["preset.json", "out"].map(|name| folder.join(name));
    let json = r#"{ "version": 1, "stack": { "ops": [
        { "id": 1, "enabled": true, "kind": { "Shrinkwrap": { "resolution": 64 } } },
        { "id": 2, "enabled": true, "kind": "VertexFetch" }
    ] } }"#;
    std::fs::write(&preset, json).expect("the preset");
    let [cube, preset, folder] = [&cube, &preset, &out].map(|path| text(path));
    let output = run(&["optimize", cube, "--preset", preset, "--out", folder]);
    assert_eq!(status(&output), 1);
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(
        said.contains("preset.json") && said.contains("Shrinkwrap"),
        "{said}"
    );
    assert!(!out.exists(), "nothing ran");
}

/// The presets that come with the tool run by name, `--help` lists each, and a name it
/// doesn't have is answered with the ones it does.
#[test]
fn a_starter_preset_runs_by_its_name() {
    let help = run(&["optimize", "--help"]);
    let help = String::from_utf8_lossy(&help.stdout).into_owned();
    let Some(cube) = cube() else { return };
    let out = scratch("starters");
    let optimize = |preset: &str| {
        let line = ["optimize", text(&cube), "--out", text(&out)];
        run(&[&line[..], &["--preset", preset, "--suffix", preset]].concat())
    };
    for name in STARTERS.iter().map(|starter| starter.name) {
        let listed = |line: &str| line.trim_start().starts_with(name);
        assert!(help.lines().any(listed), "{name}: {help}");
        let output = optimize(name);
        assert_eq!(status(&output), 0, "{name}: {output:?}");
        assert!(out.join(format!("meter_cube{name}.fbx")).is_file());
    }
    let output = optimize("cleenup");
    assert_eq!(status(&output), 1);
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(said.contains("cleanup"), "{said}");
}

#[test]
fn a_command_line_it_cannot_follow_exits_2_and_runs_nothing() {
    let folder = scratch("usage");
    let report_path = folder.join("report.json");
    let results_path = folder.join("results.json");
    // Ones an earlier run left: after any run, the file is this run's or is
    // not there, and a refused line writes none.
    std::fs::write(&report_path, "{}").expect("a stale report");
    std::fs::write(&results_path, "{}").expect("stale results");
    for args in [
        vec![],
        vec!["optimise", "a.fbx"],
        vec!["info", "a.fbx", "--frobnicate"],
        vec!["optimize", "a.fbx", "--lods", "0.5"],
        vec!["optimize", "a.fbx", "--out", "o", "--lods", "2"],
        vec!["check", "a.fbx", "--fail-on"],
        vec![
            "check",
            "a.fbx",
            "--report",
            text(&report_path),
            "--fail-on",
            "sometimes",
        ],
        vec![
            "check",
            "a.fbx",
            "--rules",
            "rules.json",
            "--profile",
            "unity",
            "--results",
            text(&results_path),
        ],
        vec!["check", "--staged", "a.fbx"],
        vec!["rules", "check"],
        vec!["rules", "explain", "a.fbx"],
    ] {
        let output = run(&args);
        assert_eq!(status(&output), 2, "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?} printed results");
        assert!(!output.stderr.is_empty(), "{args:?} said nothing");
    }
    assert!(
        !report_path.exists(),
        "a refused command line left a report at its --report path"
    );
    assert!(
        !results_path.exists(),
        "a refused command line left results at its --results path"
    );
}

#[test]
fn version_and_help_exit_0() {
    let version = run(&["--version"]);
    assert_eq!(status(&version), 0);
    assert!(stdout(&version).starts_with("review3d-cli "));
    let main = run(&["--help"]);
    assert_eq!(status(&main), 0);
    assert!(stdout(&main).contains("optimize"));
    for args in [
        &["optimize", "--help"][..],
        &["check", "-h"],
        &["info", "x", "--help"],
    ] {
        let help = run(args);
        assert_eq!(status(&help), 0, "{args:?}");
        assert!(stdout(&help).contains("--report"), "{args:?}");
    }
}

#[test]
fn a_model_that_is_not_there_fails_the_run_and_is_recorded() {
    let folder = scratch("missing");
    let report_path = folder.join("report.json");
    let missing = folder.join("missing.fbx");
    let output = run(&["info", text(&missing), "--report", text(&report_path)]);
    assert_eq!(status(&output), 1);
    let report = report(&report_path);
    assert_eq!(report["schema"], "3d-review.cli-report");
    assert_eq!(report["ok"], false);
    assert_eq!(report["models"], 1);
    assert_eq!(report["failed"], 1);
    assert_eq!(report["results"][0]["status"], "failed");
}

/// `--report -` is for a pipe, so standard output holds the report and nothing else,
/// whatever else the run has to say.
#[test]
fn a_report_on_standard_output_has_it_to_itself() {
    let Some(cube) = cube() else { return };
    let folder = scratch("report-stdout");
    let missing = folder.join("missing.fbx");
    let mut line = vec!["info", text(&cube), text(&missing), "--report", "-"];
    line.extend(["--progress-bar", "on"]);
    let output = run_in(&folder, &line);
    assert_eq!(status(&output), 1);
    let report: Value = serde_json::from_slice(&output.stdout).expect("only the report");
    assert_eq!(report["models"], 2);
    assert_eq!(report["triangles"], 12);
    assert_eq!(report["results"][0]["status"], "failed");
    let said = String::from_utf8_lossy(&output.stderr);
    for line in ["[1/1] ", "triangles: 12", "Done: 1 read", "isn't there"] {
        assert!(said.contains(line), "{line}: {said}");
    }
    assert!(said.contains("\x1b]9;4;"), "the progress bar: {said:?}");
    assert!(!folder.join("-").exists(), "a file called -");

    // `./-` is a file of that name, and one an earlier run left goes as any would.
    std::fs::write(folder.join("-"), "{}").expect("a stale report");
    let output = run_in(&folder, &["info", text(&missing), "--report", "./-"]);
    assert!(output.stdout.is_empty());
    assert_eq!(self::report(&folder.join("-"))["failed"], 1);
}

#[test]
fn a_git_lfs_pointer_is_named_as_one() {
    let folder = scratch("lfs");
    let pointer = folder.join("pointer.fbx");
    std::fs::write(
        &pointer,
        "version https://git-lfs.github.com/spec/v1\noid sha256:0\nsize 1\n",
    )
    .expect("pointer");
    let output = run(&["info", text(&pointer)]);
    assert_eq!(status(&output), 1);
    assert!(String::from_utf8_lossy(&output.stderr).contains("git lfs pull"));
}

#[test]
fn a_folder_with_no_models_is_a_problem_not_a_success() {
    let folder = scratch("empty");
    let report_path = folder.join("report.json");
    let output = run(&["check", text(&folder), "--report", text(&report_path)]);
    assert_eq!(status(&output), 1);
    let report = report(&report_path);
    assert_eq!(report["models"], 0);
    assert!(report["problem"].is_string());
}

#[test]
fn info_reports_the_source_counts() {
    let Some(cube) = cube() else { return };
    let folder = scratch("info");
    let report_path = folder.join("report.json");
    let output = run(&["info", text(&cube), "--report", text(&report_path)]);
    assert_eq!(
        status(&output),
        0,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = report(&report_path);
    assert_eq!(report["ok"], true);
    // The DCC's counts: six quads over eight points, never the corner split.
    assert_eq!(report["polygons"], 6);
    assert_eq!(report["triangles"], 12);
    assert_eq!(report["vertices"], 8);
    assert_eq!(report["results"][0]["counts"]["polygons"], 6);
    // The axis is spelled as an audit profile spells one, never as a Rust
    // variant (`PositiveY`, `Unnamed(3)`).
    let up = &report["results"][0]["up_axis"];
    let axes = [
        "positive_x",
        "negative_x",
        "positive_y",
        "negative_y",
        "positive_z",
        "negative_z",
    ];
    assert!(
        up.is_null() || up.as_str().is_some_and(|axis| axes.contains(&axis)),
        "{up}"
    );
    // The metre cube is a metre on every side, whatever unit the file was
    // written in, and its one object has the same box.
    let bounds = &report["results"][0]["bounds_m"];
    assert_eq!(
        bounds["size"],
        serde_json::json!([1.0, 1.0, 1.0]),
        "{bounds}"
    );
    assert_eq!(
        bounds["min"],
        serde_json::json!([-0.5, -0.5, -0.5]),
        "{bounds}"
    );
    let nodes = report["results"][0]["node_bounds"]
        .as_array()
        .expect("a node list");
    assert_eq!(nodes.len(), 1, "only the node that owns triangles");
    assert_eq!(nodes[0]["size"], bounds["size"]);
    assert!(stdout(&output).contains("Size: 1.0000 x 1.0000 x 1.0000 m"));
}

#[test]
fn optimize_writes_once_and_then_fails_skips_or_replaces_as_told() {
    let Some(cube) = cube() else { return };
    let folder = scratch("optimize");
    let out = folder.join("out");
    let report_path = folder.join("report.json");
    let first = run(&[
        "optimize",
        text(&cube),
        "--out",
        text(&out),
        "--lods",
        "50%",
        "--packaging",
        "file-per-lod",
        "--report",
        text(&report_path),
    ]);
    assert_eq!(
        status(&first),
        0,
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let written = report(&report_path);
    assert_eq!(written["done"], 1);
    assert_eq!(written["written"], 2);
    assert_eq!(
        written["results"][0]["levels"].as_array().map(Vec::len),
        Some(2)
    );
    for level in ["meter_cube_LOD0.fbx", "meter_cube_LOD1.fbx"] {
        assert!(out.join(level).is_file(), "{level}");
    }

    let again = |policy: &str| {
        run(&[
            "optimize",
            text(&cube),
            "--out",
            text(&out),
            "--lods",
            "50%",
            "--packaging",
            "file-per-lod",
            "--if-exists",
            policy,
            "--report",
            text(&report_path),
        ])
    };
    assert_eq!(status(&again("fail")), 1);
    assert_eq!(report(&report_path)["failed"], 1);
    assert_eq!(status(&again("skip")), 0);
    assert_eq!(report(&report_path)["skipped"], 1);
    assert_eq!(status(&again("replace")), 0);
    assert_eq!(report(&report_path)["done"], 1);
}

#[test]
fn optimize_never_writes_over_a_model_it_reads() {
    let Some(cube) = cube() else { return };
    let folder = scratch("in-place");
    let model = folder.join("meter_cube.fbx");
    std::fs::copy(&cube, &model).expect("copied");
    let before = std::fs::read(&model).expect("read");
    let output = run(&[
        "optimize",
        text(&model),
        "--out",
        text(&folder),
        "--lods",
        "0.5",
        "--if-exists",
        "replace",
    ]);
    assert_eq!(status(&output), 1);
    assert_eq!(std::fs::read(&model).expect("read"), before);
}

/// `--replace-models` lets a model's results replace it, whatever
/// `--if-exists` says - but never another model of the run.
#[test]
fn replace_models_lets_a_model_replace_only_itself() {
    let Some(cube) = cube() else { return };
    let folder = scratch("replace-models");
    let model = folder.join("meter_cube.fbx");
    std::fs::copy(&cube, &model).expect("copied");
    let before = std::fs::read(&model).expect("read");
    let report_path = folder.join("report.json");
    let output = run(&[
        "optimize",
        text(&model),
        "--out",
        text(&folder),
        "--lods",
        "0.5",
        "--if-exists",
        "fail",
        "--replace-models",
        "--report",
        text(&report_path),
    ]);
    assert_eq!(status(&output), 0, "{}", stdout(&output));
    assert_eq!(report(&report_path)["done"], 1);
    assert_ne!(std::fs::read(&model).expect("read"), before);

    // `other_LOD1.fbx` is a model of the run, and `other.fbx`'s second level
    // under file-per-lod: it is still refused.
    let other = folder.join("other.fbx");
    let level = folder.join("other_LOD1.fbx");
    std::fs::copy(&cube, &other).expect("copied");
    std::fs::copy(&cube, &level).expect("copied");
    let level_before = std::fs::read(&level).expect("read");
    let output = run(&[
        "optimize",
        text(&other),
        text(&level),
        "--out",
        text(&folder),
        "--lods",
        "0.5",
        "--packaging",
        "file-per-lod",
        "--replace-models",
        "--if-exists",
        "replace",
        "--report",
        text(&report_path),
    ]);
    assert_eq!(status(&output), 1, "{}", stdout(&output));
    assert_eq!(std::fs::read(&level).expect("read"), level_before);
}

/// The output is always `<stem>.fbx` in lower case, and NTFS and APFS ignore
/// case: `Rock.FBX` written out as `Rock.fbx` is the model itself, and so is
/// `rock.fbx` typed for it.
#[test]
fn optimize_never_writes_over_a_model_it_reads_spelled_in_another_case() {
    let Some(cube) = cube() else { return };
    let folder = scratch("in-place-case");
    let model = folder.join("Rock.FBX");
    std::fs::copy(&cube, &model).expect("copied");
    if !folder.join("rock.fbx").is_file() {
        // A case-sensitive file system: `Rock.fbx` is another file, and
        // writing it is right.
        return;
    }
    let before = std::fs::read(&model).expect("read");
    for typed in ["Rock.FBX", "rock.fbx"] {
        let output = run(&[
            "optimize",
            text(&folder.join(typed)),
            "--out",
            text(&folder),
            "--lods",
            "0.5",
            "--if-exists",
            "replace",
        ]);
        assert_eq!(status(&output), 1, "{typed}");
        assert_eq!(std::fs::read(&model).expect("read"), before, "{typed}");
    }
}

/// Two models that would write one file: the second is refused, even when
/// `--out` does not exist until the first model's export creates it - and
/// refused as a collision within the run, not as a file already there that
/// `--if-exists replace` may overwrite.
#[test]
fn two_models_writing_one_file_are_caught_though_the_out_folder_is_new() {
    let Some(cube) = cube() else { return };
    let folder = scratch("written-twice");
    let copy = |relative: &str| {
        let path = folder.join(relative);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
        std::fs::copy(&cube, &path).expect("copied");
        path
    };
    let first = copy("a/body.fbx");
    let second = copy("b/body.fbx");
    let case_insensitive = folder.join("A").join("BODY.FBX").is_file();
    let mut cases = vec![(first, second, "build")];
    if case_insensitive {
        // Two names differing only in case are one file too.
        cases.push((copy("c/Body.fbx"), copy("d/body.fbx"), "build-case"));
    }
    for (first, second, out) in cases {
        let out = folder.join(out);
        let report_path = folder.join("report.json");
        let output = run(&[
            "optimize",
            text(&first),
            text(&second),
            "--out",
            text(&out),
            "--reduce",
            "0.5",
            "--if-exists",
            "replace",
            "--report",
            text(&report_path),
        ]);
        assert_eq!(status(&output), 1, "{}", stdout(&output));
        let report = report(&report_path);
        assert_eq!(report["done"], 1);
        assert_eq!(report["failed"], 1);
        assert_eq!(report["written"], 1);
        let problem = report["results"][1]["problem"].as_str().expect("a problem");
        assert!(
            problem.contains(text(&first)),
            "the second model is told which model has the file: {problem}"
        );
    }
}

#[test]
fn audit_fails_the_run_only_at_the_fail_on_severity() {
    let Some(cube) = cube() else { return };
    let folder = scratch("audit");
    let report_path = folder.join("report.json");
    let never = run(&[
        "check",
        text(&cube),
        "--fail-on",
        "never",
        "--report",
        text(&report_path),
    ]);
    assert_eq!(status(&never), 0);
    let report = report(&report_path);
    assert_eq!(report["flagged"], 0);
    let entry = &report["results"][0];
    assert_eq!(entry["audit"]["schema"], "3d-review.audit-report");

    // `info` is the least severe level, so any finding at all reaches it: the
    // run fails exactly when the model has one.
    let any = run(&["check", text(&cube), "--fail-on", "info"]);
    let has_findings = entry["worst"].is_string();
    assert_eq!(status(&any), if has_findings { 1 } else { 0 });
}

// Asset Check: `--rules`, `--results`, `--staged`, `--files-from` and the
// `rules` commands (rules format 3). Each model test skips itself without the
// fixture, as above; they need `git` on PATH, as the hook does.

/// A project repository on `main` with Asset Check's rules in `rules/`: the
/// Models category, its defaults Unity's set, an Environment prop type
/// narrowed by folder, and a Prop type whose texel-density check is an error
/// with a note on it.
struct Project {
    root: PathBuf,
}

/// review3d-cli's own catalog, as it was built with.
fn catalog() -> Catalog {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules-catalog.toml");
    Catalog::from_toml(&std::fs::read_to_string(path).expect("read")).expect("the catalog")
}

/// `rules.json`, asking for `requires`.
fn rules_json(requires: &str) -> String {
    json!({
        "version": 3, "mode": "advise", "check": ["Assets/**"],
        "skip": [{ "label": "Third-party", "conditions": [
            { "attribute": "folder", "operator": "in", "values": ["Assets/Plugins"] }
        ] }],
        "requires": { "review3d-cli": requires },
        "categories": ["models"]
    })
    .to_string()
}

/// The Models category file: Unity's defaults, and `types`.
fn models_json(types: &Value) -> String {
    let mut defaults = Map::new();
    for (id, setting) in catalog().starting_defaults("models", Some("unity")) {
        let mut entry = json!({ "severity": setting.severity.expect("a severity").as_str() });
        let params: Map<String, Value> = setting.params.into_iter().collect();
        if !params.is_empty() {
            entry["params"] = Value::Object(params);
        }
        defaults.insert(id, entry);
    }
    json!({
        "version": 3, "category": "models", "checker": "review3d-cli",
        "formats": ["fbx", "gltf"], "set": "unity",
        "defaults": defaults,
        "types": types
    })
    .to_string()
}

fn types() -> Value {
    json!([
        { "name": "Environment prop", "conditions": [
            { "attribute": "name", "operator": "starts_with", "values": ["SM_"] },
            { "attribute": "folder", "operator": "in", "values": ["Assets/Environment"] }
          ], "changes": {} },
        { "name": "Prop", "conditions": [
            { "attribute": "name", "operator": "starts_with", "values": ["SM_"] }
          ], "changes": {
            "density.texel": { "severity": "error", "note": "Quest budget for props." }
          } }
    ])
}

impl Project {
    fn new(name: &str) -> Project {
        let project = Project {
            root: scratch(name),
        };
        project.git(&["init", "-q", "-b", "main"]);
        project.write(
            "rules/rules.json",
            rules_json(env!("REVIEW_VERSION")).as_bytes(),
        );
        project.write(
            "rules/categories/models.json",
            models_json(&types()).as_bytes(),
        );
        project.git(&["add", "rules"]);
        project.git(&["commit", "-q", "--no-verify", "-m", "rules"]);
        project
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    fn write(&self, relative: &str, contents: &[u8]) {
        let path = self.path(relative);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
        std::fs::write(path, contents).expect("written");
    }

    fn copy(&self, from: &Path, relative: &str) {
        self.write(relative, &std::fs::read(from).expect("read"));
    }

    /// git in the project, with no user's or machine's settings in the way.
    fn git(&self, args: &[&str]) -> String {
        let output = isolated(Command::new("git"))
            .arg("-C")
            .arg(&self.root)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .expect("git runs");
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// The tool, run in the project's top folder as a hook runs it.
    fn cli(&self, args: &[&str]) -> Output {
        isolated(Command::new(BINARY))
            .current_dir(&self.root)
            .args(args)
            .output()
            .expect("the binary runs")
    }

    /// The hook's run: the staged models, their results, and whether each came
    /// from the cache.
    fn check_staged(&self) -> Vec<(FileResult, bool)> {
        let [results_path, report_path] = ["results.json", "report.json"].map(|f| self.path(f));
        let output = self.cli(&[
            "check",
            "--staged",
            "--rules",
            "rules/rules.json",
            "--results",
            text(&results_path),
            "--report",
            text(&report_path),
        ]);
        assert!(status(&output) < 2, "{}", stdout(&output));
        let entries = report(&report_path);
        let cached = entries["results"].as_array().expect("a list").iter();
        let cached = cached.map(|entry| entry["cached"] == true);
        results(&results_path)
            .files
            .into_iter()
            .zip(cached)
            .collect()
    }

    /// The type `asset-rules` itself gives `path` here - which is what every
    /// checker, built on the same crate, gives it too.
    fn kind(&self, path: &str) -> Option<String> {
        let rules = RulesRepo::load(&self.path("rules/rules.json")).expect("the rules load");
        let ctx = Repo::discover(&self.root)
            .and_then(|repo| repo.context())
            .expect("a repository");
        match rules
            .matcher()
            .match_file(&ctx.asset(Path::new(path)), &mut NoProperties)
        {
            FileMatch::Checked(matched) => matched.kind.map(|kind| kind.name.clone()),
            other => panic!("{path} isn't checked: {other:?}"),
        }
    }
}

/// A command with the machine's and the user's git settings left out, so a
/// test's repository behaves the same on every machine.
fn isolated(mut command: Command) -> Command {
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "no-global-git-config");
    command
}

/// Read results as any reader of them does: `asset-rules` refuses a file
/// that is not `asset-check.results` version 2, or not shaped like it.
fn results(path: &Path) -> Results {
    Results::read(path).unwrap_or_else(|error| panic!("valid results: {error}"))
}

fn file<'a>(results: &'a Results, path: &str) -> &'a FileResult {
    results
        .files
        .iter()
        .find(|file| file.path == path)
        .unwrap_or_else(|| panic!("{path} is in the results"))
}

/// A model gets the type `asset-rules` gives it - so the same as every
/// checker gives it - from its name and its folder, the first type whose
/// conditions hold, with why; a model no type takes gets the defaults.
#[test]
fn rules_give_each_model_the_type_asset_rules_matches() {
    let Some(cube) = cube() else { return };
    let project = Project::new("rules-match");
    project.copy(&cube, "Assets/Environment/SM_Rock.fbx");
    project.copy(&cube, "Assets/Props/SM_Crate.fbx");
    project.copy(&cube, "Assets/Props/Crate.fbx");
    let results_path = project.path("results.json");
    let output = project.cli(&[
        "check",
        "Assets",
        "--recurse",
        "--rules",
        "rules/rules.json",
        "--results",
        text(&results_path),
    ]);
    // A warning or worse fails a run with --rules: the Prop's texel check.
    assert_eq!(status(&output), 1, "{}", stdout(&output));
    let results = results(&results_path);
    assert_eq!(results.files.len(), 3);
    for file in &results.files {
        assert_eq!(file.kind, project.kind(&file.path), "{}", file.path);
        assert_eq!(file.category.as_deref(), Some("models"));
        assert_eq!(file.mode, Some(Mode::Advise));
    }
    let rock = file(&results, "Assets/Environment/SM_Rock.fbx");
    assert_eq!(rock.kind.as_deref(), Some("Environment prop"));
    assert_eq!(rock.also_matches, ["Prop"]);
    let why: Vec<String> = rock.matched.iter().map(|m| m.describe()).collect();
    assert_eq!(
        why,
        [
            "name starts with \"SM_\"",
            "folder is in \"Assets/Environment\""
        ]
    );
    assert_eq!(
        file(&results, "Assets/Props/SM_Crate.fbx").kind.as_deref(),
        Some("Prop")
    );
    assert_eq!(file(&results, "Assets/Props/Crate.fbx").kind, None);
    assert_eq!(results.context.branch.as_deref(), Some("main"));
    let said = stdout(&output);
    assert!(
        said.contains("Checked as Environment prop: name starts with \"SM_\""),
        "{said}"
    );
    assert!(
        said.contains("It also meets Prop, but the first type wins."),
        "{said}"
    );
    assert!(
        said.contains("No type takes it, so Models' defaults apply."),
        "{said}"
    );
}

/// A model outside Check, or that a Skip entry takes, isn't checked or
/// reported; one named on the line gets a line saying why.
#[test]
fn models_the_rules_skip_are_left_out() {
    let Some(cube) = cube() else { return };
    let project = Project::new("rules-skip");
    project.copy(&cube, "Assets/Props/SM_Crate.fbx");
    project.copy(&cube, "Assets/Plugins/SM_Lib.fbx");
    project.copy(&cube, "Docs/SM_Diagram.fbx");
    let results_path = project.path("results.json");
    let output = project.cli(&[
        "check",
        "Assets/Props/SM_Crate.fbx",
        "Assets/Plugins/SM_Lib.fbx",
        "Docs/SM_Diagram.fbx",
        "--rules",
        "rules/rules.json",
        "--results",
        text(&results_path),
    ]);
    let said = stdout(&output);
    let results = results(&results_path);
    let paths: Vec<&str> = results.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["Assets/Props/SM_Crate.fbx"], "{said}");
    assert!(said.contains("the rules skip it (Third-party)"), "{said}");
    assert!(
        said.contains("isn't in the paths the rules check"),
        "{said}"
    );
}

/// Each failing check is a finding an artist can act on: what, with the
/// figures; why; how; and the technical artist's note.
#[test]
fn results_say_what_why_and_how_with_the_note() {
    let Some(cube) = cube() else { return };
    let project = Project::new("rules-text");
    project.copy(&cube, "Assets/Props/SM_Crate.fbx");
    let results_path = project.path("results.json");
    let output = project.cli(&[
        "check",
        "Assets/Props/SM_Crate.fbx",
        "--rules",
        "rules/rules.json",
        "--results",
        text(&results_path),
    ]);
    assert_eq!(status(&output), 1, "the texel check is an error");
    let results = results(&results_path);
    let prop = file(&results, "Assets/Props/SM_Crate.fbx");
    assert_eq!(prop.status, FileStatus::Checked);
    let texel = prop
        .findings
        .iter()
        .find(|finding| finding.rule == "density.texel")
        .expect("the cube's texel density is off the Unity target");
    assert_eq!(texel.severity, FindingSeverity::Error);
    assert_eq!(texel.note.as_deref(), Some("Quest budget for props."));
    assert_eq!(texel.title, "Texel density");
    for (field, value) in [
        ("what", &texel.what),
        ("why", &texel.why),
        ("how", &texel.how),
    ] {
        assert!(!value.trim().is_empty(), "{field} is empty");
    }
    // The figure and the limit, in words and as values.
    let measured = texel.measured.as_ref().expect("measured");
    let limit = texel.limit.as_ref().expect("a limit");
    assert_eq!(measured["total"], 1);
    assert_eq!(measured["unit"], "px_per_meter");
    let figure = |value: &Value| value.as_f64().expect("a number").to_string();
    for value in [&measured["value"], &limit["min"], &limit["max"]] {
        assert!(texel.what.contains(&figure(value)), "{}", texel.what);
    }
    assert_eq!(texel.objects, ["meter_cube"]);
    // Findings are worst first.
    assert_eq!(prop.findings[0].rule, "density.texel");

    // `fix` is reserved: always written, always null.
    let raw: Value =
        serde_json::from_str(&std::fs::read_to_string(&results_path).expect("read")).expect("JSON");
    let raw_finding = &raw["files"][0]["findings"][0];
    assert!(raw_finding.get("fix").is_some_and(Value::is_null));
    assert_eq!(raw["schema"], "asset-check.results");
    assert_eq!(raw["version"], 2);
}

/// `--results` with a `--profile` instead of rules, and a model that cannot be
/// read: it is in the results as unreadable, with why.
#[test]
fn a_model_that_cannot_be_read_is_unreadable_in_the_results() {
    let Some(cube) = cube() else { return };
    let folder = scratch("results-unreadable");
    let broken = folder.join("broken.fbx");
    std::fs::write(&broken, b"not an FBX at all").expect("written");
    let results_path = folder.join("results.json");
    let output = run(&[
        "check",
        text(&cube),
        text(&broken),
        "--profile",
        "unity",
        "--fail-on",
        "never",
        "--results",
        text(&results_path),
    ]);
    assert_eq!(status(&output), 1, "a model that cannot be checked fails");
    let results = results(&results_path);
    assert_eq!(results.files.len(), 2);
    let [checked, unreadable] = [&results.files[0], &results.files[1]];
    assert_eq!(checked.status, FileStatus::Checked);
    assert_eq!(checked.category.as_deref(), Some("models"));
    assert_eq!(checked.kind, None);
    assert!(!checked.findings.is_empty());
    assert_eq!(unreadable.status, FileStatus::Unreadable);
    assert!(unreadable.problem.as_deref().is_some_and(|p| !p.is_empty()));
    assert!(unreadable.findings.is_empty());
}

/// The hook's run: what is staged is what is checked - not the working file,
/// which has changed since - and a second run of the same commit comes from
/// the cache, with the same results.
#[test]
fn staged_models_are_checked_as_staged_and_then_from_the_cache() {
    let Some(cube) = cube() else { return };
    let project = Project::new("staged");
    project.copy(&cube, "Assets/Props/SM_Crate.fbx");
    project.copy(&cube, "Assets/Props/SM_Unstaged.fbx");
    project.write("Assets/Props/T_Crate.png", b"a texture, fire-cli's");
    project.git(&[
        "add",
        "Assets/Props/SM_Crate.fbx",
        "Assets/Props/T_Crate.png",
    ]);
    project.write(
        "Assets/Props/SM_Crate.fbx",
        b"edited since, and no longer a model",
    );

    let results_path = project.path("results.json");
    let report_path = project.path("report.json");
    let staged = || {
        project.cli(&[
            "check",
            "--staged",
            "--rules",
            "rules/rules.json",
            "--results",
            text(&results_path),
            "--report",
            text(&report_path),
        ])
    };
    let first = staged();
    assert_eq!(status(&first), 1, "{}", stdout(&first));
    let fresh = results(&results_path);
    assert_eq!(
        fresh.files.len(),
        1,
        "only the staged model, not the texture"
    );
    let prop = file(&fresh, "Assets/Props/SM_Crate.fbx");
    assert_eq!(prop.status, FileStatus::Checked, "{:?}", prop.problem);
    assert!(report(&report_path)["results"][0].get("cached").is_none());

    let second = staged();
    assert_eq!(status(&second), 1);
    assert_eq!(results(&results_path).files, fresh.files);
    assert_eq!(report(&report_path)["results"][0]["cached"], true);
    assert!(
        project.path(".git/asset-check/cache").is_dir(),
        "the cache is in the git folder"
    );
}

/// A square of two triangles, `side` across, as the bytes a `.bin` holds; and the
/// `.gltf` that finds them in `bin`.
fn square(side: f32) -> Vec<u8> {
    let corners = [[0.0, 0.0], [side, 0.0], [side, side], [0.0, side]];
    let positions = corners.into_iter().flat_map(|[x, z]| [x, 0.0, z]);
    let indices = [0u16, 2, 1, 0, 3, 2];
    let mut bytes: Vec<u8> = positions.flat_map(f32::to_le_bytes).collect();
    bytes.extend(indices.into_iter().flat_map(u16::to_le_bytes));
    bytes
}

fn gltf_in(bin: &str) -> String {
    json!({
        "asset": { "version": "2.0" },
        "scene": 0, "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": "SM_Tile", "mesh": 0 }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1 }] }],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3",
              "min": [0, 0, 0], "max": [1, 0, 1] },
            { "bufferView": 1, "componentType": 5123, "count": 6, "type": "SCALAR" }
        ],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 48 },
            { "buffer": 0, "byteOffset": 48, "byteLength": 12 }
        ],
        "buffers": [{ "uri": bin, "byteLength": 60 }]
    })
    .to_string()
}

/// Whether the check found triangles with no area, which is what a square with no
/// size is made of.
fn has_no_size(file: &FileResult) -> bool {
    assert_eq!(file.status, FileStatus::Checked, "{:?}", file.problem);
    let mut findings = file.findings.iter();
    findings.any(|finding| finding.rule == "geometry.degenerate_triangles")
}

/// A glTF is its `.gltf` and the `.bin` its geometry is in. Staging either checks
/// the model, both are read as they are staged, and what the cache kept for one
/// `.bin` is never the answer for another.
#[test]
fn a_staged_gltf_is_checked_with_its_buffers() {
    let project = Project::new("staged-gltf");
    let [model, bin] = ["Assets/Props/SM_Tile.gltf", "Assets/Props/data/SM_Tile.bin"];
    project.write(model, gltf_in("data/SM_Tile.bin").as_bytes());
    project.write(bin, &square(1.0));
    project.git(&["add", "Assets"]);
    let one = || {
        let mut checked = project.check_staged();
        assert_eq!(checked.len(), 1, "the model, once, and not its .bin");
        let (file, cached) = checked.remove(0);
        assert_eq!(file.path, model);
        (file, cached)
    };

    let (file, cached) = one();
    assert!(!has_no_size(&file) && !cached);
    assert!(one().1, "nothing has changed since");

    // The .gltf is the same, and the geometry is not.
    project.write(bin, &square(0.0));
    project.git(&["add", "Assets"]);
    let (file, cached) = one();
    assert!(has_no_size(&file) && !cached);

    // The working .bin is no longer the staged one.
    project.write(bin, &square(1.0));
    project.git(&["commit", "-q", "--no-verify", "-m", "a tile"]);
    project.git(&["add", "Assets"]);
    project.write(bin, b"edited since, and no longer a buffer");
    std::fs::remove_dir_all(project.path(".git/asset-check/cache")).expect("the cache");
    let (file, cached) = one();
    assert!(!has_no_size(&file) && !cached, "only the .bin is staged");
    let copies = std::fs::read_dir(project.path(".git/asset-check/tmp")).expect("the copies");
    assert_eq!(copies.count(), 0, "none is left behind");
}

/// The commit would give everyone else a model that doesn't open.
#[test]
fn a_gltf_without_its_buffer_in_the_commit_says_so() {
    let project = Project::new("staged-gltf-missing");
    let [model, bin] = ["Assets/Props/SM_Tile.gltf", "Assets/Props/SM_Tile.bin"];
    project.write(model, gltf_in("SM_Tile.bin").as_bytes());
    project.write(bin, &square(1.0));
    let missing = || {
        let checked = project.check_staged();
        assert_eq!(checked.len(), 1);
        assert_eq!(checked[0].0.path, model);
        assert_eq!(checked[0].0.status, FileStatus::Unreadable);
        let problem = checked[0].0.problem.clone().unwrap_or_default();
        assert!(problem.starts_with("SM_Tile.bin holds part"), "{problem}");
    };
    project.git(&["add", model]);
    missing();

    // Taken out by a commit that leaves the .gltf as it is.
    project.git(&["add", bin]);
    project.git(&["commit", "-q", "--no-verify", "-m", "a tile"]);
    project.git(&["rm", "-q", "--cached", bin]);
    missing();
}

/// A commit with no models in it is nothing to check, not a failure: the
/// hook runs on every commit.
#[test]
fn nothing_staged_checks_nothing_and_passes() {
    let project = Project::new("staged-none");
    project.write("Assets/notes.txt", b"not a model");
    project.git(&["add", "Assets"]);
    let results_path = project.path("results.json");
    let output = project.cli(&[
        "check",
        "--staged",
        "--rules",
        "rules/rules.json",
        "--results",
        text(&results_path),
    ]);
    assert_eq!(status(&output), 0, "{}", stdout(&output));
    assert!(results(&results_path).files.is_empty());
}

/// Rules asking for a newer tool say so, as a finding of the run's.
#[test]
fn a_tool_older_than_the_rules_ask_says_what_to_update() {
    let Some(cube) = cube() else { return };
    let project = Project::new("too-old");
    project.write("rules/rules.json", rules_json("99.0.0").as_bytes());
    project.copy(&cube, "Assets/Environment/SM_Rock.fbx");
    let results_path = project.path("results.json");
    let output = project.cli(&[
        "check",
        "Assets/Environment/SM_Rock.fbx",
        "--rules",
        "rules/rules.json",
        "--results",
        text(&results_path),
    ]);
    assert_eq!(status(&output), 1, "the old tool is a warning");
    let results = results(&results_path);
    assert_eq!(results.findings.len(), 1);
    assert_eq!(results.findings[0].rule, "tool.too_old");
    assert!(results.findings[0].how.contains("99.0.0"));
}

/// Rules with an error are refused whole: nothing is checked, and the run
/// says why, with exit status 2.
#[test]
fn rules_with_an_error_are_refused() {
    let project = Project::new("rules-refused");
    let mut types = types();
    types[0]["changes"] = json!({ "geometry.ngon": { "severity": "error" } });
    project.write(
        "rules/categories/models.json",
        models_json(&types).as_bytes(),
    );
    if let Some(cube) = cube() {
        project.copy(&cube, "Assets/Environment/SM_Rock.fbx");
    }
    let results_path = project.path("results.json");
    let output = project.cli(&[
        "check",
        "Assets/Environment/SM_Rock.fbx",
        "--rules",
        "rules/rules.json",
        "--results",
        text(&results_path),
    ]);
    assert_eq!(status(&output), 2, "{}", stdout(&output));
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        said.contains("they have errors, so nothing was checked"),
        "{said}"
    );
    assert!(said.contains("geometry.ngon"), "{said}");
    assert!(!results_path.exists());
}

/// `--files-from`: one path per line, in UTF-8 or the UTF-16 Windows
/// PowerShell writes; only models are taken from it, and a list naming none
/// is nothing to do rather than a mistake.
#[test]
fn a_list_names_the_models_one_per_line() {
    let Some(cube) = cube() else { return };
    let folder = scratch("files-from");
    let list = folder.join("list.txt");
    let lines = format!(
        "{}\r\n\r\n{}\r\n",
        text(&cube),
        text(&folder.join("notes.txt"))
    );
    let mut utf16 = vec![0xFF, 0xFE];
    utf16.extend(lines.encode_utf16().flat_map(u16::to_le_bytes));
    std::fs::write(&list, utf16).expect("list");
    let report_path = folder.join("report.json");
    let output = run(&[
        "info",
        "--files-from",
        text(&list),
        "--report",
        text(&report_path),
    ]);
    assert_eq!(
        status(&output),
        0,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = report(&report_path);
    assert_eq!(report["models"], 1);
    assert_eq!(report["done"], 1);

    let empty = folder.join("empty.txt");
    std::fs::write(&empty, "\n").expect("list");
    let output = run(&[
        "check",
        "--files-from",
        text(&empty),
        "--report",
        text(&report_path),
    ]);
    assert_eq!(status(&output), 0);
    assert!(crate::report(&report_path)["problem"].is_null());

    let output = run(&["info", "--files-from", text(&folder.join("missing.txt"))]);
    assert_eq!(status(&output), 1, "a list that is not there is a problem");
}

/// `rules check` lists the rules' problems, exiting 2 on an error;
/// `rules explain` says how a file is checked, and why.
#[test]
fn the_rules_commands_check_and_explain() {
    let project = Project::new("rules-commands");
    let clean = project.cli(&["rules", "check", "rules/rules.json"]);
    assert_eq!(status(&clean), 0, "{}", stdout(&clean));
    assert!(
        stdout(&clean).contains("No problems."),
        "{}",
        stdout(&clean)
    );

    let output = project.cli(&[
        "rules",
        "explain",
        "Assets/Environment/SM_Rock.fbx",
        "--rules",
        "rules/rules.json",
    ]);
    assert_eq!(status(&output), 0);
    let explained = stdout(&output);
    assert!(explained.contains("Type: Environment prop"), "{explained}");
    assert!(
        explained.contains("Mode: Advise, the project's"),
        "{explained}"
    );

    let output = project.cli(&["rules", "check", "rules/nowhere.json"]);
    assert_eq!(status(&output), 2);

    // The categories review3d-cli checks are read against its catalog: a
    // misspelt rule is an error.
    let mut types = types();
    types[0]["changes"] = json!({ "geometry.ngon": { "severity": "error" } });
    project.write(
        "rules/categories/models.json",
        models_json(&types).as_bytes(),
    );
    let output = project.cli(&["rules", "check", "rules/rules.json"]);
    assert_eq!(status(&output), 2);
    assert!(
        stdout(&output).contains(
            r#"error: categories/models.json: types[0].changes.geometry.ngon: review3d-cli has no rule "geometry.ngon" for Models"#
        ),
        "{}",
        stdout(&output)
    );

    // The category and every rule it checks, for Lookout.
    let output = project.cli(&["rules", "catalog"]);
    assert_eq!(status(&output), 0);
    let catalog = Catalog::from_json(&stdout(&output)).expect("its JSON");
    assert_eq!(catalog.tool, "review3d-cli");
    let listed: Vec<&str> = catalog.rules.iter().map(|rule| rule.id.as_str()).collect();
    let checked: Vec<&str> = RuleId::ALL.iter().map(|rule| rule.as_str()).collect();
    assert_eq!(listed, checked);
    assert_eq!(
        catalog.categories[0].default_sets,
        ["unity", "unreal", "generic"]
    );
    assert!(catalog.check(catalog.version.as_deref()).is_empty());
}

// Launcher's 3D Review add-on (`addons/3dreview.kdl` in its repository): the lines it
// runs, every field it reads of their reports and the words it looks for in what they
// say. It is updated on its own, so the one already on someone's computer has to go on
// working with every new review3d-cli.

/// The words Launcher explains to an artist in its own, wherever the tool says them.
fn said(output: &Output, words: &str) -> bool {
    String::from_utf8_lossy(&output.stderr).contains(words)
}

#[test]
fn launcher_optimizes_a_folder_with_a_preset() {
    let Some(cube) = cube() else { return };
    let folder = scratch("launcher-optimize");
    let models = folder.join("models");
    std::fs::create_dir_all(models.join("trees")).expect("folders");
    let [rock, tree] = ["rock.fbx", "trees/tree.fbx"].map(|name| models.join(name));
    for model in [&rock, &tree] {
        std::fs::copy(&cube, model).expect("a copy of the cube");
    }
    let preset = folder.join("preset.json");
    let mut stack = OptStack::default();
    stack.push_op(OpKind::Reduce(ReduceParams::default()));
    let json = to_json(&stack).expect("a preset");
    std::fs::write(&preset, json).expect("the preset");
    let [out, report_path] = ["out", "report.json"].map(|name| folder.join(name));
    let optimize = |out: &Path, more: &[&str]| {
        let mut line = vec!["optimize", text(&models), "--out", text(out)];
        line.extend(["--preset", text(&preset), "--recurse"]);
        line.extend(more);
        line.extend(["--report", text(&report_path)]);
        let output = run(&line);
        (output, report(&report_path))
    };
    let files = |report: &Value, status: &str| -> Vec<PathBuf> {
        let results = report["results"].as_array().expect("results");
        let of = results.iter().filter(|entry| entry["status"] == status);
        of.map(|entry| PathBuf::from(entry["file"].as_str().expect("a file")))
            .collect()
    };

    let suffix = ["--suffix", "_small", "--if-exists", "replace"];
    let (output, report) = optimize(&out, &suffix);
    assert_eq!(status(&output), 0, "{}", stdout(&output));
    assert!(report["problem"].is_null());
    assert_eq!(
        (&report["models"], &report["failed"]),
        (&json!(2), &json!(0))
    );
    assert_eq!(
        (&report["done"], &report["skipped"]),
        (&json!(2), &json!(0))
    );
    let written = ["rock_small.fbx", "trees/tree_small.fbx"].map(|name| out.join(name));
    let outputs = report["outputs"].as_array().expect("outputs").iter();
    let outputs: Vec<&Path> = outputs
        .map(|o| Path::new(o.as_str().expect("a file")))
        .collect();
    assert_eq!(outputs, written);
    assert!(written.iter().all(|file| file.is_file()));

    let (output, report) = optimize(&out, &["--suffix", "_small", "--if-exists", "skip"]);
    assert_eq!((status(&output), &report["skipped"]), (0, &json!(2)));
    assert_eq!(files(&report, "skipped"), [rock.clone(), tree.clone()]);

    let (output, report) = optimize(&out, &["--suffix", "_small", "--if-exists", "fail"]);
    assert_eq!((status(&output), &report["failed"]), (1, &json!(2)));
    assert!(said(&output, "is already there"));

    let (output, _) = optimize(&models, &["--if-exists", "replace"]);
    assert_eq!(status(&output), 1);
    assert!(said(&output, "is one of the models being optimized"));
    assert!(said(&output, "or replace it with --replace-models"));
    let (output, report) = optimize(&models, &["--if-exists", "replace", "--replace-models"]);
    assert_eq!((status(&output), &report["done"]), (0, &json!(2)));
}

/// Its step for the presets that come with the tool names them: these four words are the
/// ones it sends, and a glTF model beside an FBX one stays glTF.
#[test]
fn launcher_runs_a_preset_that_comes_with_the_tool() {
    let Some(cube) = cube() else { return };
    let folder = scratch("launcher-ready-made");
    let models = folder.join("models");
    std::fs::create_dir_all(&models).expect("folder");
    let glb = cube.with_file_name("hierarchy.glb");
    for (model, name) in [(&cube, "rock.fbx"), (&glb, "crate.glb")] {
        std::fs::copy(model, models.join(name)).expect("a copy of the model");
    }
    let report_path = folder.join("report.json");
    for preset in ["cleanup", "lod-chain", "mobile", "collision"] {
        let out = folder.join(preset);
        let mut line = vec!["optimize", text(&models), "--out", text(&out)];
        line.extend(["--preset", preset, "--recurse", "--if-exists", "replace"]);
        line.extend(["--report", text(&report_path)]);
        let output = run(&line);
        assert_eq!(status(&output), 0, "{preset}: {output:?}");
        let written = ["crate.glb", "rock.fbx"].map(|name| out.join(name));
        assert!(written.iter().all(|file| file.is_file()), "{preset}");
        let report = report(&report_path);
        assert_eq!(
            report["outputs"],
            json!(written.each_ref().map(|f| text(f)))
        );
        assert_eq!((&report["done"], &report["failed"]), (&json!(2), &json!(0)));
    }
}

/// It called this `audit`, and calls it `check` since the command is called that. The
/// report is the same whichever it was.
#[test]
fn launcher_audits_a_folder_with_a_saved_profile() {
    let Some(cube) = cube() else { return };
    let folder = scratch("launcher-audit");
    let models = folder.join("models");
    std::fs::create_dir_all(&models).expect("folder");
    let model = models.join("rock.fbx");
    std::fs::copy(&cube, &model).expect("a copy of the cube");
    let profile = folder.join("profile.json");
    let json = envelope::to_json(&AuditProfile::builtin(Engine::Unity)).expect("a profile");
    std::fs::write(&profile, json).expect("the profile");
    let report_path = folder.join("report.json");
    let check = |word: &str, fail_on: &str| {
        let mut line = vec![word, text(&models), "--profile", text(&profile)];
        line.extend([
            "--fail-on",
            fail_on,
            "--recurse",
            "--report",
            text(&report_path),
        ]);
        (run(&line), report(&report_path))
    };
    let mut reports = Vec::new();
    for word in ["audit", "check"] {
        for (fail_on, flagged) in [("error", false), ("warning", true), ("info", true)] {
            let (output, mut report) = check(word, fail_on);
            assert_eq!(status(&output), i32::from(flagged), "{word} {fail_on}");
            assert_eq!(said(&output, "audit is called check now"), word == "audit");
            assert!(report["problem"].is_null());
            assert_eq!((&report["models"], &report["done"]), (&json!(1), &json!(1)));
            assert_eq!(report["failed"], 0);
            assert_eq!(report["results"][0]["flagged"], flagged);
            assert_eq!(report["results"][0]["file"], text(&model));
            assert_eq!(report["errors"], 0);
            assert!(report["warnings"].as_u64().is_some_and(|count| count > 0));
            assert_eq!(report["command"], "check");
            // All in it that says when it was written.
            report["created_unix"].take();
            report["results"][0]["audit"]["created_unix"].take();
            reports.push(report);
        }
    }
    assert_eq!(
        reports[..3],
        reports[3..],
        "the name it was called by shows nowhere"
    );
}

#[test]
fn launcher_reads_what_a_model_holds() {
    let Some(cube) = cube() else { return };
    let folder = scratch("launcher-info");
    let report_path = folder.join("report.json");
    let info = |model: &Path| {
        let output = run(&["info", text(model), "--report", text(&report_path)]);
        (output, report(&report_path))
    };
    let (output, report) = info(&cube);
    assert_eq!(status(&output), 0);
    let counts = ["polygons", "triangles", "vertices", "gpu_vertices"].map(|c| report[c].clone());
    assert_eq!(counts, [6, 12, 8, 24].map(Value::from));
    let (output, report) = info(&cube.with_file_name("hierarchy.glb"));
    assert_eq!(status(&output), 0);
    assert_eq!(report["triangles"], 256);

    let pointer = folder.join("pointer.fbx");
    let text = "version https://git-lfs.github.com/spec/v1\noid sha256:0\nsize 1\n";
    std::fs::write(&pointer, text).expect("a pointer");
    let (output, report) = info(&pointer);
    assert_eq!(status(&output), 1);
    assert!(said(&output, "Git LFS pointer"));
    assert!(report["problem"].is_null(), "the model's, not the run's");
    let problem = report["results"][0]["problem"].as_str().unwrap_or_default();
    assert!(problem.contains("Git LFS pointer"), "{problem}");
}
