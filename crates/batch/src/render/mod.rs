//! What `review3d-cli render` asks of the render engine, and what it hears back.
//!
//! The engine (`review3d-render`, `crates/snapshot`) is a program of its own beside
//! the CLI, so that no other command needs a GPU. These types are all the two say to
//! each other:
//!
//! 1. The CLI starts the engine with no arguments, writes one [`Job`] to its standard
//!    input as JSON, and closes it. The job is settled: every option read and checked,
//!    every folder looked in, every name it writes to agreed on.
//! 2. The engine answers on its standard output, one [`Event`] a line, each JSON. The
//!    first is [`Event::Started`] with the version it speaks, and the last is
//!    [`Event::Finished`], or [`Event::Stopped`] when it could not begin. In between,
//!    what it has to say of each model comes in the job's order and ends in
//!    [`Event::Done`] or [`Event::Failed`].
//!
//! The engine's text is in the reader's language already. Its standard error is the
//! CLI's own, for what the graphics layer logs. An engine that ends any other way has
//! crashed, and a CLI that is gone is an engine's reason to stop: its next event has
//! nowhere to go.
//!
//! None of this is for anyone else. The two ship together and change together: a
//! change to these types is a new [`VERSION`], so that a stray engine from another
//! install is told apart from a fault.

mod look;

use std::path::PathBuf;

use review_model::naming::COLLIDER_NAMES;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use look::Look;

use crate::outputs::IfExists;
use crate::stack::Target;

/// The version of the job and the events.
pub const VERSION: u32 = 1;

/// What a sheet of `--compare` goes by where a look's sheet goes by the look's name.
pub const COMPARE: &str = "compare";

/// One run of the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub version: u32,
    pub models: Vec<Asked>,
    /// Measure each subject's vertices against the first one's (`--inspect`).
    pub inspect: bool,
    /// `None` when nothing is drawn (`--no-render`).
    pub drawing: Option<Drawing>,
}

/// A model of the run, and which of it is wanted. What it comes to, one or several
/// levels, are the run's *subjects*: the rows of a sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Asked {
    pub path: PathBuf,
    /// What its subjects are called.
    pub name: String,
    /// What is run over it first.
    pub stack: Option<Stack>,
    pub level: Level,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Stack {
    /// A saved preset (`@props.json`).
    Preset(PathBuf),
    /// A LOD chain aimed at these targets, with an error limit for every level or the
    /// usual one (`@lods:0.5,0.25/0.02`).
    Lods(Vec<Target>, Option<f32>),
}

/// Which of a file's `_LOD<n>` levels, or of a stack's, is wanted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Level {
    /// The whole file as one subject, or every level a stack makes.
    #[default]
    Whole,
    /// Every level as a subject of its own (`#all`).
    Each,
    /// One of them (`#2`, `#LOD2`).
    One(u32),
}

/// What is drawn of every subject, and where it goes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Drawing {
    /// The folder the pictures go in, and what their names start with.
    pub out: PathBuf,
    pub name: String,
    pub if_exists: IfExists,
    /// Each a picture of its own.
    pub looks: Vec<Look>,
    /// Also measure each subject's shading normals against the first one's, and draw
    /// where they differ.
    pub compare: bool,
    /// Also write each view of each subject as a picture of its own.
    pub singles: bool,
    /// The size of one view, in pixels.
    pub size: (u32, u32),
    pub views: Vec<View>,
    pub frame: Frame,
    /// Pixels of each view the viewer's chrome would cover on the left, top, right and
    /// bottom.
    pub chrome: [u32; 4],
    pub background: Background,
    /// Leave the background out, so that a view's alpha is the scene's coverage.
    pub transparent: bool,
    pub grid: bool,
    pub skeleton: bool,
    /// The names of the parts drawn as their edges.
    pub colliders: Vec<String>,
    /// The parts and bones drawn as selected, by name.
    pub select: Vec<String>,
    /// The channel [`Look::Palette`] reads.
    pub index: Index,
    /// The side of one of [`Look::Checker`]'s squares, in metres.
    pub checker_square: Option<f32>,
    /// UV units per metre the layout is meant to have.
    pub uv_density: f32,
    /// Animation files whose clips every subject can be posed on, after its own.
    pub attach: Vec<PathBuf>,
    pub clip: Option<Clip>,
    /// The clip's animation curves, drawn like this.
    pub curves: Option<CurveStyle>,
}

/// What is drawn when nothing says otherwise.
impl Default for Drawing {
    fn default() -> Self {
        Self {
            out: PathBuf::new(),
            name: "snap".to_owned(),
            if_exists: IfExists::default(),
            looks: vec![Look::Shaded],
            compare: false,
            singles: false,
            size: (800, 600),
            views: ["iso", "iso-back"]
                .into_iter()
                .filter_map(View::named)
                .collect(),
            frame: Frame::default(),
            chrome: [0; 4],
            background: Background::default(),
            transparent: false,
            grid: false,
            skeleton: false,
            colliders: COLLIDER_NAMES.map(str::to_owned).to_vec(),
            select: Vec::new(),
            index: Index::default(),
            checker_square: None,
            uv_density: 1.0,
            attach: Vec::new(),
            clip: None,
            curves: None,
        }
    }
}

impl Drawing {
    /// The file of a sheet: `what` is a look's name or [`COMPARE`], and `number` counts
    /// from 1, a run with more rows than a sheet holds going on in the next.
    pub fn sheet(&self, what: &str, number: usize) -> PathBuf {
        let number = match number {
            1 => String::new(),
            more => format!("_{more}"),
        };
        self.out.join(format!("{}_{what}{number}.png", self.name))
    }

    /// The file one view of one subject goes to by itself.
    pub fn single(&self, look: Look, subject: usize, view: usize) -> PathBuf {
        let (name, look) = (&self.name, look.name());
        self.out
            .join(format!("{name}_{look}_s{subject}_v{view}.png"))
    }
}

/// What each view is framed on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Frame {
    /// Every subject together, so that their sizes compare.
    #[default]
    All,
    /// Each subject on its own, so that every one fills its picture.
    Each,
    /// One subject, for all of them.
    Subject(usize),
}

/// Where the camera looks from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct View {
    /// What it is called over its column of a sheet.
    pub name: String,
    pub yaw_degrees: f32,
    pub pitch_degrees: f32,
    pub zoom: f32,
    /// A point to centre on, in `0..1` of what is framed; `None` keeps the middle.
    pub focus: Option<[f32; 3]>,
}

impl View {
    /// The views with a name of their own, with the yaw and the pitch of each in
    /// degrees. The viewer's home view is the first: the eye up in the +X/+Z octant,
    /// looking down, which is what a negative pitch is.
    pub const NAMED: &'static [(&'static str, f32, f32)] = &[
        ("iso", 45.0, -35.264),
        ("iso-back", 225.0, -35.264),
        ("front", 0.0, -10.0),
        ("back", 180.0, -10.0),
        ("left", -90.0, -10.0),
        ("right", 90.0, -10.0),
        ("top", 0.0, -85.0),
        ("bottom", 0.0, 85.0),
    ];

    /// The view called `name`, whatever its case.
    pub fn named(name: &str) -> Option<Self> {
        let (name, yaw_degrees, pitch_degrees) = *Self::NAMED
            .iter()
            .find(|(known, ..)| known.eq_ignore_ascii_case(name))?;
        Some(Self {
            name: name.to_owned(),
            yaw_degrees,
            pitch_degrees,
            zoom: 1.0,
            focus: None,
        })
    }
}

/// What is behind the model: the viewer's own choices.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Background {
    Black,
    #[default]
    Grey25,
    Grey50,
    Grey75,
    White,
    Gradient,
}

/// A vertex colour channel holding an index.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    /// 0 red, 1 green, 2 blue, 3 alpha.
    pub channel: u8,
    /// It was painted as an sRGB colour and stored linear.
    pub srgb: bool,
}

/// A frame of a clip, both counted from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clip {
    pub index: usize,
    pub frame: usize,
}

/// How animation curves are drawn; what is left out is as the viewer starts with it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct CurveStyle {
    pub smooth: bool,
    pub width: Option<f32>,
    pub opacity: Option<f32>,
    pub dot_size: Option<f32>,
}

/// One line of the engine's answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Event {
    /// The engine is there, and speaks this version.
    Started {
        version: u32,
    },
    /// How far it is with reading every model, which comes before anything is drawn
    /// when the views are framed on more than the model in them.
    Reading(f32),

    /// Of the model whose turn it is: what a [`Turn`](crate::run::Turn) takes.
    Say(String),
    Warn(String),
    Note(String),
    Set(String, Value),
    Progress(f32),
    /// The model is drawn, and the next one's turn comes.
    Done,
    /// It is not, and why.
    Failed(String),

    /// A picture was written.
    Picture(Picture),
    /// Something of the run went wrong that is no one model's doing.
    Problem(String),
    /// That was all.
    Finished,
    /// Nothing can be drawn, and why. It comes before any model's turn.
    Stopped(String),
}

/// A picture the engine wrote.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    pub file: PathBuf,
    /// The look's name, or [`COMPARE`].
    pub look: String,
    /// The view a single one shows; `None` for a sheet, which has them all.
    pub view: Option<String>,
    /// The subjects on it, by their number in the run.
    pub subjects: Vec<usize>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawing() -> Drawing {
        Drawing {
            out: "out".into(),
            name: "snap".to_owned(),
            if_exists: IfExists::Skip,
            looks: Look::ALL.to_vec(),
            compare: true,
            singles: true,
            size: (640, 480),
            views: vec![View {
                name: "30,-20".to_owned(),
                yaw_degrees: 30.0,
                pitch_degrees: -20.0,
                zoom: 1.1,
                focus: Some([0.5, 0.1, 0.0]),
            }],
            frame: Frame::Subject(2),
            chrome: [1, 2, 3, 4],
            background: Background::Gradient,
            transparent: true,
            grid: true,
            skeleton: true,
            colliders: vec!["*_hull".to_owned()],
            select: vec!["pelvis".to_owned()],
            index: Index {
                channel: 3,
                srgb: true,
            },
            checker_square: Some(0.1),
            uv_density: 0.7,
            attach: vec!["walk.fbx".into()],
            clip: Some(Clip { index: 1, frame: 4 }),
            curves: Some(CurveStyle {
                smooth: true,
                width: Some(0.3),
                ..CurveStyle::default()
            }),
        }
    }

    /// What the CLI writes is what the engine reads, whatever a line asks for.
    #[test]
    fn a_job_arrives_as_it_was_sent() {
        let job = Job {
            version: VERSION,
            models: vec![Asked {
                path: "props/crate.fbx".into(),
                name: "crate.fbx".to_owned(),
                stack: Some(Stack::Lods(
                    vec![Target::Share(0.5), Target::Triangles(90)],
                    None,
                )),
                level: Level::One(1),
            }],
            inspect: true,
            drawing: Some(drawing()),
        };
        let sent = serde_json::to_vec(&job).expect("a job is JSON");
        let read: Job = serde_json::from_slice(&sent).expect("the engine reads it");
        assert_eq!(read, job);
    }

    /// An event is a line, so nothing it carries may break one.
    #[test]
    fn an_event_is_one_line_whatever_it_says() {
        let event = Event::Failed("two\nlines".to_owned());
        let sent = serde_json::to_string(&event).expect("an event is JSON");
        assert_eq!(sent.lines().count(), 1);
        let read: Event = serde_json::from_str(&sent).expect("the CLI reads it");
        assert_eq!(read, event);
    }

    #[test]
    fn a_sheet_that_goes_on_is_numbered_from_the_second() {
        let drawing = drawing();
        for (file, name) in [
            (drawing.sheet("wire", 1), "snap_wire.png"),
            (drawing.sheet("wire", 2), "snap_wire_2.png"),
            (drawing.single(Look::Wire, 3, 0), "snap_wire_s3_v0.png"),
        ] {
            assert_eq!(file, PathBuf::from("out").join(name));
        }
    }
}
