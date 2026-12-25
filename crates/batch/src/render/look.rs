//! The looks a model can be drawn in.

use review_localization::Key;
use serde::{Deserialize, Serialize};

use crate::keys::batch as k;

/// The one table of them. An entry gives a look's name on the command line - then any
/// other it goes by - and what `--help` says of it.
macro_rules! looks {
    ($($(#[$doc:meta])* $look:ident = $name:literal $(| $also:literal)*, $about:expr;)*) => {
        /// How a model is drawn (`--look`).
        ///
        /// A new one is an entry in the table below, its line in `batch.ftl`, and what
        /// the compiler then asks for: the settings it stands for, in the render engine's
        /// `look.rs`.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        pub enum Look {
            $($(#[$doc])* #[serde(rename = $name)] $look,)*
        }

        impl Look {
            /// Every look, in the order `--help` lists them.
            pub const ALL: &'static [Look] = &[$(Look::$look,)*];

            /// What the command line calls it, and the pictures it is drawn on.
            pub fn name(self) -> &'static str {
                match self {
                    $(Look::$look => $name,)*
                }
            }

            /// What it shows, in a line.
            pub fn about(self) -> Key {
                match self {
                    $(Look::$look => $about,)*
                }
            }

            /// The look called `name`, whatever its case.
            pub fn named(name: &str) -> Option<Look> {
                match name.to_ascii_lowercase().as_str() {
                    $($name $(| $also)* => Some(Look::$look),)*
                    _ => None,
                }
            }
        }
    };
}

looks! {
    /// The viewer's defaults: source materials, image-based lighting, ambient
    /// occlusion, tone mapping.
    Shaded = "shaded", k::LOOK_SHADED;
    /// The same lighting over one uniform matte grey material.
    Matte = "matte", k::LOOK_MATTE;
    /// The interpolated vertex normal as colour, with no lighting at all.
    Normals = "normals", k::LOOK_NORMALS;
    Wire = "wire" | "wireframe", k::LOOK_WIRE;
    ShadedWire = "shaded-wire" | "shaded-wireframe", k::LOOK_SHADED_WIRE;
    /// The UV checker over UV set 0, lit: what texture swim and stretching look like.
    Checker = "checker", k::LOOK_CHECKER;
    /// Each face coloured by its texel density against `--uv-density`.
    TexelDensity = "texel-density", k::LOOK_TEXEL_DENSITY;
    /// Each face coloured by how much its UVs stretch it.
    UvStretch = "uv-stretch", k::LOOK_UV_STRETCH;
    /// A vertex colour channel read as a palette index (`--index`), each corner in the
    /// built-in palette's entry for it, magenta where it is no index.
    Palette = "palette", k::LOOK_PALETTE;
    /// One vertex colour channel alone, as grey: what a bake into it holds.
    Red = "red", k::LOOK_RED;
    Green = "green", k::LOOK_GREEN;
    Blue = "blue", k::LOOK_BLUE;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name two looks shared would only ever find the first, and two looks that say
    /// the same of themselves are one written down twice.
    #[test]
    fn every_look_is_found_by_its_own_name_and_says_what_it_is() {
        for (index, &look) in Look::ALL.iter().enumerate() {
            assert_eq!(Look::named(look.name()), Some(look));
            for &other in &Look::ALL[..index] {
                assert_ne!(look.name(), other.name());
                assert_ne!(look.about().id(), other.about().id());
            }
        }
        assert_eq!(Look::named("Wireframe"), Some(Look::Wire));
        assert_eq!(Look::named("shiny"), None);
    }
}
