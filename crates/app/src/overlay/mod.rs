//! The debug overlay: development controls drawn with `egui` over the world.
//!
//! The overlay never acts on the simulation itself. It shows what it is given
//! and returns what the developer asked for, which the window then applies.
//! Each panel is in its own module.

mod atlas;
mod generation;
mod inspector;
mod speed;
mod view;

use std::time::Duration;

use egui::{Align2, ClippedPrimitive, TexturesDelta, ViewportId};
use expanse_core::time::{Calendar, Date, Tick};
use expanse_render::{TerrainDisplay, UiFrame};
use expanse_terrain::BiomeTable;
use winit::event::WindowEvent;
use winit::window::Window;

pub use atlas::AssetReading;
pub use generation::GenerationSettings;

use crate::inspector::TileReport;
use crate::pacer::Speed;

/// The weight of the newest frame in the averaged frame time. Small enough
/// that the displayed rate is readable, large enough to follow a change
/// within a second.
const FRAME_TIME_SMOOTHING: f32 = 0.05;

/// What the overlay shows about the running game.
#[derive(Debug, Clone, Copy)]
pub struct OverlayStatus<'a> {
    /// The tick of the most recent snapshot.
    pub tick: Tick,
    /// The calendar date at the most recent snapshot.
    pub date: Date,
    /// The world's calendar lengths.
    pub calendar: Calendar,
    /// The selected simulation speed.
    pub speed: Speed,
    /// The target tick of an active fast-forward, if any.
    pub fast_forward_to: Option<Tick>,
    /// What the terrain shows.
    pub display: TerrainDisplay,
    /// The tile under the cursor, if any.
    pub inspected: Option<&'a TileReport>,
    /// The biomes and prop kinds the terrain refers to.
    pub biome_table: &'a BiomeTable,
    /// Why the last regeneration failed, if it did.
    pub generation_error: Option<&'a str>,
    /// What art the game loaded.
    pub assets: AssetReading<'a>,
}

/// A change the developer asked for through the overlay.
#[derive(Debug, Clone, PartialEq)]
pub enum OverlayRequest {
    /// Run the simulation at this speed.
    SetSpeed(Speed),
    /// Run one tick while paused.
    Step,
    /// Run as fast as possible to this tick, then pause.
    FastForwardTo(Tick),
    /// Show the terrain this way.
    SetDisplay(TerrainDisplay),
    /// Start a new world from these settings.
    Regenerate(Box<GenerationSettings>),
}

/// What the overlay produced for one frame.
pub struct OverlayFrame {
    /// The changes asked for during the frame, in order.
    pub requests: Vec<OverlayRequest>,
    primitives: Vec<ClippedPrimitive>,
    textures_delta: TexturesDelta,
    pixels_per_point: f32,
}

impl OverlayFrame {
    /// What to paint over the world.
    #[must_use]
    pub fn ui(&self) -> UiFrame<'_> {
        UiFrame {
            primitives: &self.primitives,
            textures_delta: &self.textures_delta,
            pixels_per_point: self.pixels_per_point,
        }
    }
}

/// Development controls and readings, hidden until toggled.
///
/// `egui` runs every frame, even while the overlay is hidden, so that it keeps
/// track of held buttons and the cursor and is up to date when shown.
pub struct DebugOverlay {
    visible: bool,
    context: egui::Context,
    window_input: egui_winit::State,
    average_frame_seconds: Option<f32>,
    /// Target tick edited in the fast-forward field.
    fast_forward_target: u64,
    /// The settings being edited for the next world.
    generation: GenerationSettings,
    atlas_viewer: atlas::AtlasViewer,
}

impl DebugOverlay {
    /// Creates a hidden overlay for `window`, whose generation settings start
    /// as `generation` and whose fast-forward field starts at
    /// `default_fast_forward_ticks`.
    #[must_use]
    pub fn new(
        window: &Window,
        generation: GenerationSettings,
        default_fast_forward_ticks: u64,
    ) -> Self {
        let context = egui::Context::default();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "HiDPI scale factors fit in f32"
        )]
        let window_input = egui_winit::State::new(
            context.clone(),
            ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            window.theme(),
            None,
        );
        Self {
            visible: false,
            context,
            window_input,
            average_frame_seconds: None,
            fast_forward_target: default_fast_forward_ticks,
            generation,
            atlas_viewer: atlas::AtlasViewer::default(),
        }
    }

    /// Shows the overlay if it is hidden, and hides it otherwise.
    pub const fn toggle(&mut self) {
        self.visible = !self.visible;
    }

    /// Passes `event` to the overlay. Returns whether the overlay consumed it,
    /// so that it does not also act on the world. A hidden overlay consumes
    /// nothing.
    pub fn on_window_event(&mut self, window: &Window, event: &WindowEvent) -> bool {
        let response = self.window_input.on_window_event(window, event);
        self.visible && response.consumed
    }

    /// Runs the overlay for one frame that lasted `frame_time`, showing
    /// `status`.
    pub fn run(
        &mut self,
        window: &Window,
        frame_time: Duration,
        status: OverlayStatus<'_>,
    ) -> OverlayFrame {
        self.record_frame_time(frame_time);
        let raw_input = self.window_input.take_egui_input(window);
        let visible = self.visible;
        let average_frame_seconds = self.average_frame_seconds;
        let fast_forward_target = &mut self.fast_forward_target;
        let generation = &mut self.generation;
        let atlas_viewer = &mut self.atlas_viewer;
        let mut requests = Vec::new();
        let output = self.context.run_pass(raw_input, |context| {
            // `egui` may run a pass again and discard the first one, so only
            // the requests of the last pass count.
            requests.clear();
            if visible {
                show(
                    context,
                    status,
                    average_frame_seconds,
                    fast_forward_target,
                    generation,
                    atlas_viewer,
                    &mut requests,
                );
            }
        });
        self.window_input
            .handle_platform_output(window, output.platform_output);
        let primitives = self
            .context
            .tessellate(output.shapes, output.pixels_per_point);
        OverlayFrame {
            requests,
            primitives,
            textures_delta: output.textures_delta,
            pixels_per_point: output.pixels_per_point,
        }
    }

    fn record_frame_time(&mut self, frame_time: Duration) {
        let seconds = frame_time.as_secs_f32();
        if seconds <= 0.0 {
            return;
        }
        self.average_frame_seconds = Some(match self.average_frame_seconds {
            Some(average) => average + (seconds - average) * FRAME_TIME_SMOOTHING,
            None => seconds,
        });
    }
}

fn show(
    context: &egui::Context,
    status: OverlayStatus<'_>,
    average_frame_seconds: Option<f32>,
    fast_forward_target: &mut u64,
    generation: &mut GenerationSettings,
    atlas_viewer: &mut atlas::AtlasViewer,
    requests: &mut Vec<OverlayRequest>,
) {
    atlas::show_window(context, atlas_viewer, status.assets);
    egui::Window::new("Debug")
        .anchor(Align2::LEFT_TOP, [8.0, 8.0])
        .resizable(false)
        .collapsible(false)
        .show(context, |ui| {
            ui.label(format!("Tick {}", status.tick.count()));
            let (hour, minute) = status.date.hour_and_minute();
            ui.label(format!(
                "Year {}, {} {}, {:02}:{:02} (day {}/{})",
                status.date.year() + 1,
                status.date.season(),
                status.date.day_of_season() + 1,
                hour,
                minute,
                status.date.day_of_year() + 1,
                status.calendar.days_per_year(),
            ));
            if let Some(seconds) = average_frame_seconds {
                ui.label(format!(
                    "{:.0} fps ({:.1} ms)",
                    seconds.recip(),
                    seconds * 1000.0
                ));
            }
            ui.separator();
            speed::show(
                ui,
                status.tick,
                status.speed,
                status.calendar,
                status.fast_forward_to,
                fast_forward_target,
                requests,
            );
            ui.separator();
            view::show(ui, status.display, requests);
            ui.separator();
            inspector::show(ui, status.inspected, status.biome_table);
            ui.separator();
            generation::show(ui, generation, status.generation_error, requests);
            ui.separator();
            atlas::show_summary(ui, atlas_viewer, status.assets);
        });
}
