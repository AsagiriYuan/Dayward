//! Explorer owns the parent of the desktop card. Its exit can destroy the
//! native child even while Slint still reports the component as visible.
use crate::{
    Board, Card, Store, acrylic, apply_appearance, card_style, desktop, message, placement,
    refresh_board_frost, set_desktop_display,
};
use slint::{ComponentHandle, Timer, TimerMode};
use std::{cell::RefCell, rc::Rc, time::Duration};

pub struct Cards {
    card: RefCell<Card>,
    data: Rc<RefCell<Store>>,
    recovery: Timer,
}

impl Cards {
    pub fn new(ui: &Board, data: &Rc<RefCell<Store>>) -> Result<Rc<Self>, slint::PlatformError> {
        let card = Card::new()?;
        bind_window(ui, &card, data);
        Ok(Rc::new(Self {
            card: RefCell::new(card),
            data: data.clone(),
            recovery: Timer::default(),
        }))
    }

    pub fn current(&self) -> Card {
        self.card.borrow().clone_strong()
    }

    fn ensure_window(&self, ui: &Board) -> Result<(), String> {
        let old = self.current();
        if !desktop::window_alive(old.window()) {
            let fresh = Card::new().map_err(|e| e.to_string())?;
            fresh.set_items(old.get_items());
            // Release Slint's visible-component reference, even if the HWND is gone.
            let _ = old.hide();
            bind_window(ui, &fresh, &self.data);
            self.card.replace(fresh);
        }
        Ok(())
    }

    pub fn show(&self, ui: &Board) -> Result<(), String> {
        self.ensure_window(ui)?;
        set_desktop_display(ui, &self.current(), true)
    }

    pub fn shell_changed(self: &Rc<Self>, ui: &Board) {
        // Winit can defer HWND creation until the next event-loop turn. Prepare
        // even a hidden deck so its next manual Show works on the first click.
        if ui.get_started() {
            let _ = self.ensure_window(ui);
        }
        // Restart the same timer when Windows broadcasts several changes in a burst.
        self.schedule(ui, 0, ui.get_desktop_visible());
    }

    pub fn retry_tray(self: &Rc<Self>, ui: &Board) {
        // An in-flight desktop repair already checks the tray. Never downgrade
        // that repair or restart its backoff on repeated wake broadcasts.
        if !self.recovery.running() {
            self.schedule(ui, 0, false);
        }
    }

    fn schedule(self: &Rc<Self>, ui: &Board, attempt: usize, repair_card: bool) {
        const DELAYS_MS: [u64; 6] = [150, 350, 750, 1500, 3000, 5000];
        let target = Rc::downgrade(self);
        let board = ui.as_weak();
        self.recovery.start(
            TimerMode::SingleShot,
            Duration::from_millis(DELAYS_MS[attempt]),
            move || {
                let (Some(cards), Some(ui)) = (target.upgrade(), board.upgrade()) else {
                    return;
                };
                let failure =
                    if repair_card && ui.get_desktop_visible() && ui.get_desktop_count() > 0 {
                        cards.show(&ui).err()
                    } else {
                        None
                    };
                let tray_ok = ui.invoke_sync_tray();
                #[cfg(test)]
                eprintln!("Shell recovery attempt {attempt}: card={failure:?}, tray={tray_ok}");
                if (failure.is_some() || !tray_ok) && attempt + 1 < DELAYS_MS.len() {
                    cards.schedule(&ui, attempt + 1, failure.is_some());
                    return;
                }
                if let Some(error) = failure {
                    // Preserve the saved preference. A manual retry or the next launch
                    // can restore the deck without modifying any membership.
                    let _ = set_desktop_display(&ui, &cards.current(), false);
                    ui.set_message(
                        format!("桌面卡恢复失败，请在桌面组件中重新显示。{error}").into(),
                    );
                } else if !tray_ok {
                    ui.set_message("托盘暂不可用，双击循日可返回看板。".into());
                }
                ui.invoke_check_reminders();
            },
        );
    }
}

fn bind_window(ui: &Board, card: &Card, data: &Rc<RefCell<Store>>) {
    card_style::apply(ui, card, data.borrow().card_style);
    apply_appearance(ui, card);
    placement::bind(ui, card, data);
    card_style::bind(ui, card, data);
    let painting = slint::Timer::default();
    let painter = card.as_weak();
    card.on_repaint_desktop(move || {
        // Keep the next frame due even during a continuous slider drag.
        if painting.running() {
            return;
        }
        let pending = painter.clone();
        painting.start(
            slint::TimerMode::SingleShot,
            std::time::Duration::from_millis(36),
            move || {
                if let Some(card) = pending.upgrade()
                    && card.window().is_visible()
                    && !card.get_acrylic_active()
                {
                    desktop::present_rounded(card.window());
                }
            },
        );
    });
    let weak = ui.as_weak();
    card.on_manage(move || {
        let u = weak.unwrap();
        let was_hidden = !u.window().is_visible();
        if let Err(error) = u.show() {
            message(&error.to_string());
        } else {
            if was_hidden {
                acrylic::apply_to_board(&u);
                refresh_board_frost(&u);
                u.invoke_sync_tray();
            }
            desktop::activate(u.window());
            u.invoke_refresh_live_wallpaper();
        }
    });
}
