//! Manual full-frame benchmark for a realistic console canvas: 239x55 cells (1912x935 px),
//! six style runs per row, screen filled.
//!
//! Run with:
//! `cargo test -p hive-ui --test frame_bench --release -- --ignored --nocapture`

use std::time::{Duration, Instant};

use hive_ui::app::Message;
use hive_ui::console::{ConsolePane, CELL_HEIGHT, CELL_WIDTH};
use hive_ui::views::console as console_view;
use iced_runtime::user_interface::{Cache, UserInterface};
use iced_tiny_skia::graphics::damage;
use iced_tiny_skia::{Layer, Renderer};

const COLS: u16 = 239;
const ROWS: u16 = 55;
const WIDTH: f32 = COLS as f32 * CELL_WIDTH;
const HEIGHT: f32 = ROWS as f32 * CELL_HEIGHT;
const FRAMES: usize = 30;
const WARMUP: usize = 3;
const CHANGE_ROW: u16 = 20;

type Interface<'a> = UserInterface<'a, Message, iced::Theme, Renderer>;

/// One console row with six styled runs, exactly filling the 239-column grid.
fn row_line(row: u16, version: u32) -> String {
    let segments = [
        ("\x1b[1;32m", format!("bold-green-{row:02}-v{version}")),
        ("\x1b[0m", format!("default-{row:02}-console-output")),
        ("\x1b[31m", format!("red-{row:02}-error-message-sample")),
        ("\x1b[0;4;34m", format!("underlined-blue-{row:02}-path")),
        ("\x1b[0;7;35m", format!("inverse-magenta-{row:02}-badge")),
        ("\x1b[0;36m", format!("cyan-{row:02}-trailer-text")),
    ];
    let widths = [40usize, 40, 40, 40, 40, 39];
    let mut line = String::new();
    let mut visible_cols = 0usize;
    for ((sgr, text), width) in segments.iter().zip(widths) {
        line.push_str(sgr);
        let padded = format!("{text:<width$}");
        assert_eq!(padded.chars().count(), width);
        line.push_str(&padded);
        visible_cols += width;
    }
    line.push_str("\x1b[0m");
    assert_eq!(visible_cols, usize::from(COLS));
    line
}

fn sample_screen(version: u32) -> String {
    let mut output = String::new();
    for row in 0..ROWS {
        if row > 0 {
            output.push_str("\r\n");
        }
        output.push_str(&row_line(row, version));
    }
    output
}

fn bench_pane() -> ConsolePane {
    let mut pane = ConsolePane::new(COLS, ROWS);
    pane.session_id = "frame-bench".to_owned();
    pane.attach_replay(1, sample_screen(0).as_bytes(), COLS, ROWS);
    assert!(pane.attached && pane.alive);
    assert!(
        pane.screen()
            .cell(ROWS - 1, 0)
            .is_some_and(|cell| !cell.contents().is_empty()),
        "bottom console row must be filled"
    );
    pane
}

fn build_ui<'a>(pane: &'a ConsolePane, size: iced::Size, renderer: &mut Renderer) -> Interface<'a> {
    UserInterface::<Message, iced::Theme, Renderer>::build(
        console_view::view(pane),
        size,
        Cache::new(),
        renderer,
    )
}

fn draw_ui(interface: &mut Interface<'_>, renderer: &mut Renderer) {
    interface.draw(
        renderer,
        &iced::Theme::Dark,
        &iced_tiny_skia::core::renderer::Style::default(),
        iced::mouse::Cursor::Unavailable,
    );
}

fn ms_per_frame(elapsed: Duration) -> f64 {
    elapsed.as_secs_f64() * 1000.0 / FRAMES as f64
}

fn damage_area(damage: &[iced::Rectangle]) -> f32 {
    damage
        .iter()
        .map(|rect| rect.width * rect.height)
        .sum::<f32>()
}

fn damage_summary(damage: &[iced::Rectangle], canvas_area: f32) -> String {
    let percent = if canvas_area > 0.0 {
        damage_area(damage) / canvas_area * 100.0
    } else {
        0.0
    };
    format!("{} rect(s), {:.2}% of canvas area", damage.len(), percent)
}

const CHROME_TEXT_WIDGETS: usize = 90;
const CHROME_QUADS: usize = 30;

/// Draws realistic app chrome into the current layer after the console view:
/// small quads (panels/badges) and ~90 simple text widgets (`fill_text`, i.e.
/// top-level `Item::Live` text), so `Layer::damage` and the renderer text loop
/// see the same mix as the real 1912x935 window instead of a single canvas
/// `Item::Group`.
fn draw_app_chrome(renderer: &mut Renderer, bounds: iced::Rectangle) {
    use iced_tiny_skia::core::renderer::Quad;
    use iced_tiny_skia::core::text::{LineHeight, Renderer as _, Shaping, Wrapping};
    use iced_tiny_skia::core::{
        alignment, Background, Color, Font, Pixels, Point, Renderer as _, Size, Text,
    };

    let clip_bounds = bounds;

    for index in 0..CHROME_QUADS {
        let col = index % 6;
        let row = index / 6;
        let quad = iced::Rectangle::new(
            iced::Point::new(20.0 + col as f32 * 120.0, 6.0 + row as f32 * 30.0),
            iced::Size::new(96.0, 18.0),
        );
        renderer.fill_quad(
            Quad {
                bounds: quad,
                ..Quad::default()
            },
            Background::Color(Color::from_rgb8(0x24, 0x2a, 0x36)),
        );
    }

    for index in 0..CHROME_TEXT_WIDGETS {
        let col = index % 10;
        let row = index / 10;
        renderer.fill_text(
            Text {
                content: format!("widget label {index:02}"),
                bounds: Size::new(150.0, 18.0),
                size: Pixels(13.0),
                line_height: LineHeight::Relative(1.3),
                font: Font::default(),
                align_x: alignment::Horizontal::Left.into(),
                align_y: alignment::Vertical::Top,
                shaping: Shaping::Basic,
                wrapping: Wrapping::None,
            },
            Point::new(30.0 + col as f32 * 180.0, 30.0 + row as f32 * 26.0),
            Color::from_rgb8(0xC8, 0xD0, 0xE0),
            clip_bounds,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn run_realistic_changed_frame(
    pane: &mut ConsolePane,
    size: iced::Size,
    renderer: &mut Renderer,
    pixmap: &mut tiny_skia::Pixmap,
    mask: &mut tiny_skia::Mask,
    viewport: &iced_tiny_skia::graphics::Viewport,
    viewport_bounds: iced::Rectangle,
    previous_layer: &mut Option<Layer>,
    frame: usize,
) -> (Duration, Vec<iced::Rectangle>) {
    let version = frame as u32 + 1;
    let update = format!(
        "\x1b7\x1b[{};1H\x1b[2K{}\x1b8",
        CHANGE_ROW + 1,
        row_line(CHANGE_ROW, version)
    );
    assert!(
        pane.feed(1000 + frame as u64, update.as_bytes()),
        "changed-row feed must be applied"
    );
    let mut interface = build_ui(pane, size, renderer);

    let started = Instant::now();
    draw_ui(&mut interface, renderer);
    draw_app_chrome(renderer, viewport_bounds);
    let current_layer = renderer
        .layers()
        .first()
        .expect("renderer has a root layer")
        .clone();
    let damage = match previous_layer {
        Some(previous) => damage::group(Layer::damage(previous, &current_layer), viewport_bounds),
        None => vec![viewport_bounds],
    };
    {
        let mut pixels = pixmap.as_mut();
        renderer.draw(&mut pixels, mask, viewport, &damage, iced::Color::WHITE);
    }
    *previous_layer = Some(current_layer);

    (started.elapsed(), damage)
}

#[test]
#[ignore = "manual perf bench"]
fn frame_bench_console_239x55() {
    let mut pane = bench_pane();
    let size = iced::Size::new(WIDTH, HEIGHT);
    let width = WIDTH as u32;
    let height = HEIGHT as u32;
    let canvas_area = WIDTH * HEIGHT;
    println!("frame_bench: console {COLS}x{ROWS} cells, {width}x{height} px, 6 style runs/row");

    let mut renderer = Renderer::new(iced::Font::default(), iced::Pixels(14.0));

    // (a) View construction + layout: `console_view::view` + `UserInterface::build`.
    let started = Instant::now();
    for _ in 0..FRAMES {
        let interface = build_ui(&pane, size, &mut renderer);
        std::hint::black_box(&interface);
    }
    let build_elapsed = started.elapsed();
    println!(
        "(a) view + UserInterface::build: {:.4} ms/frame",
        ms_per_frame(build_elapsed)
    );

    let mut pixmap = tiny_skia::Pixmap::new(width, height).expect("create pixmap");
    let mut mask = tiny_skia::Mask::new(width, height).expect("create mask");
    let viewport =
        iced_tiny_skia::graphics::Viewport::with_physical_size(iced::Size::new(width, height), 1.0);
    let viewport_bounds = iced::Rectangle::with_size(size);
    let full_damage = [iced::Rectangle::new(
        iced::Point::ORIGIN,
        iced::Size::new(WIDTH, HEIGHT),
    )];
    let row_damage = [iced::Rectangle::new(
        iced::Point::new(0.0, f32::from(CHANGE_ROW) * CELL_HEIGHT),
        iced::Size::new(WIDTH, CELL_HEIGHT),
    )];

    let mut interface = build_ui(&pane, size, &mut renderer);

    // (b) `interface.draw` only (text/primitive list generation, no rasterization).
    for _ in 0..WARMUP {
        draw_ui(&mut interface, &mut renderer);
    }
    let started = Instant::now();
    for _ in 0..FRAMES {
        draw_ui(&mut interface, &mut renderer);
    }
    let interface_draw_elapsed = started.elapsed();
    println!(
        "(b) interface.draw: {:.3} ms/frame",
        ms_per_frame(interface_draw_elapsed)
    );

    // (c) `renderer.draw` with damage = the whole canvas.
    for _ in 0..WARMUP {
        draw_ui(&mut interface, &mut renderer);
        let mut pixels = pixmap.as_mut();
        renderer.draw(
            &mut pixels,
            &mut mask,
            &viewport,
            &full_damage,
            iced::Color::WHITE,
        );
    }
    let mut full_draw_elapsed = Duration::ZERO;
    for _ in 0..FRAMES {
        draw_ui(&mut interface, &mut renderer);
        let started = Instant::now();
        {
            let mut pixels = pixmap.as_mut();
            renderer.draw(
                &mut pixels,
                &mut mask,
                &viewport,
                &full_damage,
                iced::Color::WHITE,
            );
        }
        full_draw_elapsed += started.elapsed();
    }
    println!(
        "(c) renderer.draw, damage = full canvas (100%): {:.3} ms/frame",
        ms_per_frame(full_draw_elapsed)
    );

    // (d) `renderer.draw` with damage = one row.
    for _ in 0..WARMUP {
        draw_ui(&mut interface, &mut renderer);
        let mut pixels = pixmap.as_mut();
        renderer.draw(
            &mut pixels,
            &mut mask,
            &viewport,
            &row_damage,
            iced::Color::WHITE,
        );
    }
    let mut row_draw_elapsed = Duration::ZERO;
    for _ in 0..FRAMES {
        draw_ui(&mut interface, &mut renderer);
        let started = Instant::now();
        {
            let mut pixels = pixmap.as_mut();
            renderer.draw(
                &mut pixels,
                &mut mask,
                &viewport,
                &row_damage,
                iced::Color::WHITE,
            );
        }
        row_draw_elapsed += started.elapsed();
    }
    println!(
        "(d) renderer.draw, damage = one row ({}x{}): {:.3} ms/frame",
        WIDTH as u32,
        CELL_HEIGHT as u32,
        ms_per_frame(row_draw_elapsed)
    );

    // (e) Full idle frame: interface.draw + Layer::damage between two identical frames +
    // renderer.draw with that damage. Interface construction (`build_ui`) is prepared before
    // the timer, the same way as in (f).
    draw_ui(&mut interface, &mut renderer);
    let mut previous_layer = renderer
        .layers()
        .first()
        .expect("renderer has a root layer")
        .clone();
    drop(interface);

    let run_idle_frame = |previous_layer: &mut Layer,
                          renderer: &mut Renderer,
                          pixmap: &mut tiny_skia::Pixmap,
                          mask: &mut tiny_skia::Mask,
                          interface: &mut Interface|
     -> (Duration, Vec<iced::Rectangle>) {
        let started = Instant::now();
        draw_ui(interface, renderer);
        let current_layer = renderer
            .layers()
            .first()
            .expect("renderer has a root layer")
            .clone();
        let damage = damage::group(
            Layer::damage(previous_layer, &current_layer),
            viewport_bounds,
        );
        {
            let mut pixels = pixmap.as_mut();
            renderer.draw(&mut pixels, mask, &viewport, &damage, iced::Color::WHITE);
        }
        *previous_layer = current_layer;
        (started.elapsed(), damage)
    };

    for _ in 0..WARMUP {
        let mut interface = build_ui(&pane, size, &mut renderer);
        let _ = run_idle_frame(
            &mut previous_layer,
            &mut renderer,
            &mut pixmap,
            &mut mask,
            &mut interface,
        );
    }
    let mut idle_elapsed = Duration::ZERO;
    let mut idle_damage = Vec::new();
    for _ in 0..FRAMES {
        let mut interface = build_ui(&pane, size, &mut renderer);
        let (elapsed, damage) = run_idle_frame(
            &mut previous_layer,
            &mut renderer,
            &mut pixmap,
            &mut mask,
            &mut interface,
        );
        idle_elapsed += elapsed;
        idle_damage = damage;
    }
    println!(
        "(e) full frame, nothing changed: {:.3} ms/frame (damage: {})",
        ms_per_frame(idle_elapsed),
        damage_summary(&idle_damage, canvas_area)
    );

    // (f) Full frame with one changed console row (re-written in the middle of the screen via
    // save/clear/write/restore, so only that row differs).
    let row_top = f32::from(CHANGE_ROW) * CELL_HEIGHT;
    let row_bottom = row_top + CELL_HEIGHT;
    let mut changed_elapsed = Duration::ZERO;
    let mut changed_damage = Vec::new();
    for frame in 0..FRAMES {
        let version = frame as u32 + 1;
        let update = format!(
            "\x1b7\x1b[{};1H\x1b[2K{}\x1b8",
            CHANGE_ROW + 1,
            row_line(CHANGE_ROW, version)
        );
        // Prepare the terminal update and the interface before the timer, so
        // only drawing, damage diffing and `renderer.draw` are measured (same
        // scope as (e)).
        assert!(
            pane.feed(2 + frame as u64, update.as_bytes()),
            "changed-row feed must be applied"
        );
        let mut interface = build_ui(&pane, size, &mut renderer);

        let started = Instant::now();
        draw_ui(&mut interface, &mut renderer);
        let current_layer = renderer
            .layers()
            .first()
            .expect("renderer has a root layer")
            .clone();
        let damage = damage::group(
            Layer::damage(&previous_layer, &current_layer),
            viewport_bounds,
        );
        {
            let mut pixels = pixmap.as_mut();
            renderer.draw(
                &mut pixels,
                &mut mask,
                &viewport,
                &damage,
                iced::Color::WHITE,
            );
        }
        changed_elapsed += started.elapsed();
        previous_layer = current_layer;
        changed_damage = damage;
    }
    assert!(
        !changed_damage.is_empty(),
        "changing one row must produce damage"
    );
    assert!(
        changed_damage
            .iter()
            .all(|rect| rect.y >= row_top - 6.0 && rect.y + rect.height <= row_bottom + 6.0),
        "one changed row must only damage that row: {changed_damage:?}"
    );
    println!(
        "(f) full frame, one row changed: {:.3} ms/frame (damage: {})",
        ms_per_frame(changed_elapsed),
        damage_summary(&changed_damage, canvas_area)
    );

    // (g) Breakdown of the full-canvas `renderer.draw` cost: text vs background overhead.
    let text_pane = bench_pane();
    let mut empty_pane = ConsolePane::new(COLS, ROWS);
    empty_pane.session_id = "frame-bench-empty".to_owned();
    empty_pane.attach_replay(1, b"", COLS, ROWS);
    assert!(empty_pane.attached && empty_pane.alive);

    let mut five_line_pane = ConsolePane::new(COLS, ROWS);
    five_line_pane.session_id = "frame-bench-five".to_owned();
    let mut five_lines = String::new();
    for row in 0..5u16 {
        if row > 0 {
            five_lines.push_str("\r\n");
        }
        five_lines.push_str(&row_line(row, 0));
    }
    five_line_pane.attach_replay(1, five_lines.as_bytes(), COLS, ROWS);
    assert!(five_line_pane.attached && five_line_pane.alive);

    for (label, pane) in [
        ("(g1) full draw, full text", &text_pane),
        (
            "(g2) full draw, empty screen pane (space runs)",
            &empty_pane,
        ),
        ("(g3) full draw, 5 lines of text", &five_line_pane),
    ] {
        let mut bench_renderer = Renderer::new(iced::Font::default(), iced::Pixels(14.0));
        let mut interface = build_ui(pane, size, &mut bench_renderer);
        for _ in 0..WARMUP {
            draw_ui(&mut interface, &mut bench_renderer);
            let mut pixels = pixmap.as_mut();
            bench_renderer.draw(
                &mut pixels,
                &mut mask,
                &viewport,
                &full_damage,
                iced::Color::WHITE,
            );
        }
        let mut elapsed = Duration::ZERO;
        for _ in 0..FRAMES {
            draw_ui(&mut interface, &mut bench_renderer);
            let started = Instant::now();
            {
                let mut pixels = pixmap.as_mut();
                bench_renderer.draw(
                    &mut pixels,
                    &mut mask,
                    &viewport,
                    &full_damage,
                    iced::Color::WHITE,
                );
            }
            elapsed += started.elapsed();
        }
        println!("{label}: {:.3} ms/frame", ms_per_frame(elapsed));
    }

    // (h) Realistic mixed window: console canvas (`Item::Group`) plus ~90
    // ordinary text widgets (`Item::Live`) and quads in the same layer; full
    // frame with one changed console row. Before the clip-mask fix every widget
    // forced a full-mask clear/fill, adding ~3 ms to this scene.
    let scene_bounds = iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(WIDTH, HEIGHT));
    let mut realistic_pane = bench_pane();
    let mut realistic_renderer = Renderer::new(iced::Font::default(), iced::Pixels(14.0));
    let mut realistic_pixmap = tiny_skia::Pixmap::new(width, height).expect("create pixmap");
    let mut realistic_mask = tiny_skia::Mask::new(width, height).expect("create mask");
    let mut previous_realistic: Option<Layer> = None;

    for warmup in 0..WARMUP {
        let _ = run_realistic_changed_frame(
            &mut realistic_pane,
            size,
            &mut realistic_renderer,
            &mut realistic_pixmap,
            &mut realistic_mask,
            &viewport,
            scene_bounds,
            &mut previous_realistic,
            warmup,
        );
    }
    let mut realistic_elapsed = Duration::ZERO;
    let mut realistic_damage = Vec::new();
    for frame in 0..FRAMES {
        let (elapsed, damage) = run_realistic_changed_frame(
            &mut realistic_pane,
            size,
            &mut realistic_renderer,
            &mut realistic_pixmap,
            &mut realistic_mask,
            &viewport,
            scene_bounds,
            &mut previous_realistic,
            WARMUP + frame,
        );
        realistic_elapsed += elapsed;
        realistic_damage = damage;
    }
    assert!(
        !realistic_damage.is_empty(),
        "changed row in the realistic scene must produce damage"
    );
    assert!(
        realistic_damage
            .iter()
            .all(|rect| { rect.y >= row_top - 6.0 && rect.y + rect.height <= row_bottom + 6.0 }),
        "realistic scene changed-row damage escapes the row: {realistic_damage:?}"
    );
    println!(
        "(h) realistic frame (canvas + {CHROME_QUADS} quads + {CHROME_TEXT_WIDGETS} text widgets), one row changed: {:.3} ms/frame (damage: {})",
        ms_per_frame(realistic_elapsed),
        damage_summary(&realistic_damage, canvas_area)
    );
}
