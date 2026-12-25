//! `review3d-cli render`: pictures of models through the viewer's own renderer.
//!
//! The GPU work is the render engine's (`crates/snapshot`), a program of its own
//! beside this one. It is a separate process so that every other command stays
//! free of a GPU: linking the renderer here would make `optimize` on a headless
//! build machine need a Vulkan loader it never uses. One call still starts the
//! GPU once for every model it is given.
//!
//! Everything else is here: the options, the models, what is written where, and the
//! account of it. The engine is handed one job and tells back what comes of it
//! (`review_batch::render`), so to add a look is to add it there, and an option is an
//! entry below, a field of the job, and what the engine does with it.

mod ending;
mod engine;
mod values;

use std::path::PathBuf;

use review_batch::inputs::{Ending, Model};
use review_batch::outputs::IfExists;
use review_batch::render::{
    Asked, Background, COMPARE, Clip, CurveStyle, Drawing, Event, Frame, Index, Look, Picture,
    VERSION, View,
};
use review_batch::report::Status;
use review_batch::run::{Job, Run, Stopped, Turn};
use review_batch::{Common, console, render};
use review_localization::{Key, tr};
use serde_json::{Value, json};

use self::engine::Engine;
use self::values::{
    Colliders, above_zero, chrome, clip, colliders, curve_style, file_name, files, looks, names,
    size, subject, views,
};
use crate::args::ModelCommand;
use crate::args::help::Table;
use crate::args::options::{Line, Options, either, list, nothing, options, value, word, word_or};
use crate::args::values::path;
use crate::keys::cli as k;

/// How much of the run reading every model is, when that comes before any is drawn.
const READ: f32 = 0.4;

options! {
    /// Which pictures are made, and where they go.
    pub(crate) struct Pictures(k::HELP_GROUP_PICTURES) {
        /// Empty when the line has none, which it must have if anything is drawn.
        out: PathBuf = "--out", value(k::HELP_VALUE_FOLDER, path), k::HELP_OPTION_PICTURES_OUT;
        name: Option<String> =
            "--name", value(k::HELP_VALUE_TEXT, file_name), k::HELP_OPTION_NAME;
        look: Vec<Look> = "--look", list(",", k::HELP_VALUE_LOOKS, looks), k::HELP_OPTION_LOOK;
        views: Vec<View> =
            "--views", list(";", k::HELP_VALUE_VIEWS, views), k::HELP_OPTION_VIEWS;
        size: Option<(u32, u32)> =
            "--size", value(k::HELP_VALUE_SIZE, size), k::HELP_OPTION_SIZE;
        frame: Frame =
            "--frame",
            word_or(
                &[("all", Frame::All), ("each", Frame::Each)],
                k::HELP_VALUE_NUMBER,
                subject,
            ),
            k::HELP_OPTION_FRAME;
        /// Also write each view of each model as a picture of its own.
        singles: bool = "--singles", nothing(), k::HELP_OPTION_SINGLES;
        if_exists: IfExists =
            "--if-exists",
            word(&[
                ("fail", IfExists::Fail),
                ("skip", IfExists::Skip),
                ("replace", IfExists::Replace),
            ]),
            k::HELP_OPTION_PICTURES_IF_EXISTS;
    }
}

options! {
    /// What is in every picture beside the model as the look has it.
    pub(crate) struct Scene(k::HELP_GROUP_SCENE) {
        background: Background =
            "--background",
            word(&[
                ("black", Background::Black),
                ("grey25", Background::Grey25),
                ("grey50", Background::Grey50),
                ("grey75", Background::Grey75),
                ("white", Background::White),
                ("gradient", Background::Gradient),
            ]),
            k::HELP_OPTION_BACKGROUND;
        transparent: bool = "--transparent", nothing(), k::HELP_OPTION_TRANSPARENT;
        grid: bool = "--grid", nothing(), k::HELP_OPTION_GRID;
        skeleton: bool = "--skeleton", nothing(), k::HELP_OPTION_SKELETON;
        colliders: Colliders =
            "--colliders", list(",", k::HELP_VALUE_COLLIDERS, colliders), k::HELP_OPTION_COLLIDERS;
        select: Vec<String> =
            "--select", list(",", k::HELP_VALUE_NAMES, names), k::HELP_OPTION_SELECT;
        chrome: [u32; 4] =
            "--chrome", value(k::HELP_VALUE_EDGES, chrome), k::HELP_OPTION_CHROME;
        /// The side of the checker's squares, in metres.
        checker_square: Option<f32> =
            "--checker-square",
            value(k::HELP_VALUE_METRES, above_zero),
            k::HELP_OPTION_CHECKER_SQUARE;
        uv_density: Option<f32> =
            "--uv-density", value(k::HELP_VALUE_NUMBER, above_zero), k::HELP_OPTION_UV_DENSITY;
        index: Index =
            "--index",
            word(&[
                ("r", Index { channel: 0, srgb: false }),
                ("g", Index { channel: 1, srgb: false }),
                ("b", Index { channel: 2, srgb: false }),
                ("a", Index { channel: 3, srgb: false }),
                ("r:srgb", Index { channel: 0, srgb: true }),
                ("g:srgb", Index { channel: 1, srgb: true }),
                ("b:srgb", Index { channel: 2, srgb: true }),
                ("a:srgb", Index { channel: 3, srgb: true }),
            ]),
            k::HELP_OPTION_INDEX;
    }
}

options! {
    /// The pose the models are drawn in.
    pub(crate) struct Animation(k::HELP_GROUP_ANIMATION) {
        clip: Option<Clip> = "--clip", value(k::HELP_VALUE_CLIP, clip), k::HELP_OPTION_CLIP;
        attach: Vec<PathBuf> =
            "--attach",
            list(",", k::HELP_VALUE_FILES, files),
            k::HELP_OPTION_ATTACH;
        curves: bool = "--curves", nothing(), k::HELP_OPTION_CURVES;
        curve_style: CurveStyle =
            "--curve-style", value(k::HELP_VALUE_STYLE, curve_style), k::HELP_OPTION_CURVE_STYLE;
    }
}

options! {
    /// How the models differ from the first.
    pub(crate) struct Measured(k::HELP_GROUP_MEASURED) {
        compare: bool = "--compare", nothing(), k::HELP_OPTION_COMPARE;
        inspect: bool = "--inspect", nothing(), k::HELP_OPTION_INSPECT;
        no_render: bool = "--no-render", nothing(), k::HELP_OPTION_NO_RENDER;
    }
}

#[derive(Debug, Default)]
pub(crate) struct Render {
    pictures: Pictures,
    scene: Scene,
    animation: Animation,
    measured: Measured,
}

impl ModelCommand for Render {
    const WORD: &'static str = "render";
    const SUMMARY: Key = k::HELP_COMMAND_RENDER;
    const USAGE: &'static [Key] = &[k::HELP_USAGE_RENDER];
    const FAILED: fn(String, String) -> String =
        |file, problem| k::RenderFailed { file, problem }.text();
    const ENDING: Option<Ending> = Some(ending::ENDING);

    fn groups(&mut self) -> Vec<&mut dyn Options> {
        vec![
            &mut self.pictures,
            &mut self.scene,
            &mut self.animation,
            &mut self.measured,
        ]
    }

    fn tables() -> Vec<Table> {
        let looks = Look::ALL
            .iter()
            .map(|look| (look.name().to_owned(), tr(look.about()).into_owned()));
        let endings = [
            ("@<preset.json>", k::HELP_ENDING_PRESET),
            ("@lods:0.5,0.25/0.02", k::HELP_ENDING_LODS),
            ("#<n>", k::HELP_ENDING_LEVEL),
            ("#all", k::HELP_ENDING_ALL),
        ];
        let endings = endings.map(|(name, about)| (name.to_owned(), tr(about).into_owned()));
        vec![
            (k::HELP_GROUP_LOOKS, looks.collect()),
            (k::HELP_GROUP_ENDINGS, endings.to_vec()),
        ]
    }

    fn check(&self, line: &Line, _: bool) -> Result<(), String> {
        let Self {
            pictures,
            scene,
            animation,
            measured,
        } = self;
        if measured.no_render {
            let groups: [&dyn Options; 3] = [pictures, scene, animation];
            let drawn = groups.iter().flat_map(|group| group.specs());
            let mut drawn = drawn.map(|spec| spec.name).chain(["--compare"]);
            return match drawn.find(|option| line.gives(option)) {
                Some(option) => Err(k::usage_draws_nothing(option.to_owned())),
                None => Ok(()),
            };
        }
        if pictures.out.as_os_str().is_empty() {
            return Err(tr(k::USAGE_PICTURES_NEED_OUT).into_owned());
        }
        let look = |look| pictures.look.contains(&look);
        let sized = either("--look texel-density", "--checker-square");
        line.has_use_for(&[
            ("--transparent", "--singles", pictures.singles),
            ("--checker-square", "--look checker", look(Look::Checker)),
            (
                "--uv-density",
                &sized,
                look(Look::TexelDensity) || scene.checker_square.is_some(),
            ),
            ("--index", "--look palette", look(Look::Palette)),
            ("--attach", "--clip", animation.clip.is_some()),
            ("--curves", "--clip", animation.clip.is_some()),
            ("--curve-style", "--curves", animation.curves),
        ])?;
        let (width, height) = self.drawing().size;
        let [left, top, right, bottom] = scene.chrome;
        let covers = |a: u32, b: u32, whole: u32| a.saturating_add(b) >= whole;
        if covers(left, right, width) || covers(top, bottom, height) {
            return Err(tr(k::USAGE_CHROME_COVERS_ALL).into_owned());
        }
        Ok(())
    }

    fn run(&self, common: &Common, run: &mut Run) -> Result<bool, String> {
        let Some(program) = engine::find() else {
            run.refuse(tr(k::RENDER_NO_ENGINE).into_owned());
            return Ok(false);
        };
        let models = run.models(common);
        if models.is_empty() {
            return Ok(true);
        }
        let mut asked = Vec::with_capacity(models.len());
        for model in &models {
            let (stack, level) = ending::read(&model.ending)?;
            asked.push(Asked {
                path: model.path.clone(),
                name: model.relative.display().to_string(),
                stack,
                level,
            });
        }
        let jobs: Vec<Job<()>> = models.iter().map(|model| Job::new(model, ())).collect();
        let (drawing, all_there) = self.wanted()?;
        let mut drawn = Drawn::default();
        if drawing.is_none()
            && !self.measured.inspect
            && let Some(reason) = all_there
        {
            run.follow(&jobs, |(), _| Err(Stopped::Skipped(reason.clone())));
        } else {
            self.start_line(&models, &drawing);
            let job = render::Job {
                version: VERSION,
                models: asked,
                inspect: self.measured.inspect,
                drawing,
            };
            let mut engine = Engine::start(program, &job)?;
            drawn.listen(&mut engine, run, &jobs)?;
        }
        if self.measured.no_render {
            console::say(
                &k::RenderMeasured {
                    done: run.count(Status::Done) as f64,
                    failed: run.count(Status::Failed) as f64,
                }
                .text(),
            );
        } else {
            drawn.sum_up(run, self.pictures.frame);
        }
        Ok(true)
    }
}

impl Render {
    /// What the options come to, as the engine takes it.
    fn drawing(&self) -> Drawing {
        let Self {
            pictures,
            scene,
            animation,
            measured,
        } = self;
        let usual = Drawing::default();
        let or = |given: &[_], usual| {
            if given.is_empty() {
                usual
            } else {
                given.to_vec()
            }
        };
        Drawing {
            out: pictures.out.clone(),
            name: pictures.name.clone().unwrap_or(usual.name),
            if_exists: pictures.if_exists,
            looks: or(&pictures.look, usual.looks),
            compare: measured.compare,
            singles: pictures.singles,
            size: pictures.size.unwrap_or(usual.size),
            views: match pictures.views.is_empty() {
                true => usual.views,
                false => pictures.views.clone(),
            },
            frame: pictures.frame,
            chrome: scene.chrome,
            background: scene.background,
            transparent: scene.transparent,
            grid: scene.grid,
            skeleton: scene.skeleton,
            colliders: match &scene.colliders {
                Colliders::Usual => usual.colliders,
                Colliders::None => Vec::new(),
                Colliders::Named(names) => names.clone(),
            },
            select: scene.select.clone(),
            index: scene.index,
            checker_square: scene.checker_square,
            uv_density: scene.uv_density.unwrap_or(usual.uv_density),
            attach: animation.attach.clone(),
            clip: animation.clip,
            curves: animation.curves.then_some(animation.curve_style),
        }
    }

    /// What there is to draw once `--if-exists` has had its say about each sheet, and
    /// why there is nothing when that is it.
    ///
    /// Asked before the engine is started: a sheet is a look's, whatever the models, so
    /// one that is there already is a look that need not be drawn, and one that may not
    /// be written is a run that need not begin.
    fn wanted(&self) -> Result<(Option<Drawing>, Option<String>), String> {
        if self.measured.no_render {
            return Ok((None, None));
        }
        let mut drawing = self.drawing();
        let mut there = None;
        let mut wanted = |what: &str| match drawing.if_exists.may_write(&drawing.sheet(what, 1)) {
            Ok(()) => Ok(true),
            Err(Stopped::Skipped(reason)) => {
                there.get_or_insert(reason);
                Ok(false)
            }
            Err(Stopped::Failed(problem)) => Err(problem),
        };
        let mut looks = Vec::new();
        for &look in &drawing.looks {
            if wanted(look.name())? {
                looks.push(look);
            }
        }
        let compare = drawing.compare && wanted(COMPARE)?;
        drawing.looks = looks;
        drawing.compare = compare;
        let any = !drawing.looks.is_empty() || compare;
        Ok((any.then_some(drawing), there))
    }

    fn start_line(&self, models: &[Model], drawing: &Option<Drawing>) {
        let count = models.len() as f64;
        console::say(&match drawing {
            Some(drawing) => k::RenderStart {
                count,
                out: drawing.out.display().to_string(),
            }
            .text(),
            None => k::render_measuring(count),
        });
    }
}

/// What the engine wrote.
#[derive(Default)]
struct Drawn {
    pictures: Vec<Picture>,
}

impl Drawn {
    /// Pass on what `engine` says until it ends, or say why it did nothing.
    fn listen(
        &mut self,
        engine: &mut Engine,
        run: &mut Run,
        jobs: &[Job<()>],
    ) -> Result<(), String> {
        while let Some(&Event::Reading(fraction)) = engine.peek() {
            run.ahead(READ * fraction);
            engine.next();
        }
        if let Some(Event::Stopped(problem)) = engine.peek() {
            return Err(problem.clone());
        }
        let mut problems = Vec::new();
        run.follow(jobs, |(), turn| self.model(engine, turn, &mut problems));
        let whole = loop {
            match engine.next() {
                Some(Event::Picture(picture)) => self.pictures.push(picture),
                Some(Event::Problem(problem)) => problems.push(problem),
                Some(Event::Finished) => break true,
                Some(_) => {}
                None => break false,
            }
        };
        for picture in self
            .pictures
            .iter()
            .filter(|picture| picture.view.is_none())
        {
            console::say(&k::render_wrote(picture.file.display().to_string()));
        }
        // Said of the model it stopped on, unless it was past the last.
        if !whole && run.count(Status::Failed) == 0 {
            problems.push(tr(k::RENDER_ENGINE_GONE).into_owned());
        }
        for problem in problems {
            run.stop(problem);
        }
        Ok(())
    }

    /// One model's turn.
    fn model(
        &mut self,
        engine: &mut Engine,
        turn: &Turn<'_>,
        problems: &mut Vec<String>,
    ) -> Result<(), Stopped> {
        while let Some(event) = engine.next() {
            match event {
                Event::Say(text) => turn.say(text),
                Event::Warn(text) => turn.warn(text),
                Event::Note(text) => turn.note(text),
                Event::Set(key, value) => turn.set(&key, value),
                Event::Progress(fraction) => turn.progress(fraction),
                Event::Done => return Ok(()),
                Event::Failed(problem) => return Err(problem.into()),
                Event::Picture(picture) => {
                    if picture.view.is_some() {
                        turn.say(k::render_wrote(picture.file.display().to_string()));
                    }
                    self.pictures.push(picture);
                }
                Event::Problem(problem) => problems.push(problem),
                Event::Started { .. } | Event::Reading(_) | Event::Finished | Event::Stopped(_) => {
                }
            }
        }
        Err(tr(k::RENDER_ENGINE_GONE).into_owned().into())
    }

    /// The last line, and the run's own part of the report.
    fn sum_up(self, run: &mut Run, frame: Frame) {
        console::say(
            &k::RenderDone {
                done: run.count(Status::Done) as f64,
                skipped: run.count(Status::Skipped) as f64,
                failed: run.count(Status::Failed) as f64,
                pictures: self.pictures.len() as f64,
            }
            .text(),
        );
        run.total("written", json!(self.pictures.len()));
        let outputs = self
            .pictures
            .iter()
            .map(|picture| picture.file.display().to_string());
        run.total("outputs", outputs.collect());
        let pictures = self.pictures.iter().map(|picture| {
            json!({
                "file": picture.file.display().to_string(),
                "look": picture.look,
                "view": picture.view,
                "subjects": picture.subjects,
            })
        });
        run.total("pictures", pictures.collect());
        let framing = match frame {
            Frame::All => Value::from("all"),
            Frame::Each => Value::from("each"),
            Frame::Subject(number) => Value::from(number),
        };
        run.total("framing", framing);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{Command, OverModels, Parsed, parse, read_line};

    fn drawing(line: &str) -> Drawing {
        let line = format!("a.fbx --out o {line}");
        let command: OverModels<Render> = read_line(&line).expect(&line);
        command.own.drawing()
    }

    /// A line that says nothing of a thing gets what `Drawing` starts with, so the two
    /// can't come to differ.
    #[test]
    fn what_a_line_leaves_out_is_as_usual() {
        let usual = Drawing {
            out: "o".into(),
            ..Drawing::default()
        };
        assert_eq!(drawing(""), usual);
        assert_eq!(drawing("--look= --views= --colliders= --size="), usual);
    }

    #[test]
    fn lists_go_on_when_given_again() {
        let looks = |line: &str| drawing(line).looks;
        assert_eq!(looks("--look wire,Matte"), [Look::Wire, Look::Matte]);
        assert_eq!(
            looks("--look wire --look matte --look= --look wireframe,red"),
            [Look::Wire, Look::Matte, Look::Red],
            "each once"
        );
        let views = |line: &str| -> Vec<String> {
            let views = drawing(line).views.into_iter();
            views.map(|view| view.name).collect()
        };
        assert_eq!(
            views("--views iso,Front;30,-20"),
            ["iso", "front", "30,-20"]
        );
        assert_eq!(views("--views top --views 1,2,3"), ["top", "1,2,3"]);
        assert_eq!(drawing("--size 16x16 --size 64X32").size, (64, 32));
    }

    /// An option with nothing to act on is said to be one, and what it takes.
    #[test]
    fn an_option_given_for_nothing_is_refused() {
        let read = |line: &str| {
            read_line::<OverModels<Render>>(&format!("a.fbx {line}"))
                .map_or_else(|why| why, |_| String::new())
        };
        for (idle, needed) in [
            ("--transparent", "--singles"),
            ("--checker-square 1", "--look checker"),
            ("--uv-density 2", "--look texel-density"),
            ("--index g", "--look palette"),
            ("--attach walk.fbx", "--clip 0"),
            ("--curves", "--clip 0"),
            ("--curve-style smooth", "--curves --clip 0"),
        ] {
            let (option, _) = idle.split_once(' ').unwrap_or((idle, ""));
            let (missing, _) = needed.split_once(" --").unwrap_or((needed, ""));
            let missing = missing.trim_end_matches(" 0");
            let why = read(&format!("--out o {idle}"));
            assert!(
                why.contains(option) && why.contains(missing),
                "{idle}: {why}"
            );
            assert_eq!(read(&format!("--out o {idle} {needed}")), "");
            // An empty value is the option left out.
            if idle != option {
                assert_eq!(read(&format!("--out o {option}=")), "");
            }
        }
        let sized = "--out o --uv-density 2 --checker-square 1 --look checker";
        assert_eq!(read(sized), "");

        for idle in [
            "--out o",
            "--look wire",
            "--select a",
            "--clip 0",
            "--compare",
        ] {
            let why = read(&format!("--no-render {idle}"));
            let option = idle.split(' ').next().expect("an option");
            assert!(
                why.contains(option) && why.contains("--no-render"),
                "{idle}: {why}"
            );
        }
        assert_eq!(read("--no-render --inspect --recurse --report r.json"), "");
    }

    #[test]
    fn values_come_to_what_the_engine_is_asked() {
        let drawing = drawing(
            "--views 30,-20,0,0.5,0.1,1 --frame 2 --clip 1:4 --curves --look palette \
             --curve-style smooth:2:0.5 --index a:srgb --colliders none --chrome 1,2,3,4",
        );
        let view = &drawing.views[0];
        assert_eq!((view.yaw_degrees, view.pitch_degrees), (30.0, -20.0));
        assert_eq!(view.zoom, 0.01, "short of nothing at all");
        assert_eq!(view.focus, Some([0.5, 0.1, 1.0]));
        assert_eq!(drawing.frame, Frame::Subject(2));
        assert_eq!(drawing.clip, Some(Clip { index: 1, frame: 4 }));
        let curves = CurveStyle {
            smooth: true,
            width: Some(2.0),
            opacity: Some(0.5),
            dot_size: None,
        };
        assert_eq!(drawing.curves, Some(curves));
        assert_eq!((drawing.index.channel, drawing.index.srgb), (3, true));
        assert!(drawing.colliders.is_empty());
        assert_eq!(drawing.chrome, [1, 2, 3, 4]);
    }

    /// The parts engines take for collisions are drawn as such unless a line says
    /// otherwise.
    #[test]
    fn colliders_have_their_usual_names_until_others_are_given() {
        assert!(drawing("").colliders.iter().any(|name| name == "UCX_*"));
        assert_eq!(
            drawing("--colliders *_col,phys?").colliders,
            ["*_col", "phys?"]
        );
    }

    /// Whoever looks for a look or a view finds it in `--help` and in the reference,
    /// and what `--help` shows of an ending is one.
    #[test]
    fn every_look_and_view_is_listed_wherever_they_are_chosen() {
        let line = ["render", "--help"].map(Into::into);
        let Ok(Parsed::Help(help)) = parse(&line) else {
            panic!("no help")
        };
        let reference = include_str!("../../../../docs/cli.md");
        let reference = reference
            .split("\n## ")
            .find(|section| section.starts_with("render"))
            .expect("docs/cli.md describes `render`");
        let words = |text: &str, name: &str| {
            text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                .any(|word| word == name)
        };
        let views = View::NAMED.iter().map(|(name, ..)| *name);
        for name in Look::ALL.iter().map(|look| look.name()).chain(views) {
            assert!(words(&help, name), "--help leaves out {name}");
            assert!(words(reference, name), "docs/cli.md leaves out {name}");
        }
        let (_, endings) = OverModels::<Render>::tables().pop().expect("the endings");
        for (ending, _) in endings {
            let ending = ending.replace("<n>", "2");
            ending::read(&ending).unwrap_or_else(|error| panic!("{ending}: {error}"));
        }
    }
}
