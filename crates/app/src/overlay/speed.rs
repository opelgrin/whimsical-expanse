//! The speed panel: the simulation speed, single-stepping, and fast-forward.

use expanse_core::time::{Calendar, Tick};

use super::OverlayRequest;
use crate::pacer::Speed;

/// The speeds the panel offers, with their labels, in display order.
const SPEED_CHOICES: [(Speed, &str); 4] = [
    (Speed::Paused, "Pause"),
    (Speed::Normal, "1×"),
    (Speed::Fast, "2×"),
    (Speed::Faster, "3×"),
];

pub(super) fn show(
    ui: &mut egui::Ui,
    tick: Tick,
    speed: Speed,
    calendar: Calendar,
    fast_forward_to: Option<Tick>,
    target_tick: &mut u64,
    requests: &mut Vec<OverlayRequest>,
) {
    ui.horizontal(|ui| {
        for (choice, label) in SPEED_CHOICES {
            let selected = fast_forward_to.is_none() && speed == choice;
            if ui.selectable_label(selected, label).clicked() && !selected {
                requests.push(OverlayRequest::SetSpeed(choice));
            }
        }
    });
    let idle = fast_forward_to.is_none();
    let paused = idle && speed == Speed::Paused;
    ui.horizontal(|ui| {
        if ui.add_enabled(paused, egui::Button::new("Step")).clicked() {
            requests.push(OverlayRequest::Step);
        }
        if ui.add_enabled(idle, egui::Button::new("+1 day")).clicked() {
            let target = Tick::new(tick.count().saturating_add(calendar.ticks_per_day()));
            *target_tick = target.count();
            requests.push(OverlayRequest::FastForwardTo(target));
        }
        if ui
            .add_enabled(idle, egui::Button::new("+1 season"))
            .clicked()
        {
            let target = Tick::new(tick.count().saturating_add(calendar.ticks_per_season()));
            *target_tick = target.count();
            requests.push(OverlayRequest::FastForwardTo(target));
        }
    });
    ui.horizontal(|ui| {
        if let Some(target) = fast_forward_to {
            ui.label(format!("Fast-forwarding to {}…", target.count()));
            if ui.button("Stop").clicked() {
                requests.push(OverlayRequest::SetSpeed(Speed::Paused));
            }
        } else {
            ui.label("To tick");
            ui.add(egui::DragValue::new(target_tick).range(0..=u64::MAX));
            let can_go = *target_tick > tick.count();
            if ui.add_enabled(can_go, egui::Button::new("Go")).clicked() {
                requests.push(OverlayRequest::FastForwardTo(Tick::new(*target_tick)));
            }
        }
    });
}
