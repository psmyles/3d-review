//! The real overlay, run headlessly one egui pass at a time, for the suites that
//! click what it paints and read back what changed. What to click is found by the
//! icon or the text on it, as a person finds it.
//!
//! Each suite uses a subset of what is here, and a `tests/common` module is
//! compiled into every test binary that declares it.

#![allow(dead_code)]

use std::sync::Arc;

use egui::epaint::ClippedShape;
use egui::{Event, PointerButton, Pos2, RawInput};
use review_audit::{
    AuditReport, ElementSet, Offender, RuleId, RuleResult, Severity, Status, Threshold,
};
use review_model::ModelData;
use review_render::OrbitCamera;
use review_ui::{UiOutput, UiState};

pub struct Harness {
    pub ctx: egui::Context,
    pub state: UiState,
    pub model: ModelData,
    /// The window's size in points.
    pub window: egui::Vec2,
    time: f64,
    /// Every textured rect the last pass painted - the toolbar's icons - with
    /// the name of its texture (`assets.rs`).
    pub icons: Vec<(String, egui::Rect)>,
    /// Every text the last pass painted, with where it went.
    pub texts: Vec<(String, egui::Rect)>,
    /// Every text the last pass had to cut short to fit its place.
    pub cut_off: Vec<String>,
    /// Every plainly filled rect the last pass painted, with its colour.
    pub fills: Vec<(egui::Color32, egui::Rect)>,
    /// Everything the last pass painted, in paint order.
    pub shapes: Vec<ClippedShape>,
    /// What every pass so far asked the application for.
    pub outputs: Vec<UiOutput>,
}

/// A report in which the first object fails each of `rules`.
pub fn failing(rules: &[RuleId]) -> Arc<AuditReport> {
    Arc::new(AuditReport {
        results: rules
            .iter()
            .map(|&rule| RuleResult {
                rule,
                status: Status::Fail,
                severity: Severity::Warning,
                measured: None,
                threshold: Threshold::None,
                offenders: vec![Offender::elements(Some(0), ElementSet::None)],
                total: 1,
                truncated: false,
                measure_key: 0,
            })
            .collect(),
        ..Default::default()
    })
}

impl Harness {
    pub fn new() -> Self {
        let ctx = egui::Context::default();
        review_ui::init_style(&ctx);
        Self {
            ctx,
            state: UiState::default(),
            model: ModelData::default(),
            window: egui::vec2(1280.0, 800.0),
            time: 0.0,
            icons: Vec::new(),
            texts: Vec::new(),
            cut_off: Vec::new(),
            fills: Vec::new(),
            shapes: Vec::new(),
            outputs: Vec::new(),
        }
    }

    pub fn screen(&self) -> egui::Rect {
        egui::Rect::from_min_size(Pos2::ZERO, self.window)
    }

    /// One egui pass delivering `events`, a 60 Hz frame after the last: a press
    /// held longer than egui's click limit would not count as a click.
    pub fn pass(&mut self, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let input = RawInput {
            time: Some(self.time),
            screen_rect: Some(self.screen()),
            events,
            ..Default::default()
        };
        let state = &mut self.state;
        let model = &self.model;
        let outputs = &mut self.outputs;
        let mut output = self.ctx.run_ui(input, |ui| {
            outputs.push(review_ui::draw_overlay(
                ui,
                state,
                OrbitCamera::default(),
                model,
                None,
                None,
            ));
        });
        // No renderer here, so the texture deltas are deliberately dropped.
        output.textures_delta.clear();

        let names: Vec<(egui::TextureId, String)> = self
            .ctx
            .tex_manager()
            .read()
            .allocated()
            .map(|(id, meta)| (*id, meta.name.clone()))
            .collect();
        self.icons.clear();
        self.texts.clear();
        self.cut_off.clear();
        self.fills.clear();
        for clipped in &output.shapes {
            self.collect(&clipped.shape, &names);
        }
        self.shapes = output.shapes;
    }

    fn collect(&mut self, shape: &egui::Shape, names: &[(egui::TextureId, String)]) {
        match shape {
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    self.collect(shape, names);
                }
            }
            egui::Shape::Rect(rect) if rect.brush.is_some() => {
                let texture = rect.fill_texture_id();
                if let Some((_, name)) = names.iter().find(|(id, _)| *id == texture) {
                    self.icons.push((name.clone(), rect.rect));
                }
            }
            egui::Shape::Rect(rect) => self.fills.push((rect.fill, rect.rect)),
            egui::Shape::Text(text) => {
                let rect = text.galley.rect.translate(text.pos.to_vec2());
                self.texts.push((text.galley.text().to_owned(), rect));
                if text.galley.elided {
                    self.cut_off.push(text.galley.text().to_owned());
                }
            }
            _ => {}
        }
    }

    /// Where `text` was painted, if it was: the first place, in paint order.
    pub fn text(&self, text: &str) -> Option<egui::Rect> {
        self.texts
            .iter()
            .find(|(painted, _)| painted == text)
            .map(|&(_, rect)| rect)
    }

    pub fn painted(&self, text: &str) -> bool {
        self.text(text).is_some()
    }

    /// Where the icon called `name` was painted, if it was.
    pub fn icon(&self, name: &str) -> Option<egui::Rect> {
        self.icons
            .iter()
            .find(|(painted, _)| painted == name)
            .map(|&(_, rect)| rect)
    }

    /// Whether anything painted has `words` in it.
    pub fn says(&self, words: &str) -> bool {
        self.texts.iter().any(|(text, _)| text.contains(words))
    }

    /// Rest the pointer at `pos` for as long as it takes a tooltip to come up.
    pub fn hover(&mut self, pos: Pos2) {
        self.pass(vec![Event::PointerMoved(pos)]);
        for _ in 0..3 {
            self.time += 1.0;
            self.pass(Vec::new());
        }
    }

    /// Press and release the primary button over `text`.
    pub fn click_text(&mut self, text: &str) {
        let pos = self
            .text(text)
            .unwrap_or_else(|| panic!("`{text}` is on screen: {:?}", self.texts))
            .center();
        self.click_at(pos, PointerButton::Primary);
    }

    /// Press and release `button` over the icon called `name`.
    pub fn click_icon(&mut self, name: &str, button: PointerButton) {
        let pos = self
            .icon(name)
            .unwrap_or_else(|| panic!("`{name}` is on screen: {:?}", self.icons))
            .center();
        self.click_at(pos, button);
    }

    /// Move to `pos`, then press and release `button` there, a pass for each.
    pub fn click_at(&mut self, pos: Pos2, button: PointerButton) {
        self.pass(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.pass(vec![Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        // Once more, so whatever the click opened is drawn.
        self.pass(Vec::new());
    }

    /// Press and release `key`.
    pub fn press(&mut self, key: egui::Key) {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        self.pass(vec![event(true), event(false)]);
        self.pass(Vec::new());
    }
}
