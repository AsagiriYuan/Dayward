use chrono::{DateTime, Local, LocalResult, NaiveDateTime, TimeZone, Timelike};
use slint::{Timer, TimerMode};
use std::{rc::Rc, time::Duration};

const DAY_START: u32 = 7;
const NIGHT_START: u32 = 19;

pub fn daytime<T: TimeZone>(time: &DateTime<T>) -> bool {
    (DAY_START..NIGHT_START).contains(&time.hour())
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_TIME: std::cell::Cell<Option<DateTime<Local>>> = const { std::cell::Cell::new(None) };
}

pub fn now() -> DateTime<Local> {
    #[cfg(test)]
    if let Some(time) = TEST_TIME.get() {
        return time;
    }
    Local::now()
}

pub struct Clock {
    timer: Timer,
    update: Box<dyn Fn()>,
}

impl Clock {
    pub fn start(update: impl Fn() + 'static) -> Rc<Self> {
        let clock = Rc::new(Self {
            timer: Timer::default(),
            update: Box::new(update),
        });
        clock.schedule();
        clock
    }

    pub fn changed(self: &Rc<Self>) {
        (self.update)();
        self.schedule();
    }

    fn schedule(self: &Rc<Self>) {
        let now = now();
        let delay = next_boundary(&now)
            .and_then(|next| (next - now).to_std().ok())
            .unwrap_or(Duration::from_secs(60));
        let weak = Rc::downgrade(self);
        self.timer.start(
            TimerMode::SingleShot,
            delay.max(Duration::from_millis(20)),
            move || {
                if let Some(clock) = weak.upgrade() {
                    clock.changed();
                }
            },
        );
    }
}

fn next_boundary<T: TimeZone>(now: &DateTime<T>) -> Option<DateTime<T>> {
    let date = now.date_naive();
    let tomorrow = date.succ_opt()?;
    let zone = now.timezone();
    [
        (date, 0),
        (date, DAY_START),
        (date, NIGHT_START),
        (tomorrow, 0),
    ]
    .into_iter()
    .filter_map(|(date, hour)| first_valid(&zone, date.and_hms_opt(hour, 0, 0)?))
    .filter(|candidate| candidate > now)
    .min()
}

pub fn first_valid<T: TimeZone>(zone: &T, mut wall_time: NaiveDateTime) -> Option<DateTime<T>> {
    // If the civil clock skips a boundary, run at the first valid minute after it.
    for _ in 0..=180 {
        match zone.from_local_datetime(&wall_time) {
            LocalResult::Single(time) | LocalResult::Ambiguous(time, _) => return Some(time),
            LocalResult::None => {
                wall_time = wall_time.checked_add_signed(chrono::Duration::minutes(1))?
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn schedules_the_next_boundary() {
        let day = Utc.with_ymd_and_hms(2028, 2, 29, 0, 0, 0).unwrap();
        let after = |h: i64, m: i64, s: i64| day + chrono::Duration::seconds(h * 3600 + m * 60 + s);
        assert!(!daytime(&after(6, 59, 59)));
        assert!(daytime(&after(7, 0, 0)));
        assert!(daytime(&after(18, 59, 59)));
        assert!(!daytime(&after(19, 0, 0)));
        for (now, expected) in [
            (after(6, 59, 59), after(7, 0, 0)),
            (after(7, 0, 0), after(19, 0, 0)),
            (after(18, 59, 59), after(19, 0, 0)),
            (after(19, 0, 0), after(24, 0, 0)),
            (after(23, 59, 59), after(24, 0, 0)),
        ] {
            assert_eq!(next_boundary(&now), Some(expected));
        }
    }
}
