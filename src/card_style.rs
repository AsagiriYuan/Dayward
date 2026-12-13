use crate::{
    Board, Card, Deck, appearance, persist, refresh_frost,
    store::{CardStyle, Store},
};
use slint::{ComponentHandle, Timer};
use std::{cell::RefCell, rc::Rc, time::Duration};

pub fn apply(ui: &Board, card: &Card, style: CardStyle) {
    card.set_glass_requested(ui.get_desktop_material() != 0);
    let default = if ui.get_desktop_material() == 0 {
        0
    } else {
        14
    };
    for deck in [ui.global::<Deck>(), card.global::<Deck>()] {
        deck.set_size_index(style.size.clamp(0, 2));
        deck.set_compact(style.compact);
        deck.set_transparency(style.transparency.unwrap_or(default).clamp(0, 30) as f32);
    }
}

pub fn after_resize(ui: &Board, card: &Card) {
    let ui = ui.as_weak();
    let card = card.as_weak();
    // Let winit settle the new client size before fitting to the work area.
    Timer::single_shot(Duration::from_millis(70), move || {
        if let (Some(ui), Some(card)) = (ui.upgrade(), card.upgrade())
            && ui.get_desktop_visible()
        {
            card.invoke_restore_position();
            if ui.get_frosted_desktop() {
                refresh_frost(&ui, &card);
            }
        }
    });
}

pub fn bind(ui: &Board, card: &Card, data: &Rc<RefCell<Store>>) {
    for deck in [ui.global::<Deck>(), card.global::<Deck>()] {
        deck.on_readable_ink(appearance::readable_ink);
    }
    let preview = card.as_weak();
    ui.on_preview_transparency(move |value| {
        let card = preview.unwrap();
        card.global::<Deck>()
            .set_transparency(value.clamp(0, 30) as f32);
        card.invoke_repaint_desktop();
    });
    let board = ui.as_weak();
    let window = card.as_weak();
    let data = data.clone();
    let commit = move |reset: bool, slider: bool| {
        let ui = board.unwrap();
        let card = window.unwrap();
        let deck = ui.global::<Deck>();
        let old = data.borrow().card_style;
        let style = if reset {
            CardStyle::default()
        } else {
            CardStyle {
                size: deck.get_size_index(),
                compact: deck.get_compact(),
                transparency: if slider {
                    Some(deck.get_transparency().round() as i32)
                } else {
                    old.transparency
                },
            }
        };
        if old != style {
            let mut next = data.borrow().clone();
            next.card_style = style;
            if let Err(error) = persist(&data, next) {
                apply(&ui, &card, old);
                card.invoke_repaint_desktop();
                ui.set_message(format!("保存卡片样式失败：{error}").into());
                return;
            }
        }
        apply(&ui, &card, style);
        ui.set_message("".into());
        card.invoke_repaint_desktop();
        if ui.get_desktop_visible() && (old.size != style.size || old.compact != style.compact) {
            after_resize(&ui, &card);
        }
    };
    let reset = commit.clone();
    ui.on_reset_style(move || reset(true, false));
    ui.on_save_style(move |slider| commit(false, slider));
}
