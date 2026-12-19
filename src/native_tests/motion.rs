//! Optional native motion regression and frame export, using native_flow's isolated store.
use super::*;
use std::{fs::File, io::Write, path::PathBuf, time::Duration};

pub(super) fn seed() {
    let mut data = store::load().unwrap();
    data.appearance = 0;
    data.frosted_board = false;
    for (i, (name, days)) in [
        ("夸克网盘", 9),
        ("哔哩哔哩大会员", 19),
        ("网易云音乐", -3),
        ("私人阅读计划", -1),
    ]
    .into_iter()
    .enumerate()
    {
        let end = today() + chrono::Duration::days(days);
        data.members.push(store::Member {
            uid: None,
            id: i as u64 + 1,
            name: name.into(),
            start: Some(end - chrono::Days::new(30)),
            end,
            icon: String::new(),
            platform: None,
            pinned: i == 0,
            period: None,
            reminded_days: vec![],
            payments: Default::default(),
        });
    }
    store::save(&data).unwrap();
}

pub(super) fn start(ui: &Board, dir: PathBuf) {
    ui.global::<Theme>().set_reduce_motion(false);
    ui.window().set_size(slint::LogicalSize::new(780., 570.));
    let output = File::create(dir.join("frames.rgba")).unwrap();
    let ui = ui.clone_strong();
    slint::Timer::single_shot(Duration::from_millis(130), move || frame(ui, output, 0));
}

fn frame(ui: Board, mut output: File, n: u32) {
    use slint::platform::{Key, WindowEvent};
    let click = |x, y| board_click(&ui, x, y);
    let window = ui.window();
    let key = |code: Key| {
        window.dispatch_event(WindowEvent::KeyPressed { text: code.into() });
        window.dispatch_event(WindowEvent::KeyReleased { text: code.into() });
    };
    let size = window.size().to_logical(window.scale_factor());
    assert!((size.width - 780.).abs() < 1. && (size.height - 570.).abs() < 1.);
    match n {
        0 => eprintln!("Frame size {:?}", window.size()),
        18 | 43 => click(285., 368.),
        31 => assert!(ui.get_show_expired()),
        53 => assert!(!ui.get_show_expired()),
        57 => click(320., 141.),
        75 => click(245., 141.),
        93 => click(90., 171.),
        94 => assert!(ui.get_travel() > 0. && ui.get_travel() < 1.),
        99 => click(350., 183.),
        104 => {
            assert_eq!(ui.get_desktop_count(), 2);
            click(350., 183.);
        }
        109 => {
            assert_eq!(ui.get_desktop_count(), 1);
            assert!(ui.get_desktop_view());
            click(710., 38.);
        }
        134 => click(91., 84.),
        149 => click(365., 215.),
        166 => {
            assert!(ui.get_editing());
            click(650., 263.);
        }
        183 => click(675., 345.),
        196 => click(650., 263.),
        208 => click(284., 526.),
        226 => {
            assert!(ui.get_more_options());
            key(Key::Escape);
        }
        237 => assert!(!ui.get_more_options()),
        240 => click(690., 519.),
        241 | 355 | 423 => assert!(ui.get_rest() > 0. && ui.get_rest() < 1.),
        264 => {
            assert!(!ui.get_editing());
            ui.set_scheme(1);
        }
        282 => click(285., 368.),
        297 => click(285., 368.),
        299 => click(285., 368.),
        314 => {
            assert!(ui.get_show_expired());
            assert_eq!(ui.get_rest(), 0.);
            ui.set_show_expired(false);
        }
        326 => click(700., 138.),
        337 => ui.set_member_name("ChatGPT Plus".into()),
        343 => {
            ui.set_has_start(true);
            ui.set_start(parts(today() - chrono::Days::new(8)));
            ui.set_end(parts(today() + chrono::Days::new(12)));
        }
        354 => click(686., 520.),
        380 => {
            assert_eq!(ui.get_rows().row_count(), 3);
            key(Key::Return);
        }
        393 => {
            assert!(ui.get_editing());
            assert_eq!(ui.get_member_name(), "ChatGPT Plus");
            ui.set_more_options(true);
        }
        407 => click(691., 484.),
        422 => {
            assert!(ui.get_confirming());
            click(691., 484.);
        }
        444 => {
            assert_eq!(ui.get_rows().row_count(), 2);
            let first = ui.get_rows().row_data(0).unwrap();
            ui.invoke_edit(first.source);
            ui.set_date_mode(0);
            ui.set_end(parts(today() + chrono::Days::new(45)));
        }
        466 => {
            let first = ui.get_rows().row_data(0).unwrap();
            ui.invoke_commit();
            let moved = ui.get_rows().row_data(1).unwrap();
            assert_eq!(moved.label, first.label);
            assert_eq!(ui.get_previous_days(), first.days);
            assert_eq!(moved.days, 45);
        }
        467 => assert!(ui.get_rest() > 0. && ui.get_rest() < 1.),
        494 => click(90., 128.),
        508 => {
            assert!(ui.get_spending_open());
            assert_eq!(ui.get_spending_rows().row_count(), 0);
            click(488., 439.);
        }
        522 => {
            assert!(!ui.get_spending_open());
            assert_eq!(ui.get_rows().row_count(), 2);
            key(Key::Escape);
            assert!(!ui.get_style_view());
        }
        530 => {
            assert_eq!(ui.get_rest(), 0.);
            ui.global::<Theme>().set_reduce_motion(true);
            ui.set_desktop_view(true);
            ui.set_style_view(true);
            window.take_snapshot().unwrap();
            assert_eq!((ui.get_lift(), ui.get_travel()), (0., 0.));
            ui.set_desktop_view(false);
            ui.set_style_view(false);
            window.set_size(slint::LogicalSize::new(530., 455.));
            slint::Timer::single_shot(Duration::from_millis(100), move || check_long_list(ui));
            return;
        }
        _ => {}
    }
    let pixels = window.take_snapshot().unwrap();
    output.write_all(pixels.as_bytes()).unwrap();
    slint::Timer::single_shot(Duration::from_millis(29), move || frame(ui, output, n + 1));
}

fn check_long_list(ui: Board) {
    let dir = PathBuf::from(std::env::var_os("DAYWARD_MOTION_CAPTURE").unwrap());
    let snap = |name: &str| {
        let pixels = ui.window().take_snapshot().unwrap();
        image::save_buffer(
            dir.join(name),
            pixels.as_bytes(),
            pixels.width(),
            pixels.height(),
            image::ColorType::Rgba8,
        )
        .unwrap();
    };
    snap("compact.png");
    for index in 1..=7 {
        ui.invoke_create();
        ui.set_member_name(format!("长列表测试 {index}").into());
        ui.set_end(parts(today() + chrono::Days::new(20 + index)));
        ui.invoke_commit();
        assert!(!ui.get_editing());
    }
    snap("before-focus.png");
    slint::Timer::single_shot(Duration::from_millis(240), move || {
        let pixels = ui.window().take_snapshot().unwrap();
        image::save_buffer(
            dir.join("after-focus.png"),
            pixels.as_bytes(),
            pixels.width(),
            pixels.height(),
            image::ColorType::Rgba8,
        )
        .unwrap();
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::KeyPressed {
                text: slint::platform::Key::Return.into(),
            });
        assert_eq!(ui.get_member_name(), "长列表测试 7");
        assert!(ui.get_editing());
        slint::quit_event_loop().unwrap();
    });
}
