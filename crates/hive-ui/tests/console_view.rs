//! Headless rendering and palette tests for the console canvas view.

use hive_core::SessionState;
use hive_ui::app::Message;
use hive_ui::console::{ConsolePane, CELL_HEIGHT, CELL_WIDTH};
use hive_ui::views::console as console_view;
use iced::advanced::widget::Tree;
use iced::Color;
use vt100::Color as VtColor;

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

fn rgb(color: Color) -> (u8, u8, u8) {
    let [r, g, b, _] = color.into_rgba8();
    (r, g, b)
}

#[test]
fn ansi_palette_matches_orca_cyberpunk_scarlet() {
    let expected = [
        (0x24, 0x00, 0x00),
        (0xff, 0x00, 0x4c),
        (0x00, 0xe6, 0x76),
        (0xff, 0x91, 0x00),
        (0x00, 0xc3, 0xff),
        (0xd5, 0x7b, 0xff),
        (0x00, 0xff, 0xc8),
        (0xb4, 0xba, 0xff),
        (0x67, 0x66, 0xb3),
        (0xff, 0x56, 0x80),
        (0x9d, 0xff, 0x00),
        (0xff, 0xfc, 0x58),
        (0x76, 0xc1, 0xff),
        (0xee, 0x6d, 0xff),
        (0x98, 0xe3, 0xff),
        (0xff, 0xff, 0xff),
    ];
    for (index, expected) in expected.iter().enumerate() {
        assert_eq!(
            rgb(console_view::indexed_color(index as u8)),
            *expected,
            "ANSI index {index}"
        );
    }
    assert_eq!(rgb(console_view::TERMINAL_BG), (0x10, 0x11, 0x16));
    assert_eq!(rgb(console_view::TERMINAL_FG), (0x00, 0xa2, 0xff));
    assert_eq!(rgb(console_view::TERMINAL_CURSOR), (0x9d, 0xff, 0x00));
}

#[test]
fn indexed_and_rgb_colors_resolve() {
    // 6x6x6 color cube.
    assert_eq!(rgb(console_view::indexed_color(16)), (0, 0, 0));
    assert_eq!(rgb(console_view::indexed_color(196)), (255, 0, 0));
    assert_eq!(rgb(console_view::indexed_color(231)), (255, 255, 255));
    // Grayscale ramp.
    assert_eq!(rgb(console_view::indexed_color(232)), (8, 8, 8));
    assert_eq!(rgb(console_view::indexed_color(255)), (238, 238, 238));

    let default = Color::from_rgb8(1, 2, 3);
    assert_eq!(
        console_view::resolve_color(VtColor::Default, default),
        default
    );
    assert_eq!(
        rgb(console_view::resolve_color(VtColor::Idx(1), default)),
        (0xff, 0x00, 0x4c)
    );
    assert_eq!(
        rgb(console_view::resolve_color(
            VtColor::Rgb(10, 20, 30),
            default
        )),
        (10, 20, 30)
    );
}

#[test]
fn console_view_renders_ansi_screen_headlessly() {
    let mut pane = ConsolePane::new(80, 24);
    pane.session_id = "s-1".to_owned();
    pane.attach_replay(
        3,
        b"\x1b[1;32mREADY\x1b[0m\r\n\x1b[4;34mline\x1b[0m \x1b[7minverse\x1b[0m \x1b[38;2;1;2;3mrgb\x1b[0m\r\n",
        80,
        24,
    );
    assert!(pane.screen_text().contains("READY"));
    let alive_nodes = {
        let element = console_view::view(&pane);
        let tree = Tree::new(&element);
        count_nodes(&tree)
    };
    assert!(alive_nodes > 0);

    pane.set_state(SessionState::Stopped);
    let dead_nodes = {
        let element = console_view::view(&pane);
        let tree = Tree::new(&element);
        count_nodes(&tree)
    };
    assert!(
        dead_nodes > alive_nodes,
        "not-alive status line must add nodes: dead={dead_nodes}, alive={alive_nodes}"
    );
}

#[test]
fn unattached_console_and_placeholder_render_hints_headlessly() {
    let pane = ConsolePane::new(80, 24);
    let disconnected = console_view::view(&pane);
    let tree = Tree::new(&disconnected);
    assert!(count_nodes(&tree) > 0);

    let placeholder = console_view::placeholder();
    let tree = Tree::new(&placeholder);
    assert!(count_nodes(&tree) > 0);
}

fn render_console(pane: &ConsolePane, size: iced::Size) -> tiny_skia::Pixmap {
    let mut renderer = iced_tiny_skia::Renderer::new(iced::Font::default(), iced::Pixels(14.0));
    let mut interface =
        iced_runtime::UserInterface::<Message, iced::Theme, iced_tiny_skia::Renderer>::build(
            console_view::view(pane),
            size,
            iced_runtime::user_interface::Cache::new(),
            &mut renderer,
        );
    interface.draw(
        &mut renderer,
        &iced::Theme::Dark,
        &iced_tiny_skia::core::renderer::Style::default(),
        iced::mouse::Cursor::Unavailable,
    );

    let width = size.width as u32;
    let height = size.height as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).expect("create pixmap");
    let mut mask = tiny_skia::Mask::new(width, height).expect("create mask");
    let viewport =
        iced_tiny_skia::graphics::Viewport::with_physical_size(iced::Size::new(width, height), 1.0);
    {
        let mut pixels = pixmap.as_mut();
        renderer.draw(
            &mut pixels,
            &mut mask,
            &viewport,
            &[iced::Rectangle::new(
                iced::Point::ORIGIN,
                iced::Size::new(width as f32, height as f32),
            )],
            Color::WHITE,
        );
    }
    pixmap
}

fn count_exact_color(pixmap: &tiny_skia::Pixmap, expected: (u8, u8, u8)) -> usize {
    let (r, g, b) = expected;
    let mut count = 0;
    for y in 0..pixmap.height() {
        for x in 0..pixmap.width() {
            if let Some(pixel) = pixmap.pixel(x, y) {
                if pixel.alpha() == 255 && (pixel.red(), pixel.green(), pixel.blue()) == (r, g, b) {
                    count += 1;
                }
            }
        }
    }
    count
}

#[test]
fn cursor_is_not_drawn_while_viewing_history_and_scroll_keeps_rendering() {
    let mut pane = ConsolePane::new(20, 6);
    let mut output = String::new();
    for index in 0..20 {
        output.push_str(&format!("row-{index:02}\r\n"));
    }
    pane.attach_replay(1, output.as_bytes(), 20, 6);
    assert!(pane.scrollback_offset() == 0);
    assert!(console_view::cursor_cell(&pane).is_some());

    let size = iced::Size::new(160.0, 102.0);
    let live = render_console(&pane, size);
    // The vendored iced_tiny_skia pipeline writes pixels in BGRA channel order.
    let cursor = (0x00, 0xff, 0x9d);
    let background = (0x16, 0x11, 0x10);
    assert!(
        count_exact_color(&live, cursor) > 0,
        "live console must draw the cursor cell"
    );
    assert!(count_exact_color(&live, background) > 0);

    pane.scroll_up(3);
    assert_eq!(pane.scrollback_offset(), 3);
    assert!(console_view::cursor_cell(&pane).is_none());

    let scrolled = render_console(&pane, size);
    assert_eq!(
        count_exact_color(&scrolled, cursor),
        0,
        "cursor must stay hidden while viewing scrollback"
    );
    assert!(
        count_exact_color(&scrolled, background) > 0,
        "scrolled console must still paint the terminal surface"
    );
}

#[test]
fn wheel_delta_converts_to_scroll_lines() {
    use iced::mouse::ScrollDelta;
    assert_eq!(
        console_view::wheel_scroll_lines(ScrollDelta::Lines { x: 0.0, y: 3.0 }),
        3
    );
    assert_eq!(
        console_view::wheel_scroll_lines(ScrollDelta::Lines { x: 0.0, y: -2.0 }),
        -2
    );
    assert_eq!(
        console_view::wheel_scroll_lines(ScrollDelta::Pixels {
            x: 0.0,
            y: CELL_HEIGHT * 2.0
        }),
        2
    );
    assert_eq!(
        console_view::wheel_scroll_lines(ScrollDelta::Pixels {
            x: 0.0,
            y: -CELL_HEIGHT
        }),
        -1
    );
    // Small touchpad pixel deltas must still scroll at least one line in their direction.
    assert_eq!(
        console_view::wheel_scroll_lines(ScrollDelta::Pixels { x: 0.0, y: 2.0 }),
        1
    );
    assert_eq!(
        console_view::wheel_scroll_lines(ScrollDelta::Pixels { x: 0.0, y: -2.0 }),
        -1
    );
    assert_eq!(
        console_view::wheel_scroll_lines(ScrollDelta::Pixels { x: 0.0, y: 0.0 }),
        0
    );
}

#[test]
fn console_font_advance_matches_cell_grid_without_row_bleed() {
    let text = "ab cd ef gh ij kl mn op qr st uv wx yz 01 23 45 67";
    let cols = text.len() as u16;
    let rows = 3u16;
    let mut pane = ConsolePane::new(cols, rows);
    pane.session_id = "font-grid".to_owned();
    let mut output = b"\x1b[?25l".to_vec();
    output.extend_from_slice(text.as_bytes());
    pane.attach_replay(1, &output, cols, rows);
    assert!(pane.attached && pane.alive);
    assert!(pane.screen().hide_cursor());

    let size = iced::Size::new(f32::from(cols) * CELL_WIDTH, f32::from(rows) * CELL_HEIGHT);
    let pixmap = render_console(&pane, size);
    let bg = rgb(console_view::TERMINAL_BG);
    let terminal_bg = (bg.2, bg.1, bg.0);
    let text_row_end = CELL_HEIGHT as u32;

    let mut ink_columns = vec![false; pixmap.width() as usize];
    for y in 0..text_row_end {
        for x in 0..pixmap.width() {
            if pixel_rgb(&pixmap, x, y) != terminal_bg {
                ink_columns[x as usize] = true;
            }
        }
    }

    // Group ink columns into space-separated glyph groups (gaps inside a word are at most a
    // pixel or two; the blank cell between words leaves a much wider gap) and check every
    // group starts within ±3 px of its first cell. At 13.0 px the shaped run drifted left by
    // ~0.2 px per cell and the last group missed its cell by ~10 px.
    let mut groups: Vec<(usize, usize)> = Vec::new();
    let mut current: Option<(usize, usize)> = None;
    for (x, ink) in ink_columns.iter().enumerate() {
        if !ink {
            continue;
        }
        match &mut current {
            Some((_start, end)) if x <= *end + 3 => *end = x + 1,
            Some((start, end)) => {
                groups.push((*start, *end));
                current = Some((x, x + 1));
            }
            None => current = Some((x, x + 1)),
        }
    }
    if let Some(group) = current {
        groups.push(group);
    }

    let words: Vec<&str> = text.split(' ').collect();
    assert_eq!(
        groups.len(),
        words.len(),
        "every word must form one ink group: {groups:?}"
    );
    let mut col = 0usize;
    for (word, (start, _end)) in words.iter().zip(groups.iter()) {
        let expected_x = col as f32 * CELL_WIDTH;
        let drift = *start as f32 - expected_x;
        assert!(
            drift.abs() <= 3.0,
            "word {word:?} at col {col}: ink starts at {start} px, expected {expected_x} px ±3 (drift {drift})"
        );
        col += word.chars().count() + 1;
    }

    // Glyph ink stays inside its own CELL_HEIGHT row band: the neighbouring rows stay blank.
    for y in text_row_end..pixmap.height() {
        for x in 0..pixmap.width() {
            assert_eq!(
                pixel_rgb(&pixmap, x, y),
                terminal_bg,
                "glyph ink at ({x},{y}) bleeds out of the text row band 0..{CELL_HEIGHT}"
            );
        }
    }
}

fn assert_finite_within(bounds: iced::Rectangle, canvas: iced::Rectangle, what: &str) {
    assert!(
        bounds.x.is_finite()
            && bounds.y.is_finite()
            && bounds.width.is_finite()
            && bounds.height.is_finite(),
        "{what}: bounds must be finite, got {bounds:?}"
    );
    assert!(
        bounds.width >= 0.0 && bounds.height >= 0.0,
        "{what}: negative size in {bounds:?}"
    );
    let epsilon = 0.5;
    let right = bounds.x + bounds.width;
    let bottom = bounds.y + bounds.height;
    let canvas_right = canvas.x + canvas.width;
    let canvas_bottom = canvas.y + canvas.height;
    assert!(
        bounds.x >= canvas.x - epsilon
            && bounds.y >= canvas.y - epsilon
            && right <= canvas_right + epsilon
            && bottom <= canvas_bottom + epsilon,
        "{what}: bounds {bounds:?} escape canvas {canvas:?}"
    );
}

fn sample_console_screen(cols: u16, rows: u16) -> String {
    let mut output = String::new();
    for row in 0..rows {
        if row > 0 {
            output.push_str("\r\n");
        }
        let base = format!("row-{row:02} console output ");
        let mut line = String::new();
        while line.chars().count() < usize::from(cols) {
            line.push_str(&base);
        }
        let line: String = line.chars().take(usize::from(cols)).collect();
        output.push_str(&format!("\x1b[0;36m{line}\x1b[0m"));
    }
    output
}

#[test]
fn console_canvas_fills_viewport_instead_of_default_100x100() {
    for size in [
        iced::Size::new(800.0, 600.0),
        iced::Size::new(1912.0, 935.0),
    ] {
        let (cols, rows) = hive_ui::console::grid_size(size.width, size.height);
        let mut pane = ConsolePane::new(cols, rows);
        pane.session_id = "canvas-size".to_owned();
        let output = sample_console_screen(cols, rows);
        pane.attach_replay(1, output.as_bytes(), cols, rows);
        assert!(pane.attached && pane.alive);

        let mut renderer = iced_tiny_skia::Renderer::new(iced::Font::default(), iced::Pixels(14.0));
        let mut interface =
            iced_runtime::UserInterface::<Message, iced::Theme, iced_tiny_skia::Renderer>::build(
                console_view::view(&pane),
                size,
                iced_runtime::user_interface::Cache::new(),
                &mut renderer,
            );
        interface.draw(
            &mut renderer,
            &iced::Theme::Dark,
            &iced_tiny_skia::core::renderer::Style::default(),
            iced::mouse::Cursor::Unavailable,
        );

        let canvas = iced::Rectangle::new(iced::Point::ORIGIN, size);
        let mut full_canvas_clip = false;
        let mut full_canvas_background_quad = false;
        let mut text_count = 0usize;

        for layer in renderer.layers() {
            for (quad, background) in &layer.quads {
                let bounds = quad.bounds;
                if matches!(background, iced::Background::Color(_))
                    && bounds.x <= canvas.x + 0.5
                    && bounds.y <= canvas.y + 0.5
                    && bounds.width >= size.width - 0.5
                    && bounds.height >= size.height - 0.5
                {
                    full_canvas_background_quad = true;
                }
            }
            for group in &layer.primitives {
                let clip = group.clip_bounds();
                assert_finite_within(clip, canvas, "primitive group clip");
                if (clip.width - size.width).abs() <= 0.5
                    && (clip.height - size.height).abs() <= 0.5
                {
                    full_canvas_clip = true;
                }
                for primitive in group.as_slice() {
                    let bounds = primitive.visible_bounds();
                    assert_finite_within(bounds, canvas, "canvas primitive");
                }
            }

            for group in &layer.text {
                let clip = group.clip_bounds();
                assert_finite_within(clip, canvas, "text group clip");
                for text in group.as_slice() {
                    let bounds = text
                        .visible_bounds()
                        .expect("canvas text must have visible bounds");
                    assert_finite_within(bounds, canvas, "canvas text");
                    text_count += 1;
                }
            }
        }

        assert!(
            text_count > 0,
            "console must emit canvas text runs at {size:?}"
        );
        assert!(
            full_canvas_clip,
            "canvas geometry clip must equal the {size:?} viewport, not 100x100"
        );
        assert!(
            full_canvas_background_quad,
            "console container background must cover the whole {size:?} viewport"
        );

        // Rasterize the real view and check that actual glyph pixels reach the
        // right and bottom parts of the canvas (visible_bounds is trivial for
        // runs with max_width = INFINITY, so pixels are the real proof).
        let width = size.width as u32;
        let height = size.height as u32;
        let viewport = iced_tiny_skia::graphics::Viewport::with_physical_size(
            iced::Size::new(width, height),
            1.0,
        );
        let mut pixmap = tiny_skia::Pixmap::new(width, height).expect("create pixmap");
        let mut mask = tiny_skia::Mask::new(width, height).expect("create mask");
        {
            let mut pixels = pixmap.as_mut();
            renderer.draw(&mut pixels, &mut mask, &viewport, &[canvas], Color::WHITE);
        }

        // The vendored pipeline writes pixels in BGRA channel order.
        let (bg_r, bg_g, bg_b) = rgb(console_view::TERMINAL_BG);
        let terminal_bg = (bg_b, bg_g, bg_r);
        let mut right_pixels = 0usize;
        let mut bottom_pixels = 0usize;
        let bottom_start = height.saturating_sub(2 * CELL_HEIGHT as u32);
        for y in 0..height {
            for x in 0..width {
                let pixel = pixmap.pixel(x, y).expect("pixel within pixmap");
                assert_eq!(pixel.alpha(), 255, "pixel ({x},{y}) must be opaque");
                let color = (pixel.red(), pixel.green(), pixel.blue());
                if color == terminal_bg {
                    continue;
                }
                if x >= width * 3 / 4 {
                    right_pixels += 1;
                }
                if y >= bottom_start {
                    bottom_pixels += 1;
                }
            }
        }
        assert!(
            right_pixels > 0,
            "canvas text glyphs must reach the right part of the {size:?} viewport"
        );
        assert!(
            bottom_pixels > 0,
            "canvas text glyphs must reach the bottom part of the {size:?} viewport"
        );
    }
}

fn draw_frame(
    interface: &mut iced_runtime::UserInterface<'_, Message, iced::Theme, iced_tiny_skia::Renderer>,
    renderer: &mut iced_tiny_skia::Renderer,
    pixmap: &mut tiny_skia::Pixmap,
    mask: &mut tiny_skia::Mask,
    viewport: &iced_tiny_skia::graphics::Viewport,
    damage: &[iced::Rectangle],
) {
    interface.draw(
        renderer,
        &iced::Theme::Dark,
        &iced_tiny_skia::core::renderer::Style::default(),
        iced::mouse::Cursor::Unavailable,
    );
    let mut pixels = pixmap.as_mut();
    renderer.draw(&mut pixels, mask, viewport, damage, Color::WHITE);
}

fn pixel_rgb(pixmap: &tiny_skia::Pixmap, x: u32, y: u32) -> (u8, u8, u8) {
    let pixel = pixmap.pixel(x, y).expect("pixel within pixmap");
    (pixel.red(), pixel.green(), pixel.blue())
}

#[test]
fn console_view_paints_terminal_bg_on_empty_areas_including_partial_damage() {
    // The vendored iced_tiny_skia pipeline writes pixels in BGRA channel order.
    let terminal_bg = (0x16, 0x11, 0x10);
    let sentinel = (0xff, 0x00, 0xff);

    let (cols, rows) = (40u16, 12u16);
    let mut pane = ConsolePane::new(cols, rows);
    pane.session_id = "bg-pixels".to_owned();
    let mut screen = String::new();
    for row in 0..rows {
        if row > 0 {
            screen.push_str("\r\n");
        }
        if row < 2 {
            screen.push_str(&format!("row-{row:02} console output"));
        }
    }
    pane.attach_replay(1, screen.as_bytes(), cols, rows);
    assert!(pane.attached && pane.alive);

    let size = iced::Size::new(
        f32::from(cols) * hive_ui::console::CELL_WIDTH,
        f32::from(rows) * CELL_HEIGHT,
    );
    let width = size.width as u32;
    let height = size.height as u32;
    let viewport =
        iced_tiny_skia::graphics::Viewport::with_physical_size(iced::Size::new(width, height), 1.0);
    let full_damage = [iced::Rectangle::new(
        iced::Point::ORIGIN,
        iced::Size::new(size.width, size.height),
    )];

    let mut renderer = iced_tiny_skia::Renderer::new(iced::Font::default(), iced::Pixels(14.0));
    let mut pixmap = tiny_skia::Pixmap::new(width, height).expect("create pixmap");
    let mut mask = tiny_skia::Mask::new(width, height).expect("create mask");

    // Frame 1: full repaint. Empty areas (including the area below the two text rows and any
    // padding beyond the grid) must be painted with TERMINAL_BG, not left transparent or in the
    // app theme background.
    let mut interface =
        iced_runtime::UserInterface::<Message, iced::Theme, iced_tiny_skia::Renderer>::build(
            console_view::view(&pane),
            size,
            iced_runtime::user_interface::Cache::new(),
            &mut renderer,
        );
    draw_frame(
        &mut interface,
        &mut renderer,
        &mut pixmap,
        &mut mask,
        &viewport,
        &full_damage,
    );
    let previous_layer = renderer
        .layers()
        .first()
        .expect("renderer has a root layer")
        .clone();
    drop(interface);

    for y in 0..height {
        for x in 0..width {
            let pixel = pixmap.pixel(x, y).expect("pixel within pixmap");
            assert_eq!(
                pixel.alpha(),
                255,
                "full frame left pixel ({x},{y}) transparent"
            );
        }
    }
    // Row 10 is empty and the bottom-right pixel is past the last text row.
    let empty_row_y = 10 * CELL_HEIGHT as u32 + CELL_HEIGHT as u32 / 2;
    assert_eq!(pixel_rgb(&pixmap, width - 3, height - 3), terminal_bg);
    assert_eq!(pixel_rgb(&pixmap, width - 3, empty_row_y), terminal_bg);
    assert_eq!(pixel_rgb(&pixmap, 5, empty_row_y), terminal_bg);

    // Frame 2: partial damage when row 1 shrinks from long text to "ok". The old glyph pixels in
    // the damaged row must be repainted with TERMINAL_BG.
    let target_row = 1u16;
    assert!(pane.feed(2, b"\x1b7\x1b[2;1H\x1b[2Kok\x1b[0m\x1b8"));
    let mut interface =
        iced_runtime::UserInterface::<Message, iced::Theme, iced_tiny_skia::Renderer>::build(
            console_view::view(&pane),
            size,
            iced_runtime::user_interface::Cache::new(),
            &mut renderer,
        );
    interface.draw(
        &mut renderer,
        &iced::Theme::Dark,
        &iced_tiny_skia::core::renderer::Style::default(),
        iced::mouse::Cursor::Unavailable,
    );
    let current_layer = renderer
        .layers()
        .first()
        .expect("renderer has a root layer")
        .clone();
    let damage = iced_tiny_skia::Layer::damage(&previous_layer, &current_layer);
    assert!(!damage.is_empty(), "changing one row must produce damage");
    assert!(
        damage
            .iter()
            .all(|rect| rect.y >= f32::from(target_row) * CELL_HEIGHT - 6.0
                && rect.y + rect.height <= f32::from(target_row + 1) * CELL_HEIGHT + 6.0),
        "partial row damage must stay within the changed row: {damage:?}"
    );
    let damage_area: f32 = damage.iter().map(|rect| rect.width * rect.height).sum();
    assert!(
        damage_area < size.width * size.height / 2.0,
        "row damage must be partial: {damage:?}"
    );

    // Poison the damaged pixels first so an unpainted background would be detected.
    for rect in &damage {
        let x0 = rect.x.max(0.0) as u32;
        let y0 = rect.y.max(0.0) as u32;
        let x1 = ((rect.x + rect.width).ceil() as u32).min(width);
        let y1 = ((rect.y + rect.height).ceil() as u32).min(height);
        for y in y0..y1 {
            for x in x0..x1 {
                pixmap.fill_rect(
                    tiny_skia::Rect::from_xywh(x as f32, y as f32, 1.0, 1.0).expect("rect"),
                    &tiny_skia::Paint {
                        shader: tiny_skia::Shader::SolidColor(tiny_skia::Color::from_rgba8(
                            sentinel.2, sentinel.1, sentinel.0, 255,
                        )),
                        anti_alias: false,
                        ..tiny_skia::Paint::default()
                    },
                    tiny_skia::Transform::identity(),
                    None,
                );
            }
        }
    }

    let mut pixels = pixmap.as_mut();
    renderer.draw(&mut pixels, &mut mask, &viewport, &damage, Color::WHITE);

    let row_y = u32::from(target_row) * CELL_HEIGHT as u32 + CELL_HEIGHT as u32 / 2;
    // Near the right end of the old long text, inside the damaged row: the new text is only
    // "ok", so this pixel must be the terminal background (the sentinel must be gone).
    let probe_x = (width - 4).min(
        ((damage
            .iter()
            .map(|rect| rect.x + rect.width)
            .fold(0.0f32, f32::max)) as u32)
            .saturating_sub(1),
    );
    assert!(
        damage.iter().any(|rect| {
            let x = probe_x as f32;
            let y = row_y as f32;
            x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height
        }),
        "probe pixel ({probe_x},{row_y}) must lie inside partial damage {damage:?}"
    );
    assert_eq!(
        pixel_rgb(&pixmap, probe_x, row_y),
        terminal_bg,
        "partial damage must repaint empty cells with TERMINAL_BG"
    );
    assert_ne!(pixel_rgb(&pixmap, probe_x, row_y), sentinel);
    // Untouched empty rows stay TERMINAL_BG too.
    assert_eq!(pixel_rgb(&pixmap, width - 3, empty_row_y), terminal_bg);
}

struct TestClipboard;

impl iced::advanced::Clipboard for TestClipboard {
    fn read(&self, _kind: iced::advanced::clipboard::Kind) -> Option<String> {
        None
    }

    fn write(&mut self, _kind: iced::advanced::clipboard::Kind, _contents: String) {}
}

fn dispatch_wheel(
    pane: &ConsolePane,
    size: iced::Size,
    point: iced::Point,
    delta: iced::mouse::ScrollDelta,
) -> Vec<Message> {
    let mut renderer = iced_tiny_skia::Renderer::new(iced::Font::default(), iced::Pixels(14.0));
    let mut interface =
        iced_runtime::UserInterface::<Message, iced::Theme, iced_tiny_skia::Renderer>::build(
            console_view::view(pane),
            size,
            iced_runtime::user_interface::Cache::new(),
            &mut renderer,
        );
    let event = iced::Event::Mouse(iced::mouse::Event::WheelScrolled { delta });
    let mut messages = Vec::new();
    let mut clipboard = TestClipboard;
    interface.update(
        &[event],
        iced::mouse::Cursor::Available(point),
        &mut renderer,
        &mut clipboard,
        &mut messages,
    );
    messages
}

#[test]
fn wheel_without_mouse_tracking_publishes_console_scroll() {
    let (cols, rows) = (40u16, 10u16);
    let mut pane = ConsolePane::new(cols, rows);
    pane.session_id = "no-mouse".to_owned();
    pane.attach_replay(1, b"hello\r\n", cols, rows);
    assert_eq!(
        pane.screen().mouse_protocol_mode(),
        vt100::MouseProtocolMode::None
    );
    let size = iced::Size::new(f32::from(cols) * CELL_WIDTH, f32::from(rows) * CELL_HEIGHT);
    let messages = dispatch_wheel(
        &pane,
        size,
        iced::Point::new(5.0 * CELL_WIDTH + 4.0, 3.0 * CELL_HEIGHT + 8.0),
        iced::mouse::ScrollDelta::Lines { x: 0.0, y: 3.0 },
    );
    assert_eq!(messages.len(), 1);
    assert!(matches!(messages[0], Message::ConsoleScroll(3)));
}

#[test]
fn wheel_with_mouse_tracking_publishes_cell_and_direction() {
    let (cols, rows) = (40u16, 10u16);
    let mut pane = ConsolePane::new(cols, rows);
    pane.session_id = "mouse".to_owned();
    let mut output = b"\x1b[?1000h\x1b[?1006h".to_vec();
    for index in 0..20 {
        output.extend_from_slice(format!("scroll-row-{index:02}\r\n").as_bytes());
    }
    pane.attach_replay(1, &output, cols, rows);
    assert_ne!(
        pane.screen().mouse_protocol_mode(),
        vt100::MouseProtocolMode::None
    );
    assert!(pane.scrollback_offset() == 0);
    let size = iced::Size::new(f32::from(cols) * CELL_WIDTH, f32::from(rows) * CELL_HEIGHT);
    let point = iced::Point::new(5.0 * CELL_WIDTH + 4.0, 3.0 * CELL_HEIGHT + 8.0);

    let up = dispatch_wheel(
        &pane,
        size,
        point,
        iced::mouse::ScrollDelta::Lines { x: 0.0, y: 3.0 },
    );
    assert_eq!(up.len(), 1);
    assert!(
        matches!(
            up[0],
            Message::ConsoleMouseWheel {
                col: 5,
                row: 3,
                up: true
            }
        ),
        "unexpected messages: {up:?}"
    );
    assert!(!up
        .iter()
        .any(|message| matches!(message, Message::ConsoleScroll(_))));

    let down = dispatch_wheel(
        &pane,
        size,
        point,
        iced::mouse::ScrollDelta::Lines { x: 0.0, y: -3.0 },
    );
    assert_eq!(down.len(), 1);
    assert!(
        matches!(
            down[0],
            Message::ConsoleMouseWheel {
                col: 5,
                row: 3,
                up: false
            }
        ),
        "unexpected messages: {down:?}"
    );
    assert!(!down
        .iter()
        .any(|message| matches!(message, Message::ConsoleScroll(_))));
}

#[test]
fn wheel_with_mouse_tracking_on_dead_pane_publishes_console_scroll() {
    let (cols, rows) = (40u16, 10u16);
    let mut pane = ConsolePane::new(cols, rows);
    pane.session_id = "mouse-dead".to_owned();
    let mut output = b"\x1b[?1000h\x1b[?1006h".to_vec();
    for index in 0..20 {
        output.extend_from_slice(format!("scroll-row-{index:02}\r\n").as_bytes());
    }
    pane.attach_replay(1, &output, cols, rows);
    assert_ne!(
        pane.screen().mouse_protocol_mode(),
        vt100::MouseProtocolMode::None
    );
    pane.set_state(SessionState::Stopped);
    assert!(pane.attached && !pane.alive);
    let size = iced::Size::new(f32::from(cols) * CELL_WIDTH, f32::from(rows) * CELL_HEIGHT);
    let point = iced::Point::new(5.0 * CELL_WIDTH + 4.0, 3.0 * CELL_HEIGHT + 8.0);

    let messages = dispatch_wheel(
        &pane,
        size,
        point,
        iced::mouse::ScrollDelta::Lines { x: 0.0, y: 3.0 },
    );
    assert_eq!(messages.len(), 1);
    assert!(
        matches!(messages[0], Message::ConsoleScroll(3)),
        "unexpected messages: {messages:?}"
    );
    assert!(!messages
        .iter()
        .any(|message| matches!(message, Message::ConsoleMouseWheel { .. })));
}
fn dispatch_console_events(
    pane: &ConsolePane,
    size: iced::Size,
    events: &[(iced::Event, iced::mouse::Cursor)],
) -> Vec<Message> {
    let mut renderer = iced_tiny_skia::Renderer::new(iced::Font::default(), iced::Pixels(14.0));
    let mut interface =
        iced_runtime::UserInterface::<Message, iced::Theme, iced_tiny_skia::Renderer>::build(
            console_view::view(pane),
            size,
            iced_runtime::user_interface::Cache::new(),
            &mut renderer,
        );
    let mut messages = Vec::new();
    let mut clipboard = TestClipboard;
    for (event, cursor) in events {
        interface.update(
            std::slice::from_ref(event),
            *cursor,
            &mut renderer,
            &mut clipboard,
            &mut messages,
        );
    }
    messages
}

#[test]
fn mouse_drag_publishes_selection_start_update_and_end() {
    let (cols, rows) = (40u16, 10u16);
    let mut pane = ConsolePane::new(cols, rows);
    pane.session_id = "select-drag".to_owned();
    pane.attach_replay(1, b"hello world\r\nsecond line\r\n", cols, rows);
    assert!(pane.attached && pane.alive);
    let size = iced::Size::new(f32::from(cols) * CELL_WIDTH, f32::from(rows) * CELL_HEIGHT);
    let press = iced::Point::new(2.0 * CELL_WIDTH + 4.0, 1.0 * CELL_HEIGHT + 8.0);
    let drag = iced::Point::new(7.0 * CELL_WIDTH + 4.0, 1.0 * CELL_HEIGHT + 8.0);
    let outside = iced::Point::new(size.width + 50.0, size.height + 50.0);
    let events = [
        (
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
            iced::mouse::Cursor::Available(press),
        ),
        (
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: drag }),
            iced::mouse::Cursor::Available(drag),
        ),
        (
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: outside }),
            iced::mouse::Cursor::Available(outside),
        ),
        (
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                iced::mouse::Button::Left,
            )),
            iced::mouse::Cursor::Available(outside),
        ),
    ];
    let messages = dispatch_console_events(&pane, size, &events);
    assert_eq!(messages.len(), 4, "unexpected messages: {messages:?}");
    assert!(
        matches!(
            messages[0],
            Message::ConsoleSelectionStart { row: 1, col: 2 }
        ),
        "press must publish the pressed cell: {messages:?}"
    );
    assert!(
        matches!(
            messages[1],
            Message::ConsoleSelectionUpdate { row: 1, col: 7 }
        ),
        "drag must publish the cell under the cursor: {messages:?}"
    );
    assert!(
        matches!(
            messages[2],
            Message::ConsoleSelectionUpdate { row, col } if row == rows - 1 && col == cols - 1
        ),
        "drag outside the canvas must clamp to the last cell: {messages:?}"
    );
    assert!(
        matches!(messages[3], Message::ConsoleSelectionEnd),
        "release must publish selection end: {messages:?}"
    );
}

#[test]
fn mouse_press_on_dead_or_disconnected_pane_publishes_nothing() {
    let (cols, rows) = (20u16, 5u16);
    let mut pane = ConsolePane::new(cols, rows);
    let size = iced::Size::new(f32::from(cols) * CELL_WIDTH, f32::from(rows) * CELL_HEIGHT);
    let point = iced::Point::new(CELL_WIDTH * 2.0 + 1.0, CELL_HEIGHT * 2.0 + 1.0);
    let press = [(
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
        iced::mouse::Cursor::Available(point),
    )];
    assert!(dispatch_console_events(&pane, size, &press).is_empty());

    pane.attach_replay(1, b"dead", cols, rows);
    pane.set_state(SessionState::Stopped);
    assert!(pane.attached && !pane.alive);
    assert!(dispatch_console_events(&pane, size, &press).is_empty());
}

#[test]
fn selected_cells_paint_selection_background_without_touching_neighbours() {
    let (cols, rows) = (12u16, 3u16);
    let mut pane = ConsolePane::new(cols, rows);
    pane.session_id = "select-pixels".to_owned();
    pane.attach_replay(1, b"\x1b[?25lhello", cols, rows);
    assert!(pane.screen().hide_cursor());
    pane.begin_selection(1, 2);
    pane.update_selection(1, 5);

    let size = iced::Size::new(f32::from(cols) * CELL_WIDTH, f32::from(rows) * CELL_HEIGHT);
    let pixmap = render_console(&pane, size);
    let bg = rgb(console_view::TERMINAL_BG);
    let terminal_bg = (bg.2, bg.1, bg.0);
    let selected = rgb(console_view::TERMINAL_SELECTION_BG);
    let selection_bg = (selected.2, selected.1, selected.0);
    let y = CELL_HEIGHT as u32 + CELL_HEIGHT as u32 / 2;
    for col in 2..=5u32 {
        let x = col * CELL_WIDTH as u32 + CELL_WIDTH as u32 / 2;
        assert_eq!(
            pixel_rgb(&pixmap, x, y),
            selection_bg,
            "cell ({col}) inside selection must paint TERMINAL_SELECTION_BG"
        );
    }
    for col in [0u32, 1, 6, 11] {
        let x = col * CELL_WIDTH as u32 + CELL_WIDTH as u32 / 2;
        assert_eq!(
            pixel_rgb(&pixmap, x, y),
            terminal_bg,
            "cell ({col}) outside selection must keep the terminal background"
        );
    }

    // A cell with an explicit ANSI background must also show a visible selection tint, not just
    // the plain foreground-only selection colour.
    let mut styled = ConsolePane::new(cols, rows);
    styled.session_id = "select-styled-pixels".to_owned();
    styled.attach_replay(1, b"\x1b[?25l\x1b[44m    \x1b[0m", cols, rows);
    let size = iced::Size::new(f32::from(cols) * CELL_WIDTH, f32::from(rows) * CELL_HEIGHT);
    let probe_x = CELL_WIDTH as u32 + CELL_WIDTH as u32 / 2;
    let probe_y = CELL_HEIGHT as u32 / 2;
    let unselected_pixmap = render_console(&styled, size);
    let unselected = pixel_rgb(&unselected_pixmap, probe_x, probe_y);
    let blue = rgb(console_view::indexed_color(4));
    assert_eq!(
        unselected,
        (blue.2, blue.1, blue.0),
        "unselected ANSI background cell must paint its blue background"
    );
    styled.begin_selection(0, 0);
    styled.update_selection(0, 2);
    let selected_pixmap = render_console(&styled, size);
    let selected = pixel_rgb(&selected_pixmap, probe_x, probe_y);
    assert_ne!(
        selected, unselected,
        "selected cell with an ANSI background must differ from the same cell unselected"
    );
    assert_ne!(
        selected,
        (selection_bg.0, selection_bg.1, selection_bg.2),
        "styled selected cell must be tinted rather than replaced by the default selection colour"
    );
}

fn dispatch_over_scrim(
    pane: &ConsolePane,
    size: iced::Size,
    events: &[(iced::Event, iced::mouse::Cursor)],
) -> Vec<Message> {
    let scrim = iced::widget::container(iced::widget::Space::new())
        .width(iced::Length::Fill)
        .height(iced::Length::Fill)
        .style(hive_ui::style::scrim);
    let element: iced::Element<'_, Message> =
        iced::widget::stack![console_view::view(pane), scrim].into();
    let mut renderer = iced_tiny_skia::Renderer::new(iced::Font::default(), iced::Pixels(14.0));
    let mut interface =
        iced_runtime::UserInterface::<Message, iced::Theme, iced_tiny_skia::Renderer>::build(
            element,
            size,
            iced_runtime::user_interface::Cache::new(),
            &mut renderer,
        );
    let mut messages = Vec::new();
    let mut clipboard = TestClipboard;
    for (event, cursor) in events {
        interface.update(
            std::slice::from_ref(event),
            *cursor,
            &mut renderer,
            &mut clipboard,
            &mut messages,
        );
    }
    messages
}

#[test]
fn scrim_stack_still_dispatches_console_mouse_messages() {
    let (cols, rows) = (40u16, 10u16);
    let mut pane = ConsolePane::new(cols, rows);
    pane.session_id = "scrim-dispatch".to_owned();
    pane.attach_replay(
        1,
        b"\x1b[?1000h\x1b[?1006hhello world\r\nsecond line\r\n",
        cols,
        rows,
    );
    assert!(pane.attached && pane.alive);
    let size = iced::Size::new(f32::from(cols) * CELL_WIDTH, f32::from(rows) * CELL_HEIGHT);
    let press = iced::Point::new(2.0 * CELL_WIDTH + 4.0, 1.0 * CELL_HEIGHT + 8.0);
    let drag = iced::Point::new(7.0 * CELL_WIDTH + 4.0, 1.0 * CELL_HEIGHT + 8.0);
    let events = [
        (
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
            iced::mouse::Cursor::Available(press),
        ),
        (
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: drag }),
            iced::mouse::Cursor::Available(drag),
        ),
        (
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                iced::mouse::Button::Left,
            )),
            iced::mouse::Cursor::Available(drag),
        ),
        (
            iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
                delta: iced::mouse::ScrollDelta::Lines { x: 0.0, y: 3.0 },
            }),
            iced::mouse::Cursor::Available(drag),
        ),
    ];
    let messages = dispatch_over_scrim(&pane, size, &events);
    assert!(
        matches!(
            messages.first(),
            Some(Message::ConsoleSelectionStart { row: 1, col: 2 })
        ),
        "scrim stack must still dispatch selection start: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, Message::ConsoleSelectionUpdate { row: 1, col: 7 })),
        "scrim stack must still dispatch selection update: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, Message::ConsoleSelectionEnd)),
        "scrim stack must still dispatch selection end: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, Message::ConsoleMouseWheel { up: true, .. })),
        "scrim stack must still dispatch wheel reports: {messages:?}"
    );
}

#[test]
fn cursor_moves_inside_same_cell_publish_one_selection_update() {
    let (cols, rows) = (40u16, 10u16);
    let mut pane = ConsolePane::new(cols, rows);
    pane.session_id = "select-dedupe".to_owned();
    pane.attach_replay(1, b"hello world\r\nsecond line\r\n", cols, rows);
    let size = iced::Size::new(f32::from(cols) * CELL_WIDTH, f32::from(rows) * CELL_HEIGHT);
    let press = iced::Point::new(2.0 * CELL_WIDTH + 4.0, 1.0 * CELL_HEIGHT + 8.0);
    let first = iced::Point::new(5.0 * CELL_WIDTH + 2.0, 1.0 * CELL_HEIGHT + 8.0);
    let second = iced::Point::new(5.0 * CELL_WIDTH + 6.0, 1.0 * CELL_HEIGHT + 8.0);
    let events = [
        (
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
            iced::mouse::Cursor::Available(press),
        ),
        (
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: first }),
            iced::mouse::Cursor::Available(first),
        ),
        (
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: second }),
            iced::mouse::Cursor::Available(second),
        ),
        (
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                iced::mouse::Button::Left,
            )),
            iced::mouse::Cursor::Available(second),
        ),
    ];
    let messages = dispatch_console_events(&pane, size, &events);
    let updates = messages
        .iter()
        .filter(|message| matches!(message, Message::ConsoleSelectionUpdate { .. }))
        .count();
    assert_eq!(
        updates, 1,
        "two moves inside the same grid cell must publish one update: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, Message::ConsoleSelectionUpdate { row: 1, col: 5 })),
        "the single update must name the dragged cell: {messages:?}"
    );
}

#[test]
fn lost_release_resets_drag_on_cursor_leave_unfocus_and_missing_position() {
    let (cols, rows) = (40u16, 10u16);
    let mut pane = ConsolePane::new(cols, rows);
    pane.session_id = "select-reset".to_owned();
    pane.attach_replay(1, b"hello world\r\nsecond line\r\n", cols, rows);
    let size = iced::Size::new(f32::from(cols) * CELL_WIDTH, f32::from(rows) * CELL_HEIGHT);
    let press = iced::Point::new(2.0 * CELL_WIDTH + 4.0, 1.0 * CELL_HEIGHT + 8.0);
    let drag = iced::Point::new(5.0 * CELL_WIDTH + 4.0, 1.0 * CELL_HEIGHT + 8.0);
    let later = iced::Point::new(7.0 * CELL_WIDTH + 4.0, 2.0 * CELL_HEIGHT + 8.0);

    // Pointer leaving the canvas finishes the drag and clears it.
    let leave_events = [
        (
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
            iced::mouse::Cursor::Available(press),
        ),
        (
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: drag }),
            iced::mouse::Cursor::Available(drag),
        ),
        (
            iced::Event::Mouse(iced::mouse::Event::CursorLeft),
            iced::mouse::Cursor::Unavailable,
        ),
        (
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: later }),
            iced::mouse::Cursor::Available(later),
        ),
        (
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                iced::mouse::Button::Left,
            )),
            iced::mouse::Cursor::Available(later),
        ),
    ];
    let messages = dispatch_console_events(&pane, size, &leave_events);
    assert_eq!(
        messages.len(),
        3,
        "cursor leave must end the drag and ignore later moves/releases: {messages:?}"
    );
    assert!(matches!(
        messages[0],
        Message::ConsoleSelectionStart { row: 1, col: 2 }
    ));
    assert!(matches!(
        messages[1],
        Message::ConsoleSelectionUpdate { row: 1, col: 5 }
    ));
    assert!(matches!(messages[2], Message::ConsoleSelectionEnd));

    // Window unfocus finishes the drag the same way.
    let unfocus_events = [
        (
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
            iced::mouse::Cursor::Available(press),
        ),
        (
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: drag }),
            iced::mouse::Cursor::Available(drag),
        ),
        (
            iced::Event::Window(iced::window::Event::Unfocused),
            iced::mouse::Cursor::Available(drag),
        ),
        (
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: later }),
            iced::mouse::Cursor::Available(later),
        ),
    ];
    let messages = dispatch_console_events(&pane, size, &unfocus_events);
    assert_eq!(
        messages.len(),
        3,
        "window unfocus must end the drag and ignore later moves: {messages:?}"
    );
    assert!(matches!(
        messages[0],
        Message::ConsoleSelectionStart { row: 1, col: 2 }
    ));
    assert!(matches!(
        messages[1],
        Message::ConsoleSelectionUpdate { row: 1, col: 5 }
    ));
    assert!(matches!(messages[2], Message::ConsoleSelectionEnd));

    // A move without a pointer position drops the drag instead of leaving it stuck.
    let missing_events = [
        (
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
            iced::mouse::Cursor::Available(press),
        ),
        (
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: drag }),
            iced::mouse::Cursor::Unavailable,
        ),
        (
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: later }),
            iced::mouse::Cursor::Available(later),
        ),
    ];
    let messages = dispatch_console_events(&pane, size, &missing_events);
    assert_eq!(
        messages.len(),
        2,
        "missing cursor position must finish the drag and ignore later moves: {messages:?}"
    );
    assert!(matches!(
        messages[0],
        Message::ConsoleSelectionStart { row: 1, col: 2 }
    ));
    assert!(matches!(messages[1], Message::ConsoleSelectionEnd));
}
