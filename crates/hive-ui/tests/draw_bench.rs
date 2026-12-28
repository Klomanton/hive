//! Manual render benchmark for the console canvas (100x40 cells, several styled runs per row).
//!
//! Run with:
//! `cargo test -p hive-ui --test draw_bench --release -- --ignored --nocapture`

use std::time::Instant;

use hive_ui::app::Message;
use hive_ui::console::ConsolePane;
use hive_ui::views::console as console_view;
use iced_runtime::user_interface::{Cache, UserInterface};
use iced_tiny_skia::Renderer;

const COLS: u16 = 100;
const ROWS: u16 = 40;
const FRAMES: usize = 30;

fn sample_screen() -> String {
    let mut output = String::new();
    for row in 0..ROWS {
        let green = format!("bold-green-{row:02}-plain-text");
        let plain = format!("default-{row:02}-console-output-text");
        let red = format!("red-{row:02}-error-message-sample");
        let blue = format!("underlined-blue-{row:02}-path");
        // Four style runs per row, exactly filling the 100-column grid.
        output.push_str(&format!(
            "\x1b[1;32m{green:<25}\x1b[0m{plain:<25}\x1b[31m{red:<25}\x1b[0;4;34m{blue:<25}\x1b[0m"
        ));
        if row + 1 < ROWS {
            output.push_str("\r\n");
        }
    }
    output
}

#[test]
#[ignore = "manual perf bench"]
fn draw_console_100x40_multi_style_bench() {
    let mut pane = ConsolePane::new(COLS, ROWS);
    pane.session_id = "bench".to_owned();
    pane.attach_replay(1, sample_screen().as_bytes(), COLS, ROWS);
    assert!(pane.attached && pane.alive);
    // All 40 rows must be filled (a trailing CRLF used to scroll the last row off-screen).
    assert!(
        pane.screen()
            .cell(ROWS - 1, 0)
            .is_some_and(|cell| !cell.contents().is_empty()),
        "bottom console row must be filled"
    );

    let width = u32::from(COLS) * 8;
    let height = u32::from(ROWS) * 17;
    let size = iced::Size::new(width as f32, height as f32);

    let mut renderer = Renderer::new(iced::Font::default(), iced::Pixels(14.0));
    let mut interface = UserInterface::<Message, iced::Theme, Renderer>::build(
        console_view::view(&pane),
        size,
        Cache::new(),
        &mut renderer,
    );

    let mut pixmap = tiny_skia::Pixmap::new(width, height).expect("create pixmap");
    let mut mask = tiny_skia::Mask::new(width, height).expect("create mask");
    let viewport =
        iced_tiny_skia::graphics::Viewport::with_physical_size(iced::Size::new(width, height), 1.0);
    let damage = [iced::Rectangle::new(
        iced::Point::ORIGIN,
        iced::Size::new(width as f32, height as f32),
    )];

    let mut draw_frame = || {
        interface.draw(
            &mut renderer,
            &iced::Theme::Dark,
            &iced_tiny_skia::core::renderer::Style::default(),
            iced::mouse::Cursor::Unavailable,
        );
        let mut pixels = pixmap.as_mut();
        renderer.draw(
            &mut pixels,
            &mut mask,
            &viewport,
            &damage,
            iced::Color::WHITE,
        );
    };

    for _ in 0..3 {
        draw_frame();
    }
    let started = Instant::now();
    for _ in 0..FRAMES {
        draw_frame();
    }
    let elapsed = started.elapsed();
    let ms_per_frame = elapsed.as_secs_f64() * 1000.0 / FRAMES as f64;
    println!(
        "draw_bench: console {COLS}x{ROWS}, 4 style runs/row: {ms_per_frame:.2} ms/frame \
         ({FRAMES} frames in {:.1} ms)",
        elapsed.as_secs_f64() * 1000.0
    );
}
