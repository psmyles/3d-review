//! What a job asks of a file, loaded: its subjects, each a model to draw and the parts
//! of it to leave out.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use review_batch::load::{Loaded, load};
use review_batch::notices::few;
use review_batch::render::{Asked, Drawing, Event, Level, Stack};
use review_batch::run::Stopped;
use review_batch::stack::{Lods, Target, for_model, load_preset, process, set_lods};
use review_labels::opt::rebind_notes;
use review_localization::tr;
use review_model::glob::GlobSet;
use review_model::{Bounds, ModelData, naming::collider_nodes, naming::node_lod};
use review_optimize::{OpKind, OptStack};
use review_render::{LoadedTextures, imported_textures};

use crate::animation::{self, Posed};
use crate::keys::snapshot as k;

/// How much of a model's share of the work loading its file is, and its textures.
const FILE: f32 = 0.5;
const TEXTURES: f32 = 0.7;

/// One row of a sheet: a model, and the mesh nodes of it hidden from view.
#[derive(Clone)]
pub struct Subject {
    pub label: String,
    pub model: Arc<ModelData>,
    /// Sorted node indices, exactly what the viewer's Outliner eye toggles.
    pub hidden: Vec<u32>,
    /// Sorted node indices drawn as their edges only.
    pub wire: Vec<u32>,
    /// The textures the file's materials name, decoded, as the viewer binds
    /// them on load. Shared by every subject of one file: a processed level
    /// keeps the source's material table.
    pub textures: Arc<LoadedTextures>,
    pub posed: Posed,
}

impl Subject {
    fn new(label: String, model: Arc<ModelData>, textures: &Arc<LoadedTextures>) -> Self {
        Self {
            label,
            model,
            hidden: Vec::new(),
            wire: Vec::new(),
            textures: Arc::clone(textures),
            posed: Posed::default(),
        }
    }

    /// All of `model`, for a test.
    #[cfg(test)]
    pub fn of(model: ModelData) -> Self {
        Self::new(String::new(), Arc::new(model), &Arc::default())
    }

    pub fn bounds(&self) -> Option<Bounds> {
        self.model.visible_bounds(&self.hidden)
    }

    /// What a view of it is framed on: a subject on a clip on its whole motion, as the
    /// viewer does.
    pub fn framed(&self) -> Option<Bounds> {
        self.posed
            .envelope
            .or_else(|| self.bounds())
            .filter(|bounds| !bounds.is_empty())
    }

    /// Triangles and GPU vertices (unique per draw group) of what is shown.
    pub fn counts(&self) -> (usize, usize) {
        self.model
            .mesh_group_stats()
            .iter()
            .filter(|group| self.hidden.binary_search(&group.node).is_err())
            .fold((0, 0), |(triangles, vertices), group| {
                (
                    triangles + group.triangle_count,
                    vertices + group.gpu_vertex_count,
                )
            })
    }
}

/// What every model of a job is loaded for.
pub struct Purpose<'a> {
    /// `None` when nothing is drawn.
    drawing: Option<&'a Drawing>,
    colliders: GlobSet,
    /// The files whose clips every subject can be posed on.
    attached: Vec<(PathBuf, Loaded)>,
}

impl<'a> Purpose<'a> {
    pub fn new(drawing: Option<&'a Drawing>) -> Result<Self, String> {
        let (colliders, attach) = drawing.map_or((&[][..], &[][..]), |drawing| {
            (&drawing.colliders, &drawing.attach)
        });
        let attached = attach
            .iter()
            .map(|path| match load(path, &|_| {}) {
                Ok(loaded) => Ok((path.clone(), loaded)),
                Err(problem) => Err(k::AttachFailed {
                    file: path.display().to_string(),
                    problem,
                }
                .text()),
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            drawing,
            colliders: GlobSet::new(colliders).map_err(|error| error.to_string())?,
            attached,
        })
    }

    /// Load what `asked` names, and make its subjects of it. `say` hears what there is
    /// to say of it, and `progress` how far through it is.
    pub fn subjects(
        &self,
        asked: &Asked,
        say: &dyn Fn(Event),
        progress: &dyn Fn(f32),
    ) -> Result<Vec<Subject>, Stopped> {
        let loaded = load(&asked.path, &|fraction| progress(FILE * fraction))?;
        let textures = Arc::new(match self.drawing {
            Some(_) => textures(asked, &loaded, say),
            None => LoadedTextures::default(),
        });
        for warning in &loaded.warnings {
            say(Event::Warn(warning.clone()));
        }
        progress(TEXTURES);

        let mut subjects = match &asked.stack {
            Some(stack) => {
                let through = |fraction| progress(TEXTURES + (1.0 - TEXTURES) * fraction);
                processed(asked, stack, &loaded, &textures, say, &through)?
            }
            None => levels(asked, loaded.model, &textures),
        };
        if subjects.is_empty() {
            return Err(match asked.level {
                Level::One(level) => k::no_such_level(f64::from(level)),
                Level::Whole | Level::Each => tr(k::NOTHING_MADE).into_owned(),
            }
            .into());
        }
        if let Some(drawing) = self.drawing {
            self.mark_colliders(&mut subjects, say);
            for subject in &mut subjects {
                subject.posed = animation::pose(subject, &self.attached, drawing, say)?;
            }
        }
        Ok(subjects)
    }

    /// Find the parts drawn as their edges, and say which they are: a part that is
    /// meant to be seen can have a collider's name.
    fn mark_colliders(&self, subjects: &mut [Subject], say: &dyn Fn(Event)) {
        let mut names: Vec<String> = Vec::new();
        for subject in subjects {
            let nodes = &subject.model.nodes;
            subject.wire = collider_nodes(&subject.model, &self.colliders)
                .into_iter()
                .filter(|node| subject.hidden.binary_search(node).is_err())
                .collect();
            for &node in &subject.wire {
                let node = &nodes[node as usize];
                if node.mesh_part.is_some() && !names.contains(&node.name) {
                    names.push(node.name.clone());
                }
            }
        }
        if !names.is_empty() {
            say(Event::Note(
                k::Colliders {
                    count: names.len() as f64,
                    names: few(&names),
                }
                .text(),
            ));
        }
    }
}

/// The levels `stack` makes of a file, or the one that is wanted of them.
fn processed(
    asked: &Asked,
    stack: &Stack,
    loaded: &Loaded,
    textures: &Arc<LoadedTextures>,
    say: &dyn Fn(Event),
    progress: &dyn Fn(f32),
) -> Result<Vec<Subject>, Stopped> {
    let (stack_name, stack) = match stack {
        Stack::Preset(path) => {
            let (stack, notes) = load_preset(path)?;
            for note in notes {
                say(Event::Warn(note));
            }
            let name = path.file_stem().unwrap_or(path.as_os_str());
            (name.to_string_lossy().into_owned(), stack)
        }
        Stack::Lods(targets, error) => ("lods".to_owned(), chain(targets, *error)),
    };
    // A preset's per-object settings name the objects of the model it was saved from.
    let (stack, rebind) = for_model(&stack, &loaded.model);
    for note in rebind.map(rebind_notes).unwrap_or_default() {
        say(Event::Warn(note));
    }
    let result = process(loaded, &stack, progress, &|warning| {
        say(Event::Warn(warning));
    })?;
    let wanted = |level: usize| match asked.level {
        Level::Whole | Level::Each => true,
        Level::One(one) => level == one as usize,
    };
    Ok(result
        .lods
        .into_iter()
        .filter(|lod| wanted(lod.level))
        .map(|lod| {
            let label = format!("{} @{stack_name} LOD{}", asked.name, lod.level);
            Subject::new(label, Arc::new(lod.model), textures)
        })
        .collect())
}

/// A LOD chain aimed at `targets`, every level held to `error` if there is one.
fn chain(targets: &[Target], error: Option<f32>) -> OptStack {
    let mut stack = OptStack::default();
    set_lods(&mut stack, &Lods::Levels(targets.to_vec()));
    if let Some(error) = error {
        for op in &mut stack.ops {
            if let OpKind::SimplifyLod(params) = &mut op.kind {
                for level in &mut params.levels {
                    level.target_error = error;
                }
            }
        }
    }
    stack
}

/// A file's subjects by its `_LOD<n>` node suffixes: the selected level, every
/// level, or the whole file at once.
fn levels(asked: &Asked, model: ModelData, textures: &Arc<LoadedTextures>) -> Vec<Subject> {
    let model = Arc::new(model);
    let mesh_nodes: Vec<u32> = model
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| node.mesh_part.is_some())
        .map(|(index, _)| index as u32)
        .collect();
    let there: BTreeSet<u32> = mesh_nodes
        .iter()
        .filter_map(|&node| node_lod(&model, node))
        .collect();
    let only = |level: u32| Subject {
        hidden: mesh_nodes
            .iter()
            .copied()
            .filter(|&node| node_lod(&model, node) != Some(level))
            .collect(),
        ..Subject::new(
            format!("{} LOD{level}", asked.name),
            Arc::clone(&model),
            textures,
        )
    };
    match asked.level {
        Level::One(level) => there
            .contains(&level)
            .then(|| only(level))
            .into_iter()
            .collect(),
        Level::Each if !there.is_empty() => there.into_iter().map(only).collect(),
        Level::Each | Level::Whole => vec![Subject::new(
            asked.name.clone(),
            Arc::clone(&model),
            textures,
        )],
    }
}

/// The textures a model's materials name, found and decoded as the viewer does on
/// load, with a warning for the ones that could not be.
fn textures(asked: &Asked, loaded: &Loaded, say: &dyn Fn(Event)) -> LoadedTextures {
    for missing in &loaded.not_drawn {
        say(Event::Warn(missing.clone()));
    }
    let Some(extras) = &loaded.extras else {
        return LoadedTextures::default();
    };
    let textures =
        imported_textures::load(&loaded.model.materials, extras, Some(&asked.path), None);
    let missing = &textures.planned.missing;
    if !missing.is_empty() {
        say(Event::Warn(
            k::TexturesMissing {
                count: missing.len() as f64,
                names: few(missing),
            }
            .text(),
        ));
    }
    for (texture, reason) in textures.failures() {
        say(Event::Warn(
            k::TextureUnreadable {
                file: texture.key.display().to_string(),
                reason: reason.to_owned(),
            }
            .text(),
        ));
    }
    textures
}
