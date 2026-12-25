//! ASCII FBX scenes, for the suites that need one built to hold exactly the
//! thing they pin.

use std::path::Path;

use review_model::{ModelData, SourceExtras};

/// A whole ASCII FBX file. `unit_scale_factor` is FBX's centimetres per unit.
pub fn scene(unit_scale_factor: f64, objects: &str, connections: &str) -> String {
    format!(
        r#"; FBX 7.4.0 project file
FBXHeaderExtension:  {{
	FBXHeaderVersion: 1003
	FBXVersion: 7400
}}
GlobalSettings:  {{
	Version: 1000
	Properties70:  {{
		P: "UpAxis", "int", "Integer", "",1
		P: "UpAxisSign", "int", "Integer", "",1
		P: "FrontAxis", "int", "Integer", "",2
		P: "FrontAxisSign", "int", "Integer", "",1
		P: "CoordAxis", "int", "Integer", "",0
		P: "CoordAxisSign", "int", "Integer", "",1
		P: "UnitScaleFactor", "double", "Number", "",{unit_scale_factor}
		P: "OriginalUnitScaleFactor", "double", "Number", "",{unit_scale_factor}
	}}
}}
Objects:  {{
{objects}
}}
Connections:  {{
{connections}
}}
"#
    )
}

/// One extra layer element of a quad: `kind` its FBX name (`LayerElementUV`),
/// `values_name` its array (`UV`), `index` its layer index.
pub fn layer(
    kind: &str,
    index: u32,
    name: &str,
    values_name: &str,
    values: &str,
    count: usize,
) -> String {
    format!(
        r#"		{kind}: {index} {{
			Version: 101
			Name: "{name}"
			MappingInformationType: "ByPolygonVertex"
			ReferenceInformationType: "Direct"
			{values_name}: *{count} {{
				a: {values}
			}}
		}}
"#
    )
}

/// A unit quad in the XY plane with normals and its `layers`, plus a `Layer`
/// block per entry of `bindings` (`(layer index, element kinds)`).
pub fn quad(id: u64, layers: &str, bindings: &[(u32, &[&str])]) -> String {
    let mut blocks = String::new();
    for (index, kinds) in bindings {
        blocks.push_str(&format!("\t\tLayer: {index} {{\n\t\t\tVersion: 100\n"));
        for kind in *kinds {
            blocks.push_str(&format!(
                "\t\t\tLayerElement:  {{\n\t\t\t\tType: \"{kind}\"\n\t\t\t\tTypedIndex: {index}\n\t\t\t}}\n"
            ));
        }
        blocks.push_str("\t\t}\n");
    }
    format!(
        r#"	Geometry: {id}, "Geometry::Quad{id}", "Mesh" {{
		Vertices: *12 {{
			a: 0,0,0,1,0,0,1,1,0,0,1,0
		}}
		PolygonVertexIndex: *4 {{
			a: 0,1,2,-4
		}}
		LayerElementNormal: 0 {{
			Version: 101
			Name: ""
			MappingInformationType: "ByPolygonVertex"
			ReferenceInformationType: "Direct"
			Normals: *12 {{
				a: 0,0,1,0,0,1,0,0,1,0,0,1
			}}
		}}
{layers}{blocks}	}}
"#
    )
}

/// The first UV set of a quad, named `name`.
pub fn uv_layer(index: u32, name: &str) -> String {
    layer("LayerElementUV", index, name, "UV", "0,0,1,0,1,1,0,1", 8)
}

/// A mesh node with `properties` lines in its `Properties70`.
pub fn model(id: u64, name: &str, properties: &str) -> String {
    format!(
        r#"	Model: {id}, "Model::{name}", "Mesh" {{
		Version: 232
		Properties70:  {{
{properties}		}}
	}}
"#
    )
}

pub fn scaling(scale: [f64; 3]) -> String {
    format!(
        "\t\t\tP: \"Lcl Scaling\", \"Lcl Scaling\", \"\", \"A\",{},{},{}\n",
        scale[0], scale[1], scale[2]
    )
}

/// `C: "OO"` lines for `(child, parent)` pairs.
pub fn links(pairs: &[(u64, u64)]) -> String {
    pairs
        .iter()
        .map(|(child, parent)| format!("\tC: \"OO\",{child},{parent}\n"))
        .collect()
}

/// Write `text` to `dir` and import it with its capture, or `None` when this
/// build cannot import (the common skip rule).
pub fn import(dir: &Path, name: &str, text: &str) -> Option<(ModelData, SourceExtras)> {
    let path = dir.join(format!("{name}.fbx"));
    std::fs::write(&path, text).expect("write the scene");
    super::load_full(&path)
}
