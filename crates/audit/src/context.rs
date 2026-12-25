//! What a check reads: the model, the parts of it the rule is about, and the
//! per-model tables several checks share, built once per run on first use.

use std::borrow::Cow;
use std::sync::OnceLock;

use glam::{Mat4, Vec3};
use review_model::extras::{MeshExtras, SourceExtras, UvSetExtras};
use review_model::topology::logical_ids;
use review_model::{Bounds, CancelToken, GltfSource, ModelData, NodeKind};

use crate::finding::Skip;
use crate::profile::AuditProfile;
use crate::roles::Roles;
use crate::rule::{Parts, RuleId};

/// What one run reads.
#[derive(Clone, Copy)]
pub struct AuditInput<'a> {
    pub model: &'a ModelData,
    /// The source-property capture, when the load produced one. Rules that need
    /// it report `NotEvaluated(SourcePropertiesUnavailable)` without it.
    pub extras: Option<&'a SourceExtras>,
}

/// One run's tables, whichever rule reads them.
pub(crate) struct Tables<'a> {
    input: AuditInput<'a>,
    cancel: Option<&'a CancelToken>,
    threads: usize,
    roles: Roles,
    /// `None` where the model's own map says it.
    logical: OnceLock<Option<Vec<u32>>>,
    source_corner: OnceLock<Vec<u32>>,
    corner_node: OnceLock<Vec<u32>>,
    node_bounds: OnceLock<Vec<Bounds>>,
    synthetic: OnceLock<Vec<bool>>,
    triangles: Lists,
    faces: Lists,
}

/// A list of elements per node: every part's, and the rendered parts' alone.
#[derive(Default)]
struct Lists {
    all: OnceLock<Vec<Vec<u32>>>,
    rendered: OnceLock<Vec<Vec<u32>>>,
}

impl Lists {
    fn get(
        &self,
        parts: Parts,
        roles: &Roles,
        build: impl FnOnce() -> Vec<Vec<u32>>,
    ) -> &[Vec<u32>] {
        let all = self.all.get_or_init(build);
        if parts == Parts::All || !roles.any_collision() {
            return all;
        }
        self.rendered.get_or_init(|| {
            all.iter()
                .enumerate()
                .map(|(node, list)| {
                    if roles.is_collision(node) {
                        Vec::new()
                    } else {
                        list.clone()
                    }
                })
                .collect()
        })
    }
}

impl<'a> Tables<'a> {
    pub fn new(
        input: AuditInput<'a>,
        profile: &AuditProfile,
        cancel: Option<&'a CancelToken>,
        threads: usize,
    ) -> Self {
        Self {
            input,
            cancel,
            threads: threads.max(1),
            roles: Roles::new(input.model, profile),
            logical: OnceLock::new(),
            source_corner: OnceLock::new(),
            corner_node: OnceLock::new(),
            node_bounds: OnceLock::new(),
            synthetic: OnceLock::new(),
            triangles: Lists::default(),
            faces: Lists::default(),
        }
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.is_some_and(CancelToken::is_cancelled)
    }

    /// What `rule`'s check reads.
    pub fn context(&self, rule: RuleId) -> Context<'_> {
        Context {
            model: self.input.model,
            extras: self.input.extras,
            parts: rule.parts(),
            tables: self,
        }
    }
}

/// One rule's view of the run. Its per-part lists hold only the parts the rule
/// looks at ([`RuleId::parts`]), so a check need not ask what a part is.
pub(crate) struct Context<'a> {
    pub model: &'a ModelData,
    pub extras: Option<&'a SourceExtras>,
    parts: Parts,
    tables: &'a Tables<'a>,
}

/// What the file itself holds for one part, as opposed to what import filled in.
pub(crate) struct Authored<'a> {
    pub node: usize,
    pub normals: bool,
    pub tangents: bool,
    /// The part's UV sets, in the file's order.
    pub uv_sets: Cow<'a, [UvSetExtras]>,
}

impl<'a> Context<'a> {
    pub fn cancelled(&self) -> bool {
        self.tables.cancelled()
    }

    /// Whether the rule looks at node `index`.
    pub fn in_scope(&self, index: usize) -> bool {
        self.parts == Parts::All || !self.tables.roles.is_collision(index)
    }

    /// Whether node `index` is part of what is drawn up close: not a collision
    /// mesh, nor a level that stands in for a more detailed one.
    pub fn at_full_detail(&self, index: usize) -> bool {
        self.tables.roles.at_full_detail(index)
    }

    /// Whether node `index` has a less detailed level to switch to.
    pub fn has_next_lod(&self, index: usize) -> bool {
        self.tables.roles.has_next_lod(index)
    }

    /// Per render corner, the point of the surface it is: what two faces that
    /// meet have in common.
    pub fn logical(&self) -> &'a [u32] {
        self.tables
            .logical
            .get_or_init(|| match logical_ids(self.model) {
                Cow::Borrowed(_) => None,
                Cow::Owned(ids) => Some(ids),
            })
            .as_deref()
            .unwrap_or(&self.model.corner_to_logical)
    }

    /// Per render corner, the file's own vertex it came from: what the skin, and
    /// a report's vertex numbers, are kept by. In a glTF file that is not one
    /// point of the surface but one of its copies there ([`logical_ids`]).
    pub fn source_vertex(&self) -> &'a [u32] {
        if self.model.corner_to_logical.len() == self.model.vertices.len() {
            &self.model.corner_to_logical
        } else {
            self.logical()
        }
    }

    /// Per source vertex, one render corner that carries it (`u32::MAX` for a
    /// vertex no corner references).
    pub fn source_corner(&self) -> &'a [u32] {
        self.tables.source_corner.get_or_init(|| {
            let source = self.source_vertex();
            let count = source
                .iter()
                .filter(|&&id| id != u32::MAX)
                .map(|&id| id as usize + 1)
                .max()
                .unwrap_or(0)
                .max(self.model.stats.vertex_count);
            let mut corners = vec![u32::MAX; count];
            for (corner, &id) in source.iter().enumerate() {
                if let Some(slot) = corners.get_mut(id as usize)
                    && *slot == u32::MAX
                {
                    *slot = corner as u32;
                }
            }
            corners
        })
    }

    /// Per node, the triangles it owns; none for a part the rule leaves out.
    pub fn node_triangles(&self) -> &'a [Vec<u32>] {
        self.tables
            .triangles
            .get(self.parts, &self.tables.roles, || {
                review_model::measure::node_triangles(self.model)
            })
    }

    /// Per node, the polygons it owns — triangles standing in for a model with
    /// no face topology; none for a part the rule leaves out.
    pub fn node_faces(&self) -> &'a [Vec<u32>] {
        self.tables.faces.get(self.parts, &self.tables.roles, || {
            let model = self.model;
            if model.faces.is_empty() {
                return review_model::measure::node_triangles(model);
            }
            let mut lists = vec![Vec::new(); model.nodes.len()];
            if let Some(face_nodes) = model.face_nodes() {
                for (face, node) in face_nodes.into_iter().enumerate() {
                    if let Some(list) = lists.get_mut(node as usize) {
                        list.push(face as u32);
                    }
                }
            }
            lists
        })
    }

    /// Per node, the bounds of the triangles it owns.
    pub fn node_bounds(&self) -> &'a [Bounds] {
        self.tables
            .node_bounds
            .get_or_init(|| review_model::measure::node_bounds(self.model))
    }

    /// Per render corner, the node of a triangle that uses it.
    pub fn corner_node(&self) -> &'a [u32] {
        self.tables.corner_node.get_or_init(|| {
            let model = self.model;
            let mut nodes = vec![u32::MAX; model.vertices.len()];
            let triangle_count = model.indices.len() / 3;
            if model.triangles.node.len() == triangle_count {
                for (triangle, corners) in model.indices.as_chunks::<3>().0.iter().enumerate() {
                    for &corner in corners {
                        if let Some(slot) = nodes.get_mut(corner as usize) {
                            *slot = model.triangles.node[triangle];
                        }
                    }
                }
            }
            nodes
        })
    }

    /// The authored nodes the rule looks at, in index order: not the ones the
    /// importer made up.
    pub fn authored_nodes(&self) -> impl Iterator<Item = usize> + '_ {
        let synthetic = self.tables.synthetic.get_or_init(|| {
            (0..self.model.nodes.len())
                .map(|index| review_model::hierarchy::is_synthetic(self.model, self.extras, index))
                .collect()
        });
        (0..self.model.nodes.len()).filter(move |&index| !synthetic[index] && self.in_scope(index))
    }

    /// The file's own top level, less the parts the rule leaves out.
    pub fn roots(&self) -> Vec<usize> {
        let mut roots = review_model::hierarchy::authored_roots(self.model, self.extras);
        roots.retain(|&index| self.in_scope(index));
        roots
    }

    /// The nodes above node `index`, nearest first.
    pub fn ancestors(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        let nodes = &self.model.nodes;
        let parent = |index: usize| nodes.get(index)?.parent;
        std::iter::successors(parent(index), move |&above| parent(above))
            // A hierarchy that loops would never end.
            .take(nodes.len())
    }

    /// The captured parts the rule looks at, or `None` without a capture.
    pub fn meshes(&self) -> Option<impl Iterator<Item = &'a MeshExtras> + '_> {
        let extras = self.extras?;
        Some(
            extras
                .meshes
                .iter()
                .filter(|mesh| self.in_scope(mesh.node as usize)),
        )
    }

    /// What the file holds for each part the rule looks at, in node order: from
    /// the capture, or from the vertices a glTF file is kept with. `None` for a
    /// model that has neither.
    pub fn authored(&self) -> Option<Vec<Authored<'a>>> {
        if let Some(meshes) = self.meshes() {
            return Some(
                meshes
                    .map(|mesh| Authored {
                        node: mesh.node as usize,
                        normals: mesh.normals_authored,
                        tangents: mesh.tangents_authored,
                        uv_sets: Cow::Borrowed(mesh.uv_sets.as_slice()),
                    })
                    .collect(),
            );
        }
        let source = self.model.gltf.as_deref()?;
        Some(
            self.node_triangles()
                .iter()
                .enumerate()
                .filter(|(_, triangles)| !triangles.is_empty())
                .map(|(node, triangles)| self.authored_in_gltf(source, node, triangles))
                .collect(),
        )
    }

    /// What a glTF file holds for part `node`. Its primitives each carry their own
    /// attributes, so the part has one only where they all do.
    fn authored_in_gltf(
        &self,
        source: &GltfSource,
        node: usize,
        triangles: &[u32],
    ) -> Authored<'a> {
        let vertices = &source.vertices;
        let ids = self.source_vertex();
        let every = |has: &dyn Fn(usize) -> bool| {
            triangles.iter().all(|&triangle| {
                let first = triangle as usize * 3;
                self.model.indices[first..first + 3]
                    .iter()
                    .all(|&corner| has(ids[corner as usize] as usize))
            })
        };
        fn present<T>(values: &[Option<T>], at: usize) -> bool {
            values.get(at).is_some_and(Option::is_some)
        }
        Authored {
            node,
            normals: every(&|at| present(&vertices.normals, at)),
            tangents: every(&|at| present(&vertices.tangents, at)),
            uv_sets: vertices
                .uvs
                .iter()
                .enumerate()
                .map(|(index, set)| UvSetExtras {
                    // A set is its number in glTF. It has no name to compare.
                    name: String::new(),
                    index: index as u32,
                    has_values: every(&|at| present(set, at)),
                })
                .collect(),
        }
    }

    /// The transform that took node `index`'s geometry into the (bind-pose)
    /// world the vertex buffer holds.
    pub fn geometry_to_world(&self, index: usize) -> Mat4 {
        let node = self
            .model
            .nodes
            .get(index)
            .map_or(Mat4::IDENTITY, |node| node.transform);
        let geometry = self
            .extras
            .and_then(|extras| extras.nodes.get(index))
            .map_or(Mat4::IDENTITY, |extras| extras.geometry_to_node);
        node * geometry
    }

    /// The world position of node `index`'s pivot.
    pub fn node_position(&self, index: usize) -> Vec3 {
        self.model
            .nodes
            .get(index)
            .map_or(Vec3::ZERO, |node| node.transform.w_axis.truncate())
    }

    /// Whether node `index` carries a skin: a skinned mesh, as opposed to a
    /// static one.
    pub fn is_skinned(&self, index: usize) -> bool {
        self.model.skin.as_ref().is_some_and(|skin| {
            skin.deformers
                .iter()
                .any(|deformer| deformer.mesh_node as usize == index)
        }) || self
            .model
            .gltf
            .as_ref()
            .and_then(|gltf| gltf.nodes.get(index))
            .is_some_and(|node| node.skinned)
    }

    /// Why a check on the skin of a model without one does not run: there is
    /// none, or import does not read the one there is.
    pub fn no_skin(&self) -> Skip {
        if (0..self.model.nodes.len()).any(|index| self.is_skinned(index)) {
            Skip::SkinNotRead
        } else {
            Skip::NoSkin
        }
    }

    /// The kind of node `index`.
    pub fn kind(&self, index: usize) -> NodeKind {
        self.model
            .nodes
            .get(index)
            .map_or(NodeKind::Other, |node| node.kind)
    }

    /// Map `f` over every node index in parallel, keeping node order — the
    /// shape every per-object check takes. `None` when the run was cancelled
    /// part way.
    pub fn par_nodes<T: Send>(&self, f: impl Fn(usize) -> T + Sync) -> Option<Vec<T>> {
        let count = self.model.nodes.len();
        let threads = self.tables.threads;
        if threads <= 1 || count < 2 {
            let mut values = Vec::with_capacity(count);
            for index in 0..count {
                if self.cancelled() {
                    return None;
                }
                values.push(f(index));
            }
            return Some(values);
        }
        let next = std::sync::atomic::AtomicUsize::new(0);
        let chunks = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..threads.min(count) {
                scope.spawn(|| {
                    let mut local = Vec::new();
                    loop {
                        if self.cancelled() {
                            break;
                        }
                        let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if index >= count {
                            break;
                        }
                        local.push((index, f(index)));
                    }
                    if let Ok(mut chunks) = chunks.lock() {
                        chunks.push(local);
                    }
                });
            }
        });
        let mut slots: Vec<Option<T>> = (0..count).map(|_| None).collect();
        for chunk in chunks.into_inner().ok()? {
            for (index, value) in chunk {
                slots[index] = Some(value);
            }
        }
        slots.into_iter().collect()
    }
}
