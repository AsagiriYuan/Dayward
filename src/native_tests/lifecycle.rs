//! Interactive Release probe. Sample only after returning to the same board state.
use super::*;
use std::{
    mem::size_of,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::{
    ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
    Threading::{
        GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources, GetProcessHandleCount,
    },
};

static DONE: std::sync::OnceLock<()> = std::sync::OnceLock::new();

pub(super) fn requested() -> bool {
    std::env::var_os("DAYWARD_LIFECYCLE_TEST").is_some()
}

pub(super) fn completed() -> bool {
    DONE.get().is_some()
}

fn sample(round: usize, started: Instant) -> Result<(), &'static str> {
    let mut handles = 0;
    let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
    // The EX layout extends the base counters. The byte count selects the extended fields.
    let (gdi, user) = unsafe {
        let process = GetCurrentProcess();
        if GetProcessHandleCount(process, &mut handles) == 0
            || K32GetProcessMemoryInfo(
                process,
                (&raw mut memory).cast(),
                size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ) == 0
        {
            return Err("cannot read process counters");
        }
        (
            GetGuiResources(process, GR_GDIOBJECTS),
            GetGuiResources(process, GR_USEROBJECTS),
        )
    };
    if gdi == 0 || user == 0 {
        return Err("cannot read GUI counters");
    }
    eprintln!(
        "life,{round},{},{},{handles},{gdi},{user}",
        started.elapsed().as_millis(),
        memory.PrivateUsage
    );
    Ok(())
}

struct Probe {
    ui: Board,
    cards: Rc<deck::Cards>,
    tray: Rc<tray::Tray>,
    started: Instant,
    rounds: usize,
    round: usize,
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Home,
    Settings,
    Ledger,
    Edit,
    Close,
    Open,
    HideDeck,
    Settled,
}

pub(super) fn start(ui: &Board, cards: Rc<deck::Cards>, tray: Rc<tray::Tray>) {
    let rounds = std::env::var("DAYWARD_LIFECYCLE_TEST")
        .unwrap()
        .parse::<usize>()
        .expect("cycle count");
    assert!((1..=1000).contains(&rounds));
    ui.window().set_size(slint::LogicalSize::new(780., 570.));
    eprintln!("life,round,elapsed_ms,private_bytes,handles,gdi,user");
    Probe {
        ui: ui.clone_strong(),
        cards,
        tray,
        started: Instant::now(),
        rounds,
        round: 0,
    }
    .later(Step::Home, 800);
}

impl Probe {
    fn later(mut self, step: Step, ms: u64) {
        slint::Timer::single_shot(Duration::from_millis(ms), move || match self.tick(step) {
            Ok(Some((next, delay))) => self.later(next, delay),
            Ok(None) => {
                let _ = DONE.set(());
                let _ = slint::quit_event_loop();
            }
            Err(message) => abort_probe(format!("round {} {step:?}: {message}", self.round)),
        });
    }

    fn tick(&mut self, step: Step) -> Result<Option<(Step, u64)>, &'static str> {
        use Step::*;
        let ui = &self.ui;
        let board = ui.window().is_visible();
        let deck = self.cards.current().window().is_visible();
        if board == matches!(step, Open) {
            return Err("unexpected board visibility");
        }
        let pinned = matches!(step, Close | Open | HideDeck);
        if deck != pinned || ui.get_desktop_visible() != pinned {
            return Err("unexpected card visibility");
        }
        let next = match step {
            Home | Settled => {
                if ui.get_editing()
                    || ui.get_settings_view()
                    || ui.get_spending_open()
                    || ui.get_desktop_count() != 3
                    || self.tray.is_visible()
                {
                    return Err("board did not return to baseline");
                }
                sample(self.round, self.started)?;
                if matches!(step, Settled) {
                    return Ok(None);
                }
                if self.round == self.rounds {
                    return Ok(Some((Settled, 3000)));
                }
                self.round += 1;
                ui.set_settings_view(true);
                (Settings, 90)
            }
            Settings => {
                ui.set_settings_view(false);
                ui.set_spending_open(true);
                (Ledger, 90)
            }
            Ledger => {
                ui.set_spending_open(false);
                ui.invoke_edit(0);
                (Edit, 90)
            }
            Edit => {
                if !ui.get_editing() {
                    return Err("editor did not open");
                }
                ui.set_editing(false);
                if self.round.is_multiple_of(10) || self.round == self.rounds {
                    ui.invoke_desktop();
                    (Close, 250)
                } else {
                    (Home, 100)
                }
            }
            Close => {
                if !self.tray.is_visible() {
                    return Err("missing tray icon");
                }
                ui.window()
                    .dispatch_event(slint::platform::WindowEvent::CloseRequested);
                (Open, 200)
            }
            Open => {
                self.tray.invoke(tray::Action::Open);
                (HideDeck, 300)
            }
            HideDeck => {
                ui.invoke_desktop();
                (Home, 250)
            }
        };
        Ok(Some(next))
    }
}
