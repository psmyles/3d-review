//! `review3d-cli render` as a caller sees it, with a stand-in for the render engine:
//! what the engine is asked, and what becomes of its answer.
//!
//! The engine itself is tested where it is built (`crates/snapshot/tests/engine.rs`),
//! since drawing needs a graphics device and this does not.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BINARY: &str = env!("CARGO_BIN_EXE_review3d-cli");

/// A fresh folder for one test.
fn scratch(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("render-{name}"));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("scratch folder");
    folder
}

/// The binary copied into `folder`, where nothing is beside it but what the test
/// puts there.
fn copy_of_the_binary(folder: &Path) -> PathBuf {
    let copy = folder.join(format!("review3d-cli{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(BINARY, &copy).expect("copy the binary");
    copy
}

/// Run a copy of the binary made just now, in `folder`.
fn run(program: &Path, folder: &Path, args: &[&str]) -> Output {
    // On Linux a test thread that forks while the copy is still open for
    // writing holds it open in its child until that child execs, and running
    // the copy meanwhile fails with "text file busy". It passes; wait it out.
    (0..100)
        .find_map(|_| {
            let mut command = Command::new(program);
            match command.args(args).current_dir(folder).output() {
                Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    None
                }
                result => Some(result),
            }
        })
        .expect("the copy stops being busy")
        .expect("the binary runs")
}

fn status(output: &Output) -> i32 {
    output.status.code().expect("exited, not killed")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Without its engine it says so and stops with a usage error, rather than failing
/// somewhere obscure - and the report says so too.
#[test]
fn without_its_engine_it_says_so() {
    let folder = scratch("alone");
    let alone = copy_of_the_binary(&folder);
    let line = ["render", "model.glb", "--out", "out", "--report", "r.json"];
    let output = run(&alone, &folder, &line);
    assert_eq!(status(&output), 2);
    assert!(stderr(&output).contains("review3d-render"));
    let report = std::fs::read_to_string(folder.join("r.json")).expect("a report");
    assert!(report.contains("review3d-render"), "{report}");
}

/// Tests with an engine that is a shell script, answering what the test has it say.
#[cfg(unix)]
mod with_a_stand_in {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use review_batch::render::{Drawing, Event, Job, Level, Look, Picture, Stack, VERSION};
    use serde_json::{Value, json};

    use super::*;

    /// A folder with the binary, an engine that answers with `events`, and models
    /// `a.fbx`, `b.fbx` and `c.fbx`.
    fn stage(name: &str, events: &[Event]) -> (PathBuf, PathBuf) {
        let folder = scratch(name);
        let binary = copy_of_the_binary(&folder);
        for model in ["a.fbx", "b.fbx", "c.fbx"] {
            std::fs::write(folder.join(model), "a model").expect("a file");
        }
        answer(&folder, events);
        let engine = folder.join("review3d-render");
        let script = format!(
            "#!/bin/sh\ncat > {0}/job.json\ncat {0}/events\n",
            folder.display()
        );
        std::fs::write(&engine, script).expect("a stand-in engine");
        std::fs::set_permissions(&engine, std::fs::Permissions::from_mode(0o755))
            .expect("one that runs");
        (folder, binary)
    }

    fn answer(folder: &Path, events: &[Event]) {
        let lines: Vec<String> = events
            .iter()
            .map(|event| serde_json::to_string(event).expect("an event is JSON") + "\n")
            .collect();
        std::fs::write(folder.join("events"), lines.concat()).expect("what it will say");
    }

    /// The job the engine was given, or `None` when it was not started.
    fn job(folder: &Path) -> Option<Job> {
        let job = std::fs::read(folder.join("job.json")).ok()?;
        Some(serde_json::from_slice(&job).expect("a job"))
    }

    fn report(folder: &Path) -> Value {
        let text = std::fs::read(folder.join("r.json")).expect("a report");
        serde_json::from_slice(&text).expect("the report is JSON")
    }

    fn started() -> Event {
        Event::Started { version: VERSION }
    }

    fn picture(file: &str, view: Option<&str>, subjects: &[usize]) -> Event {
        Event::Picture(Picture {
            file: file.into(),
            look: "matte".to_owned(),
            view: view.map(str::to_owned),
            subjects: subjects.to_vec(),
        })
    }

    /// One model that fails is one entry of the report and exit status 1; the rest, the
    /// warnings and every picture are there as the other commands have theirs.
    #[test]
    fn what_the_engine_says_is_said_and_reported() {
        let events = [
            started(),
            Event::Reading(0.5),
            Event::Say("a line".to_owned()),
            Event::Warn("a texture is missing".to_owned()),
            Event::Set("subjects".to_owned(), json!([{ "index": 0 }])),
            picture("out/snap_matte_s0_v0.png", Some("iso"), &[0]),
            Event::Done,
            Event::Failed("it is broken".to_owned()),
            Event::Note("worth knowing".to_owned()),
            Event::Done,
            picture("out/snap_matte.png", None, &[0, 1]),
            Event::Finished,
        ];
        let (folder, binary) = stage("said", &events);
        let line = ["render", "a.fbx", "b.fbx", "c.fbx", "--out", "out"];
        let options = ["--look", "matte", "--singles", "--report", "r.json"];
        let output = run(&binary, &folder, &[&line[..], &options[..]].concat());
        assert_eq!(status(&output), 1);
        let said = String::from_utf8_lossy(&output.stdout);
        let expected = [
            "Drawing 3 models into out.",
            "[1/3] a.fbx",
            "  a line",
            "  Wrote out/snap_matte_s0_v0.png",
            "[2/3] b.fbx",
            "[3/3] c.fbx",
            "  Note: worth knowing",
            "Wrote out/snap_matte.png",
            "Done: 2 drawn, 0 skipped, 1 didn't work. 2 pictures written.",
        ];
        assert_eq!(said.lines().collect::<Vec<_>>(), expected);
        assert_eq!(
            stderr(&output).lines().collect::<Vec<_>>(),
            [
                "  Warning: a texture is missing",
                "  Couldn't draw b.fbx: it is broken"
            ]
        );

        let report = report(&folder);
        assert_eq!(report["schema"], "3d-review.cli-report");
        assert_eq!(report["command"], "render");
        assert_eq!(report["ok"], false);
        assert_eq!(report["problem"], Value::Null);
        for (field, count) in [("models", 3), ("done", 2), ("failed", 1), ("written", 2)] {
            assert_eq!(report[field], count, "{field}");
        }
        assert_eq!(report["framing"], "all");
        assert_eq!(
            report["outputs"],
            json!(["out/snap_matte_s0_v0.png", "out/snap_matte.png"])
        );
        assert_eq!(report["pictures"][0]["view"], "iso");
        assert_eq!(report["pictures"][1]["subjects"], json!([0, 1]));
        let results = &report["results"];
        assert_eq!(results[0]["subjects"][0]["index"], 0);
        assert_eq!(results[0]["notices"], json!(["a texture is missing"]));
        assert_eq!(results[1]["status"], "failed");
        assert_eq!(results[1]["problem"], "it is broken");
        assert_eq!(results[2]["notices"], json!(["worth knowing"]));
    }

    /// Folders, lists and endings come to one job, settled, with what the line leaves
    /// out as usual. An ending that can't be followed in a list costs its own line.
    #[test]
    fn the_engine_gets_every_model_and_option_settled() {
        let done = || Event::Done;
        let events = [started(), done(), done(), done(), done(), Event::Finished];
        let (folder, binary) = stage("job", &events);
        std::fs::create_dir_all(folder.join("more/deep")).expect("folders");
        std::fs::write(folder.join("more/deep/d.glb"), "a model").expect("a file");
        std::fs::write(
            folder.join("list.txt"),
            "b.fbx@lods#all\nc.fbx#top\nnotes.txt\n",
        )
        .expect("a list");
        let line = [
            "render",
            "a.fbx",
            "a.fbx#1",
            "more",
            "--files-from",
            "list.txt",
        ];
        let options = ["--recurse", "--out", "out", "--grid", "--report", "r.json"];
        let output = run(&binary, &folder, &[&line[..], &options[..]].concat());
        assert_eq!(status(&output), 1, "one line can't be followed");
        assert!(
            stderr(&output).starts_with("c.fbx#top: "),
            "{}",
            stderr(&output)
        );

        let job = job(&folder).expect("the engine was started");
        let models: Vec<_> = job
            .models
            .iter()
            .map(|asked| {
                (
                    asked.path.to_str().expect("UTF-8"),
                    asked.name.as_str(),
                    asked.level,
                )
            })
            .collect();
        assert_eq!(
            models,
            [
                ("a.fbx", "a.fbx", Level::Whole),
                ("a.fbx", "a.fbx", Level::One(1)),
                ("more/deep/d.glb", "deep/d.glb", Level::Whole),
                ("b.fbx", "b.fbx", Level::Each),
            ]
        );
        assert!(matches!(job.models[3].stack, Some(Stack::Lods(..))));
        let usual = Drawing {
            out: "out".into(),
            grid: true,
            ..Drawing::default()
        };
        assert_eq!(job.drawing, Some(usual));

        let results = &report(&folder)["results"];
        let files: Vec<&Value> = results
            .as_array()
            .expect("results")
            .iter()
            .map(|result| &result["file"])
            .collect();
        assert_eq!(
            files,
            [
                "c.fbx#top",
                "a.fbx",
                "a.fbx#1",
                "more/deep/d.glb",
                "b.fbx@lods#all"
            ]
        );
    }

    /// `--if-exists` is asked of every sheet before the engine is started.
    #[test]
    fn a_look_whose_sheet_is_there_is_left_out_or_stops_the_run() {
        let events = [started(), Event::Done, Event::Finished];
        let (folder, binary) = stage("there", &events);
        std::fs::create_dir_all(folder.join("out")).expect("a folder");
        std::fs::write(folder.join("out/snap_wire.png"), "mine").expect("a file");
        let render = |look: &str, options: &[&str]| {
            let _ = std::fs::remove_file(folder.join("job.json"));
            let line = ["render", "a.fbx", "--out", "out", "--look", look];
            let line = [&line[..], options, &["--report", "r.json"]].concat();
            run(&binary, &folder, &line)
        };

        let output = render("wire,matte", &[]);
        assert_eq!(status(&output), 1);
        assert!(stderr(&output).contains("snap_wire.png is already there"));
        assert!(job(&folder).is_none(), "nothing was begun");
        assert_eq!(report(&folder)["models"], 0);

        let output = render("wire,matte", &["--if-exists", "skip"]);
        assert_eq!(status(&output), 0, "{}", stderr(&output));
        let drawing = |folder: &Path| job(folder).and_then(|job| job.drawing).expect("to draw");
        assert_eq!(drawing(&folder).looks, [Look::Matte]);

        let output = render("wire", &["--if-exists", "skip"]);
        assert_eq!(status(&output), 0, "{}", stderr(&output));
        assert!(job(&folder).is_none(), "there was nothing to draw");
        let skipped = report(&folder);
        assert_eq!(
            (&skipped["skipped"], &skipped["ok"]),
            (&json!(1), &json!(true))
        );
        // Measuring has nothing to do with what is drawn.
        render("wire", &["--if-exists", "skip", "--inspect"]);
        assert!(job(&folder).is_some_and(|job| job.inspect && job.drawing.is_none()));

        let output = render("wire,matte", &["--if-exists", "replace"]);
        assert_eq!(status(&output), 0, "{}", stderr(&output));
        assert_eq!(drawing(&folder).looks, [Look::Wire, Look::Matte]);
    }

    /// An engine that dies costs the model it was at and the ones after it, each with
    /// the same reason; one that has nothing to draw with says why, once.
    #[test]
    fn an_engine_that_stops_early_leaves_no_model_unaccounted_for() {
        let events = [started(), Event::Done, Event::Say("a line".to_owned())];
        let (folder, binary) = stage("gone", &events);
        let line = ["render", "a.fbx", "b.fbx", "c.fbx", "--out", "out"];
        let line = [&line[..], &["--report", "r.json"]].concat();
        let output = run(&binary, &folder, &line);
        assert_eq!(status(&output), 1);
        let died = report(&folder);
        assert_eq!((&died["done"], &died["failed"]), (&json!(1), &json!(2)));
        let problem = &died["results"][2]["problem"];
        assert!(
            problem
                .as_str()
                .is_some_and(|text| text.contains("stopped before"))
        );

        // Past the last model, it is the run that is not whole.
        answer(&folder, &[started(), Event::Done, Event::Done, Event::Done]);
        let output = run(&binary, &folder, &line);
        assert_eq!(status(&output), 1);
        let late = report(&folder);
        assert_eq!((&late["done"], &late["ok"]), (&json!(3), &json!(false)));
        assert!(late["problem"].is_string());

        let no_device = Event::Stopped("no device".to_owned());
        answer(&folder, &[started(), no_device]);
        let output = run(&binary, &folder, &line);
        assert_eq!(status(&output), 1);
        assert_eq!(stderr(&output).lines().last(), Some("no device"));
        let stopped = report(&folder);
        assert_eq!(stopped["problem"], "no device");
        assert_eq!(stopped["results"], json!([]));

        for other in [
            vec![Event::Started {
                version: VERSION + 1,
            }],
            Vec::new(),
        ] {
            answer(&folder, &other);
            let output = run(&binary, &folder, &line);
            assert_eq!(status(&output), 1);
            assert!(stderr(&output).contains("another version"));
        }
    }

    /// The Mac app's Install Command Line Tool puts a link to the binary on the PATH,
    /// as a Linux install does. The engine is beside the binary, not beside the link.
    #[test]
    fn it_finds_its_engine_when_the_tool_is_started_through_a_link() {
        let events = [started(), Event::Done, Event::Finished];
        let (folder, real) = stage("link", &events);
        let path = folder.join("bin");
        std::fs::create_dir_all(&path).expect("a folder on the PATH");
        let link = path.join("review3d-cli");
        symlink(&real, &link).expect("a link to the binary");
        for program in [&real, &link] {
            let output = run(program, &folder, &["render", "a.fbx", "--out", "out"]);
            let text = stderr(&output);
            assert_eq!(status(&output), 0, "{}: {text}", program.display());
        }
    }
}
