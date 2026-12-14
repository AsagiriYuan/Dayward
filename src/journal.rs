//! Calendar cells project the same local dates and source indices as the board.
use crate::{Board, CalendarCell, Theme, members::filter_rows, store::today};
use chrono::{Datelike, Months, NaiveDate};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::cell::RefCell;

fn grid(
    first: NaiveDate,
    now: NaiveDate,
    dates: impl Iterator<Item = String>,
) -> Vec<CalendarCell> {
    let mut cells = vec![CalendarCell::default(); first.weekday().num_days_from_monday() as usize];
    let mut marks = [false; 32];
    for key in dates {
        if let Ok(end) = NaiveDate::parse_from_str(&key, "%Y-%m-%d")
            && end.year() == first.year()
            && end.month() == first.month()
        {
            marks[end.day() as usize] = true;
        }
    }
    for d in 1..=31 {
        let Some(date) = first.with_day(d) else { break };
        cells.push(CalendarCell {
            label: d.to_string().into(),
            date: date.to_string().into(),
            today: date == now,
            marked: marks[d as usize],
            soon: (0..=14).contains(&(date - now).num_days()),
        });
    }
    cells
}

pub fn refresh(ui: &Board) {
    let now = today();
    let start = now.with_day(1).unwrap();
    let offset = ui.get_month_offset();
    let month = if offset >= 0 {
        start.checked_add_months(Months::new(offset as u32))
    } else {
        start.checked_sub_months(Months::new(offset.unsigned_abs()))
    }
    .unwrap_or(start);
    let week =
        ["一", "二", "三", "四", "五", "六", "日"][now.weekday().num_days_from_monday() as usize];
    ui.set_day_stamp(
        format!(
            "{} 年 {} 月 {} 日   星期{}",
            now.year(),
            now.month(),
            now.day(),
            week
        )
        .into(),
    );
    ui.set_month_title(format!("{} 年 {} 月", month.year(), month.month()).into());
    let all = ui.get_all_rows();
    ui.set_soon_count(all.iter().filter(|r| r.soon).count() as i32);
    let cells = grid(month, now, all.iter().map(|r| r.date.to_string()));
    if !cells
        .iter()
        .any(|c| c.marked && c.date == ui.get_picked_date())
    {
        ui.set_picked_date(Default::default());
    }
    ui.set_calendar_cells(ModelRc::new(VecModel::from(cells)));
}

// Convert the white/black paper in the two paintings to coverage. This allows
// both illustrations to follow the actual paper or wallpaper under the header.
fn illustration(night: bool) -> Image {
    let bytes: &[u8] = if night {
        include_bytes!("../design/dayward-night.png")
    } else {
        include_bytes!("../design/dayward-meadow.png")
    };
    let Ok(original) = image::load_from_memory(bytes) else {
        return Image::default();
    };
    let raster = original
        .resize(1080, 360, image::imageops::FilterType::Triangle)
        .into_rgb8();
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(raster.width(), raster.height());
    for (src, dst) in raster.pixels().zip(out.make_mut_slice()) {
        let rgb = src.0;
        let a = if night {
            *rgb.iter().max().unwrap()
        } else {
            255 - *rgb.iter().min().unwrap()
        };
        if a < 5 {
            continue;
        }
        let [r, g, b] = rgb.map(|v| {
            let ink = if night { v } else { 255 - v };
            let scaled = (u32::from(ink) * 255 / u32::from(a)) as u8;
            if night { scaled } else { 255 - scaled }
        });
        *dst = Rgba8Pixel::new(r, g, b, a);
    }
    Image::from_rgba8(out)
}

pub fn bind(ui: &Board) {
    // Lazy even during quiet startup. Keep just the current renderer resource.
    let cache = RefCell::new(None::<(bool, Image)>);
    ui.on_landscape(move |night| {
        if let Some((last, scene)) = &*cache.borrow()
            && *last == night
        {
            return scene.clone();
        }
        let scene = illustration(night);
        *cache.borrow_mut() = Some((night, scene.clone()));
        scene
    });
    let board = ui.as_weak();
    ui.on_turn_month(move |step| {
        let ui = board.unwrap();
        let offset = if step == 0 {
            0
        } else {
            ui.get_month_offset().saturating_add(step)
        };
        let now = today();
        let target = now.year() * 12 + now.month0() as i32;
        ui.set_month_offset(offset.clamp(1900 * 12 - target, 9999 * 12 + 11 - target));
        ui.set_picked_date(Default::default());
        refresh(&ui);
        filter_rows(&ui);
    });
    let board = ui.as_weak();
    ui.on_toggle_theme(move || {
        let ui = board.unwrap();
        ui.set_appearance(if ui.global::<Theme>().get_dark() {
            0
        } else {
            1
        });
        ui.invoke_appearance_changed();
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calendar_aligns_mondays_and_handles_leap_and_six_week_months() {
        let date = NaiveDate::from_ymd_opt(2024, 2, 1).unwrap();
        let cells = grid(
            date,
            date,
            ["2024-02-01", "2024-02-29", "2025-02-12"]
                .into_iter()
                .map(String::from),
        );
        assert_eq!(cells.len(), 32);
        assert!(cells[3].today && cells[3].marked && cells[3].soon);
        assert!(cells[31].marked && !cells[31].soon);
        assert_eq!(cells.iter().filter(|c| c.marked).count(), 2);
        let start = NaiveDate::from_ymd_opt(2024, 12, 1).unwrap();
        assert_eq!(grid(start, start, std::iter::empty()).len(), 37);
    }
}
