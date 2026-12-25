//! One job, from its models read to its pictures written.
//!
//! A model that cannot be loaded or drawn costs itself: it is left off the sheets, and
//! the rest are drawn. Its subjects' rows go on the sheets only once every one of its
//! pictures is made, so a sheet never holds half a model.
//!
//! Views framed on more than the model in them - every subject together, or one of them
//! for all - need every model read before the first is drawn. That is a pass of its own
//! then ([`Ahead`]), and otherwise each model is read, drawn and let go in turn, however
//! many there are.

use std::cell::RefCell;
use std::io::Cursor;
use std::path::Path;

use image::{ImageFormat, RgbaImage};
use review_batch::render::{Asked, COMPARE, Drawing, Event, Frame, Job, Look, Picture};
use review_batch::report::bounds_m;
use review_batch::run::{Stopped, caught, model_size};
use review_localization::tr;
use review_model::Bounds;
use review_optimize::write_bytes_replacing;
use review_render::OrbitCamera;
use serde_json::{Value, json};

use crate::answer;
use crate::capture::Capture;
use crate::compare::NormalError;
use crate::inspect::relate;
use crate::keys::snapshot as k;
use crate::sheet::{self, Row};
use crate::subjects::{Purpose, Subject};

/// The most that is held between reading every model and drawing it, by the size of
/// their files: a model takes up to about 15 times its file's size in memory, and its
/// textures more. One past it is read again when its turn comes.
const MOST_BYTES_HELD: u64 = 64 << 20;

/// How much of a model's turn reading it is, when it is read in its turn.
const READ: f32 = 0.5;

/// Do `job`, telling the CLI what comes of it.
pub fn run(job: &Job) {
    match Work::new(job) {
        Ok(work) => {
            work.run();
            answer::send(&Event::Finished);
        }
        Err(problem) => answer::send(&Event::Stopped(problem)),
    }
}

struct Work<'a> {
    job: &'a Job,
    purpose: Purpose<'a>,
    pictures: Option<Pictures<'a>>,
    /// How many subjects there have been: the next one's number.
    subjects: usize,
    /// The run's first subject, for the others to be measured against: `None` until the
    /// first model is loaded, and after it when it could not be.
    first: Option<First>,
}

/// The run's first subject, and its normals from every view.
struct First {
    subject: Subject,
    normals: Vec<(OrbitCamera, RgbaImage)>,
}

/// What a sheet shows: a look, or how far the normals are from the first subject's.
struct Pictures<'a> {
    drawing: &'a Drawing,
    capture: Capture<'a>,
    /// One for each of the drawing's looks.
    looks: Vec<Sheet>,
    compare: Sheet,
}

/// What the first pass found out about a model.
struct Read {
    /// What there is to say of it, kept for its turn.
    said: Vec<Event>,
    /// Its subjects, or `None` when there was no room to keep them.
    came_to: Result<Option<Vec<Subject>>, Stopped>,
}

/// Every model as the first pass left it, and what the views are framed on.
struct Ahead {
    models: Vec<Read>,
    framed: Result<Bounds, String>,
}

impl<'a> Work<'a> {
    fn new(job: &'a Job) -> Result<Self, String> {
        let drawing = job.drawing.as_ref();
        // The device first: without one, reading the models would be for nothing.
        let pictures = drawing.map(Pictures::new).transpose()?;
        Ok(Self {
            job,
            purpose: Purpose::new(drawing)?,
            pictures,
            subjects: 0,
            first: None,
        })
    }

    fn run(mut self) {
        let frame = self.job.drawing.as_ref().map(|drawing| drawing.frame);
        let together = frame.is_some_and(|frame| frame != Frame::Each) && self.job.models.len() > 1;
        let (mut models, framed) = if together {
            let ahead = self.read_ahead();
            (ahead.models.into_iter(), Some(ahead.framed))
        } else {
            (Vec::new().into_iter(), None)
        };
        for (index, asked) in self.job.models.iter().enumerate() {
            let read = models.next();
            let framed = framed.as_ref();
            answer::send(&match caught(|| self.model(index, asked, read, framed)) {
                Ok(()) => Event::Done,
                Err(Stopped::Failed(problem) | Stopped::Skipped(problem)) => Event::Failed(problem),
            });
        }
        if let Some(pictures) = &mut self.pictures {
            pictures.finish();
        }
        self.say_what_was_not_measured();
    }

    /// Read every model, for what the views are framed on.
    fn read_ahead(&self) -> Ahead {
        let count = self.job.models.len();
        let mut held = 0;
        let mut framed = Vec::new();
        let mut models = Vec::with_capacity(count);
        for (index, asked) in self.job.models.iter().enumerate() {
            let said = RefCell::new(Vec::new());
            let subjects = caught(|| {
                self.purpose
                    .subjects(asked, &|event| said.borrow_mut().push(event), &|fraction| {
                        answer::send(&Event::Reading((index as f32 + fraction) / count as f32));
                    })
            });
            models.push(Read {
                said: said.into_inner(),
                came_to: subjects.map(|subjects| {
                    framed.extend(subjects.iter().map(Subject::framed));
                    let size = model_size(&asked.path);
                    let room = held + size <= MOST_BYTES_HELD;
                    held += if room { size } else { 0 };
                    room.then_some(subjects)
                }),
            });
        }
        let frame = self
            .job
            .drawing
            .as_ref()
            .map_or(Frame::All, |drawing| drawing.frame);
        Ahead {
            models,
            framed: framed_on(frame, &framed),
        }
    }

    /// Draw one model and measure it, from what the first pass `read` of it, if there
    /// was one, and with its views `framed` as that settled.
    fn model(
        &mut self,
        index: usize,
        asked: &Asked,
        read: Option<Read>,
        framed: Option<&Result<Bounds, String>>,
    ) -> Result<(), Stopped> {
        let read_now = read.is_none();
        let kept = match read {
            Some(read) => {
                read.said.iter().for_each(answer::send);
                read.came_to?
            }
            None => None,
        };
        let subjects = match kept {
            Some(subjects) => subjects,
            None => self.purpose.subjects(
                asked,
                &|event| {
                    // What a second reading has to say has been said.
                    if read_now {
                        answer::send(&event);
                    }
                },
                &|fraction| answer::send(&Event::Progress(READ * fraction)),
            )?,
        };
        let numbers = self.subjects..self.subjects + subjects.len();
        self.subjects = numbers.end;

        let mut entries: Vec<Value> = Vec::with_capacity(subjects.len());
        for (number, subject) in numbers.clone().zip(&subjects) {
            let (triangles, gpu_vertices) = subject.counts();
            answer::send(&Event::Say(
                k::Subject {
                    number: number.to_string(),
                    subject: subject.label.clone(),
                    triangles: triangles as f64,
                    vertices: gpu_vertices as f64,
                }
                .text(),
            ));
            entries.push(json!({
                "index": number,
                "label": subject.label,
                "triangles": triangles,
                "gpu_vertices": gpu_vertices,
                "bounds_m": bounds_m(subject.bounds()),
            }));
        }

        let framing = match (&self.job.drawing, framed) {
            (None, _) => Vec::new(),
            (Some(_), Some(framed)) => vec![framed.clone()?; subjects.len()],
            // On its own, whichever of the ways of framing was asked for.
            (Some(drawing), None) => {
                let own: Vec<_> = subjects.iter().map(Subject::framed).collect();
                match drawing.frame {
                    Frame::Each => {
                        let all = framed_on(Frame::All, &own)?;
                        own.into_iter().map(|own| own.unwrap_or(all)).collect()
                    }
                    frame => vec![framed_on(frame, &own)?; subjects.len()],
                }
            }
        };
        let is_first = index == 0;
        if is_first {
            self.first = subjects.first().map(|subject| First {
                subject: subject.clone(),
                normals: Vec::new(),
            });
        }
        if let Some(pictures) = &mut self.pictures {
            let first = self.first.as_mut();
            pictures.draw(numbers.clone(), &subjects, &framing, first, &mut entries)?;
        }
        if self.job.inspect
            && let Some(first) = &self.first
        {
            let measured = entries.iter_mut().zip(numbers.zip(&subjects));
            // The first subject has nothing to be measured against but itself.
            for (entry, (number, subject)) in measured.skip(usize::from(is_first)) {
                let Some(relation) = relate(&first.subject, subject) else {
                    answer::send(&Event::Warn(k::nothing_shown(subject.label.clone())));
                    continue;
                };
                for line in relation.lines(number, &first.subject.label) {
                    answer::send(&Event::Say(line));
                }
                entry["inspection"] = relation.json();
            }
        }
        answer::send(&Event::Set("subjects".to_owned(), json!(entries)));
        Ok(())
    }

    /// `--compare` and `--inspect` measure against the first subject, which there has
    /// to be, and another one.
    fn say_what_was_not_measured(&self) {
        let drawing = self.job.drawing.as_ref();
        if !self.job.inspect && !drawing.is_some_and(|drawing| drawing.compare) {
            return;
        }
        if self.first.is_none() {
            answer::send(&Event::Problem(tr(k::NO_FIRST_SUBJECT).into_owned()));
        } else if self.subjects < 2 {
            answer::send(&Event::Problem(tr(k::ONLY_ONE_SUBJECT).into_owned()));
        }
    }
}

/// What every one of `subjects`' views is framed on, from what each would be alone.
fn framed_on(frame: Frame, subjects: &[Option<Bounds>]) -> Result<Bounds, String> {
    let framed = match frame {
        Frame::Subject(number) => *subjects.get(number).ok_or_else(|| {
            k::NoSuchSubject {
                number: number.to_string(),
                count: subjects.len() as f64,
            }
            .text()
        })?,
        Frame::All | Frame::Each => subjects.iter().copied().flatten().reduce(|a, b| Bounds {
            min: a.min.min(b.min),
            max: a.max.max(b.max),
        }),
    };
    framed.ok_or_else(|| tr(k::NOTHING_TO_FRAME).into_owned())
}

impl<'a> Pictures<'a> {
    fn new(drawing: &'a Drawing) -> Result<Self, String> {
        std::fs::create_dir_all(&drawing.out).map_err(|error| {
            k::FolderFailed {
                folder: drawing.out.display().to_string(),
                reason: error.to_string(),
            }
            .text()
        })?;
        Ok(Self {
            capture: Capture::new(drawing)?,
            looks: drawing
                .looks
                .iter()
                .map(|look| Sheet::new(look.name()))
                .collect(),
            compare: Sheet::new(COMPARE),
            drawing,
        })
    }

    /// Draw every view of every one of `subjects` in every look, and put them on the
    /// sheets once all of them are made.
    fn draw(
        &mut self,
        numbers: std::ops::Range<usize>,
        subjects: &[Subject],
        framing: &[Bounds],
        mut first: Option<&mut First>,
        entries: &mut [Value],
    ) -> Result<(), Stopped> {
        let drawing = self.drawing;
        let pictures = subjects.len() * drawing.looks.len() * drawing.views.len();
        let mut drawn = 0;
        let mut rows: Vec<Vec<Row>> = self.looks.iter().map(|_| Vec::new()).collect();
        let mut compared: Vec<(usize, Row)> = Vec::new();
        for (at, (number, subject)) in numbers.clone().zip(subjects).enumerate() {
            let cameras: Vec<OrbitCamera> = drawing
                .views
                .iter()
                .map(|view| self.capture.camera(view, framing[at]))
                .collect();
            for (&look, rows) in drawing.looks.iter().zip(&mut rows) {
                let mut cells = Vec::with_capacity(cameras.len());
                for (view, &camera) in cameras.iter().enumerate() {
                    let image = self.capture.picture(subject, camera, look)?;
                    if drawing.singles {
                        self.save_single(look, number, view, &image)?;
                    }
                    cells.push(image);
                    drawn += 1;
                    let through = drawn as f32 / pictures as f32;
                    answer::send(&Event::Progress(READ + (1.0 - READ) * through));
                }
                rows.push(Row {
                    label: label(number, subject),
                    cells,
                });
            }
            if let Some(first) = first.as_deref_mut().filter(|_| drawing.compare) {
                if number == 0 {
                    first.normals = cameras
                        .iter()
                        .map(|&camera| {
                            let normals = self.capture.normals(subject, camera)?;
                            Ok((camera, normals))
                        })
                        .collect::<Result<_, String>>()?;
                } else {
                    let row = self.compared(number, subject, first, &mut entries[at])?;
                    compared.push((number, row));
                }
            }
        }
        for (sheet, rows) in self.looks.iter_mut().zip(rows) {
            for (number, row) in numbers.clone().zip(rows) {
                sheet.add(number, row, drawing);
            }
        }
        for (number, row) in compared {
            self.compare.add(number, row, drawing);
        }
        Ok(())
    }

    /// Where `subject`'s normals are not the first subject's, from the same cameras.
    fn compared(
        &mut self,
        number: usize,
        subject: &Subject,
        first: &First,
        entry: &mut Value,
    ) -> Result<Row, String> {
        let mut error = NormalError::default();
        let mut cells = Vec::with_capacity(first.normals.len());
        for (camera, normals) in &first.normals {
            let candidate = self.capture.normals(subject, *camera)?;
            cells.push(error.add_view(normals, &candidate));
        }
        let label = match error.figures() {
            Some(figures) => {
                answer::send(&Event::Say(figures.text(number, &first.subject.label)));
                entry["comparison"] = figures.json();
                k::ComparedLabel {
                    subject: subject.label.clone(),
                    mean: format!("{:.2}", figures.mean),
                    silhouette: format!("{:.2}", figures.silhouette),
                }
                .text()
            }
            None => {
                answer::send(&Event::Warn(k::nothing_in_common(subject.label.clone())));
                subject.label.clone()
            }
        };
        Ok(Row {
            label: format!("[{number}] {label}"),
            cells,
        })
    }

    /// Write one view as a picture of its own.
    fn save_single(
        &self,
        look: Look,
        subject: usize,
        view: usize,
        image: &RgbaImage,
    ) -> Result<(), Stopped> {
        let file = self.drawing.single(look, subject, view);
        match save(self.drawing, &file, image) {
            Ok(()) => answer::send(&Event::Picture(Picture {
                file,
                look: look.name().to_owned(),
                view: Some(self.drawing.views[view].name.clone()),
                subjects: vec![subject],
            })),
            // One that is there already and may stay is no reason to draw no more.
            Err(Stopped::Skipped(reason)) => answer::send(&Event::Say(reason)),
            Err(failed) => return Err(failed),
        }
        Ok(())
    }

    /// Write what is on the sheets still.
    fn finish(&mut self) {
        for sheet in self.looks.iter_mut().chain([&mut self.compare]) {
            sheet.write(self.drawing);
        }
    }
}

/// What a subject's row says: how big it is too, since framed each on its own the
/// pictures no longer do.
fn label(number: usize, subject: &Subject) -> String {
    let bounds = subject.bounds().filter(|bounds| !bounds.is_empty());
    let label = &subject.label;
    match bounds.map(|bounds| bounds.size()) {
        Some(size) => {
            let size = k::Size {
                x: format!("{:.3}", size.x),
                y: format!("{:.3}", size.y),
                z: format!("{:.3}", size.z),
            }
            .text();
            format!("[{number}] {label}  {size}")
        }
        None => format!("[{number}] {label}"),
    }
}

/// The rows of one picture, gathered until there is a sheet full of them.
struct Sheet {
    /// What it goes by in its file's name.
    what: &'static str,
    /// Which one it is, a run with more rows than a sheet holds having several.
    number: usize,
    rows: Vec<Row>,
    subjects: Vec<usize>,
}

impl Sheet {
    fn new(what: &'static str) -> Self {
        Self {
            what,
            number: 1,
            rows: Vec::new(),
            subjects: Vec::new(),
        }
    }

    fn add(&mut self, subject: usize, row: Row, drawing: &Drawing) {
        self.rows.push(row);
        self.subjects.push(subject);
        if self.rows.len() >= sheet::rows_on_one(drawing.size.1) {
            self.write(drawing);
        }
    }

    fn write(&mut self, drawing: &Drawing) {
        if self.rows.is_empty() {
            return;
        }
        let columns: Vec<String> = drawing.views.iter().map(|view| view.name.clone()).collect();
        let image = sheet::compose(&columns, &std::mem::take(&mut self.rows));
        let subjects = std::mem::take(&mut self.subjects);
        let file = drawing.sheet(self.what, self.number);
        self.number += 1;
        answer::send(&match save(drawing, &file, &image) {
            Ok(()) => Event::Picture(Picture {
                file,
                look: self.what.to_owned(),
                view: None,
                subjects,
            }),
            Err(Stopped::Failed(problem) | Stopped::Skipped(problem)) => Event::Problem(problem),
        });
    }
}

/// Write `image` to `file`, if that may be written.
fn save(drawing: &Drawing, file: &Path, image: &RgbaImage) -> Result<(), Stopped> {
    drawing.if_exists.may_write(file)?;
    let mut png = Cursor::new(Vec::new());
    let written = image
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|error| error.to_string())
        .and_then(|()| {
            write_bytes_replacing(file, png.into_inner()).map_err(|error| error.to_string())
        });
    written.map_err(|reason| {
        let file = file.display().to_string();
        k::PictureFailed { file, reason }.text().into()
    })
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::*;

    #[test]
    fn views_are_framed_on_what_was_asked_for() {
        let cube = |at: f32| {
            Some(Bounds {
                min: Vec3::splat(at),
                max: Vec3::splat(at + 1.0),
            })
        };
        let subjects = [cube(0.0), None, cube(4.0)];
        let all = framed_on(Frame::All, &subjects).expect("two to frame");
        assert_eq!((all.min, all.max), (Vec3::ZERO, Vec3::splat(5.0)));
        let one = framed_on(Frame::Subject(2), &subjects).expect("the last");
        assert_eq!(one.min, Vec3::splat(4.0));
        // One that shows nothing, one there is none of, and none at all.
        assert!(framed_on(Frame::Subject(1), &subjects).is_err());
        assert!(framed_on(Frame::Subject(3), &subjects).is_err());
        assert!(framed_on(Frame::All, &[None]).is_err());
    }
}
