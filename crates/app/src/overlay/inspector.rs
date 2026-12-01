//! The inspector panel: what the terrain holds at the tile under the cursor,
//! from the [tile inspector](crate::inspector).

use expanse_terrain::{BiomeTable, Field, Movement, VisionObstruction};

use super::view::field_name;
use crate::inspector::{PropReport, TileReport};

pub(super) fn show(ui: &mut egui::Ui, inspected: Option<&TileReport>, table: &BiomeTable) {
    let Some(report) = inspected else {
        ui.label("No tile under the cursor");
        return;
    };
    egui::Grid::new("tile-inspector")
        .num_columns(2)
        .show(ui, |ui| {
            let mut row = |name: &str, value: String| {
                ui.label(name);
                ui.label(value);
                ui.end_row();
            };
            row("Tile", format!("{}, {}", report.tile.x, report.tile.y));
            row("Chunk", format!("{}, {}", report.chunk.x, report.chunk.y));
            if let Some(latitude) = report.latitude {
                row("Latitude", format_latitude(latitude.degrees()));
            }
            if let Some(season) = report.season {
                let text = if report.seasonless {
                    format!("{season} (seasonless)")
                } else {
                    season.to_string()
                };
                row("Season", text);
            }
            if let Some(temperature) = report.temperature_celsius {
                row("Temperature", format!("{temperature:.1} °C"));
            }
            row("Biome", table.biome(report.biome).name().to_owned());
            for field in Field::ALL {
                let value = field.to_unit(report.fields.get(field));
                row(field_name(field), format_field(field, value));
            }
            row("Movement", format_movement(report.movement));
            row("Vision", format_vision(report.vision_obstruction));
            let prop = match report.prop {
                PropReport::None => "none".to_owned(),
                PropReport::Anchor(kind) => format!("{} (anchor)", table.prop_kind(kind).name()),
                PropReport::Part { kind, anchor } => format!(
                    "{}, anchored at {}, {}",
                    kind.map_or("unknown", |kind| table.prop_kind(kind).name()),
                    anchor.x,
                    anchor.y
                ),
            };
            row("Prop", prop);
        });
}

fn format_movement(movement: Movement) -> String {
    match movement.penalty_percent() {
        None => "impassable".to_owned(),
        Some(0) => "clear".to_owned(),
        Some(percent) => format!("+{percent}% penalty"),
    }
}

fn format_vision(vision: VisionObstruction) -> String {
    if vision.is_opaque() {
        "100% (opaque)".to_owned()
    } else {
        format!("{}%", vision.percent())
    }
}

/// A field's value in its unit, as the biome table writes its ranges.
fn format_field(field: Field, value: f64) -> String {
    match field {
        Field::Elevation => format!("{value:+.3}"),
        Field::WinterTemperature | Field::SummerTemperature => format!("{value:.1} °C"),
        Field::Moisture | Field::Vegetation => format!("{value:.3}"),
    }
}

fn format_latitude(degrees: f64) -> String {
    let hemisphere = if degrees < 0.0 { 'S' } else { 'N' };
    format!("{:.2}° {hemisphere}", degrees.abs())
}
