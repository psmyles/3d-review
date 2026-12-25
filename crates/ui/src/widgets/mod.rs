//! Reusable, theme-driven UI primitives shared by the toolbar, option panels and
//! stats overlay. None of these own state — they paint and report interactions.
//!
//! One file per family: [`bar`] the chrome bands, [`card`] the floating stats
//! cards, [`buttons`] buttons and tab strips, [`focus`] the mark on the control
//! that has the keyboard, [`form`] the panel form rows,
//! [`swatch`] the color swatches (the only ones that paint rather than delegate),
//! [`list`] the list rows, [`text`] the text fields, [`thumbnail`] the
//! pooled-texture previews, and [`tooltip`] the one tooltip shape every control
//! uses.

mod bar;
mod buttons;
mod card;
mod focus;
mod form;
mod list;
mod swatch;
mod text;
mod thumbnail;
mod tooltip;

pub(crate) use bar::*;
pub(crate) use buttons::*;
pub(crate) use card::*;
pub(crate) use focus::*;
pub(crate) use form::*;
pub(crate) use list::*;
pub(crate) use swatch::*;
pub(crate) use text::*;
pub(crate) use thumbnail::*;
pub(crate) use tooltip::*;
