//! Subscription selection is keyed by local u64, never by a filtered row index.
use crate::{Board, Row};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

#[derive(Default)]
struct ListState {
    selected: Option<u64>,
    query: String,
    date: String,
    filter: i32,
}

impl ListState {
    fn matches(&self, row: &Row) -> bool {
        (if self.date.is_empty() {
            match self.filter {
                1 => row.soon,
                2 => row.expired,
                _ => true,
            }
        } else {
            row.date == self.date.as_str()
        }) && (self.query.is_empty() || row.label.to_lowercase().contains(&self.query))
    }

    fn index(&self, rows: &[Row]) -> Option<usize> {
        let id = self.selected?;
        rows.iter()
            .position(|r| r.member_key.parse::<u64>() == Ok(id))
    }
}

pub fn filter_rows(ui: &Board) {
    let state = ListState {
        selected: ui.get_detail().member_key.parse().ok(),
        query: ui.get_query().trim().to_lowercase(),
        date: ui.get_picked_date().to_string(),
        filter: ui.get_filter(),
    };
    let rows: Vec<_> = ui
        .get_all_rows()
        .iter()
        .filter(|row| state.matches(row))
        .collect();
    let i = state.index(&rows).unwrap_or_default();
    ui.set_detail(rows.get(i).cloned().unwrap_or_default());
    ui.set_rows(ModelRc::new(VecModel::from(rows)));
}

pub fn bind(ui: &Board) {
    let weak = ui.as_weak();
    ui.on_filter_changed(move || {
        let ui = weak.unwrap();
        ui.set_focus_source(-1);
        ui.set_detail_open(false);
        filter_rows(&ui);
    });
    let weak = ui.as_weak();
    ui.on_visible_index(move |source| {
        weak.upgrade().map_or(-1, |ui| {
            ui.get_rows()
                .iter()
                .position(|row| row.source == source)
                .map_or(-1, |index| index as i32)
        })
    });
    let weak = ui.as_weak();
    ui.on_step_selection(move |index| {
        let ui = weak.unwrap();
        if let Ok(index) = usize::try_from(index)
            && let Some(row) = ui.get_rows().row_data(index)
        {
            ui.set_focus_source(row.source);
            ui.set_detail(row);
        }
    });
    let weak = ui.as_weak();
    ui.on_pick_member(move |key| {
        let ui = weak.unwrap();
        if let Some(row) = ui.get_rows().iter().find(|r| r.member_key == key) {
            ui.set_detail(row);
            ui.set_detail_open(true);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(id: u64, name: &str) -> Row {
        Row {
            member_key: id.to_string().into(),
            label: name.into(),
            ..Default::default()
        }
    }
    #[test]
    fn selection_survives_sort_and_full_width_ids() {
        let rows = [row(u64::MAX, "Plus"), row(4, "音乐"), row(7, "视频")];
        let state = ListState {
            selected: Some(u64::MAX),
            ..Default::default()
        };
        assert_eq!(state.index(&rows), Some(0));
        let [a, b, c] = rows;
        assert_eq!(state.index(&[b.clone(), c.clone(), a]), Some(2));
        assert_eq!(state.index(&[b, c]), None);
    }
    #[test]
    fn search_combines_with_date_and_status() {
        let mut r = row(1, "ChatGPT Plus");
        r.expired = true;
        r.date = "2026-12-01".into();
        let mut state = ListState {
            query: "plus".into(),
            ..Default::default()
        };
        assert!(state.matches(&r));
        state.filter = 1;
        assert!(!state.matches(&r));
        state.date = r.date.to_string();
        assert!(state.matches(&r));
        state.query = "音乐".into();
        assert!(!state.matches(&r));
    }
}
