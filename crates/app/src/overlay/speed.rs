//! The speed panel: the simulation speed, single-stepping, and fast-forward.

use expanse_core::time::{Calendar, Tick};

use super::OverlayRequest;
use crate::pacer::Speed;
use crate::simulation_thread::RunState;

/// The speeds the panel offers, with their labels, in display order.
const SPEED_CHOICES: [(Speed, &str); 4] = [
    (Speed::Paused, "Pause"),
    (Speed::Normal, "1×"),
    (Speed::Fast, "2×"),
    (Speed::Faster, "3×"),
];

/// Shows the panel for a simulation at `tick` that runs as `run`.
/// `fast_forward_target` is the tick typed in the fast-forward field.
pub(super) fn show(
    ui: &mut egui::Ui,
    tick: Tick,
    run: RunState,
    calendar: Calendar,
    fast_forward_target: &mut u64,
    requests: &mut Vec<OverlayRequest>,
) {
    let speed = match run {
        RunState::AtSpeed(speed) => Some(speed),
        RunState::FastForwarding(_) => None,
    };
    ui.horizontal(|ui| {
        for (choice, label) in SPEED_CHOICES {
            let selected = speed == Some(choice);
            if ui.selectable_label(selected, label).clicked() && !selected {
                requests.push(OverlayRequest::SetSpeed(choice));
            }
        }
    });

    let idle = speed.is_some();
    ui.horizontal(|ui| {
        let paused = speed == Some(Speed::Paused);
        if ui.add_enabled(paused, egui::Button::new("Step")).clicked() {
            requests.push(OverlayRequest::Step);
        }
        // The quick buttons also fill in the field, so it shows where the
        // fast-forward is heading and can be reused or adjusted.
        let quick = [
            ("+1 day", calendar.ticks_per_day()),
            ("+1 season", calendar.ticks_per_season()),
        ];
        for (label, ticks) in quick {
            if ui.add_enabled(idle, egui::Button::new(label)).clicked() {
                let target = Tick::new(tick.count().saturating_add(ticks));
                *fast_forward_target = target.count();
                requests.push(OverlayRequest::FastForwardTo(target));
            }
        }
    });

    ui.horizontal(|ui| match run {
        RunState::FastForwarding(target) => {
            ui.label(format!("Fast-forwarding to {}…", target.count()));
            if ui.button("Stop").clicked() {
                requests.push(OverlayRequest::SetSpeed(Speed::Paused));
            }
        }
        RunState::AtSpeed(_) => {
            ui.label("To tick");
            ui.add(egui::DragValue::new(fast_forward_target).range(0..=u64::MAX));
            let can_go = *fast_forward_target > tick.count();
            if ui.add_enabled(can_go, egui::Button::new("Go")).clicked() {
                requests.push(OverlayRequest::FastForwardTo(Tick::new(
                    *fast_forward_target,
                )));
            }
        }
    });
}
