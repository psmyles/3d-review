//! A model on disk for a test to open, change, and see opened again - the
//! smallest FBX with named parts in a hierarchy, named materials, and textures
//! beside it - and the viewer, without a window or a GPU, to open it in.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use review_render::{Renderer, RendererConfig};

use crate::App;
use crate::loading::OpenIntent;

/// The viewer without a window: files are read and measured in place rather
/// than on workers, and the material table is the renderer's own.
pub(crate) fn viewer() -> App {
    App {
        renderer: Some(Renderer::new(RendererConfig::default())),
        ..App::default()
    }
}

/// The part of the model on screen called `name`.
pub(crate) fn part(app: &App, name: &str) -> usize {
    let nodes = &app.scene_model.nodes;
    let found = nodes.iter().position(|node| node.name == name);
    found.unwrap_or_else(|| panic!("no part is called {name}"))
}

/// A folder of the test's own with one model in it, removed when it is dropped.
pub(crate) struct TestScene {
    dir: PathBuf,
}

/// One part of the model, a triangle: its name, the name of the part it is
/// under, and the material it wears.
pub(crate) struct Part(
    pub(crate) &'static str,
    pub(crate) Option<&'static str>,
    pub(crate) &'static str,
);

/// One material: its name, its color, and the file its color texture is in.
pub(crate) struct Paint(
    pub(crate) &'static str,
    pub(crate) [f32; 3],
    pub(crate) Option<&'static str>,
);

impl TestScene {
    /// `test` names the folder, so two tests running at once do not share one.
    pub(crate) fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("review_app_{test}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("make the test's folder");
        Self { dir }
    }

    pub(crate) fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// The model's own file.
    pub(crate) fn model(&self) -> PathBuf {
        self.file("Crate.fbx")
    }

    /// Write a small texture of one color, as a paint program saving it does.
    pub(crate) fn paint_texture(&self, name: &str, color: [u8; 4]) -> PathBuf {
        let path = self.file(name);
        image::RgbaImage::from_pixel(4, 4, image::Rgba(color))
            .save(&path)
            .expect("write the texture");
        path
    }

    /// Write the model, as an exporter does each time the artist exports it.
    /// Several parts of one name are fine; a part goes under the last one before
    /// it with its parent's name.
    pub(crate) fn export(&self, parts: &[Part], paints: &[Paint]) -> PathBuf {
        let path = self.model();
        std::fs::write(&path, fbx(parts, paints, &self.dir)).expect("write the model");
        path
    }

    /// Open the model in `app`, and draw the frame after it.
    pub(crate) fn open_in(&self, app: &mut App) {
        app.open_files(vec![self.model()], OpenIntent::NewSession);
        app.observe_edit_state();
    }

    /// The model was exported again, and `app`, which has it open, noticed.
    pub(crate) fn reload_in(&self, app: &mut App) {
        app.open_files(vec![self.model()], OpenIntent::Reload);
        app.observe_edit_state();
    }
}

impl Drop for TestScene {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn fbx(parts: &[Part], paints: &[Paint], dir: &Path) -> String {
    let mut objects = String::new();
    let mut links = String::new();
    let part_id = |index: usize| 1000 + index;
    let paint_id = |index: usize| 3000 + index;
    for (index, Part(name, parent, paint)) in parts.iter().enumerate() {
        let (part, mesh) = (part_id(index), 2000 + index);
        let _ = write!(
            objects,
            r#"
    Geometry: {mesh}, "Geometry::{name}", "Mesh" {{
        Vertices: *9 {{ a: {index},0,0,{index}.5,0,0,{index},1,0 }}
        PolygonVertexIndex: *3 {{ a: 0,1,-3 }}
        LayerElementMaterial: 0 {{
            MappingInformationType: "AllSame"
            ReferenceInformationType: "IndexToDirect"
            Materials: *1 {{ a: 0 }}
        }}
        Layer: 0 {{ LayerElement: {{ Type: "LayerElementMaterial" TypedIndex: 0 }} }}
    }}
    Model: {part}, "Model::{name}", "Mesh" {{ Version: 232 }}"#
        );
        let above = parent.map_or(0, |parent| {
            let above = parts[..index].iter().rposition(|part| part.0 == parent);
            part_id(above.expect("a part comes after the one it is under"))
        });
        let worn = paints.iter().position(|candidate| candidate.0 == *paint);
        let worn = paint_id(worn.expect("a part wears one of the materials"));
        let _ = write!(
            links,
            r#"
    C: "OO",{part},{above}
    C: "OO",{mesh},{part}
    C: "OO",{worn},{part}"#
        );
    }
    for (index, Paint(name, [r, g, b], texture)) in paints.iter().enumerate() {
        let paint = paint_id(index);
        let _ = write!(
            objects,
            r#"
    Material: {paint}, "Material::{name}", "" {{
        ShadingModel: "phong"
        Properties70: {{ P: "DiffuseColor", "Color", "", "A",{r},{g},{b} }}
    }}"#
        );
        if let Some(texture) = texture {
            let id = 4000 + index;
            let file = dir.join(texture);
            let file = file.display();
            let _ = write!(
                objects,
                r#"
    Texture: {id}, "Texture::{texture}", "" {{
        Type: "TextureVideoClip"
        FileName: "{file}"
        RelativeFilename: "{texture}"
    }}"#
            );
            let _ = write!(links, "\n    C: \"OP\",{id},{paint}, \"DiffuseColor\"");
        }
    }
    format!(
        r#"; FBX 7.4.0 project file
FBXHeaderExtension: {{
    FBXVersion: 7400
}}
Objects: {{{objects}
}}
Connections: {{{links}
}}
"#
    )
}

/// The file reads as the scene it was written from, or every test over one
/// proves nothing.
#[test]
fn a_test_scene_opens_as_it_was_written() {
    let scene = TestScene::new("test_scene");
    scene.paint_texture("wood.png", [200, 100, 50, 255]);
    let path = scene.export(
        &[
            Part("Body", None, "Wood"),
            Part("Door", Some("Body"), "Glass"),
        ],
        &[
            Paint("Wood", [1.0, 0.5, 0.25], Some("wood.png")),
            Paint("Glass", [0.0, 0.0, 1.0], None),
        ],
    );
    let model = review_import::load_model(&path).expect("the test scene opens");
    let part = |name: &str| {
        let found = model.nodes.iter().position(|node| node.name == name);
        found.expect("the part is there")
    };
    assert_eq!(model.nodes[part("Door")].parent, Some(part("Body")));
    assert_eq!(model.stats.triangle_count, 2);
    let names: Vec<&str> = model.materials.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["Wood", "Glass"]);
    let base_color = review_model::MaterialMap::BaseColor;
    assert!(model.materials[0].map(base_color).is_some());
    assert!(model.materials[1].map(base_color).is_none());
}
