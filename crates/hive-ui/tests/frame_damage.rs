//! Regression tests for canvas frame damage and clip-mask reuse in the vendored
//! `iced_tiny_skia`.
//!
//! Canvas text used to be created with infinite bounds and clip bounds, so a
//! changed row damaged the whole canvas and every text run rebuilt the full
//! clip mask. Unchanged `Item::Group` primitives were also never considered
//! equal, which made every canvas frame damage its background.

use iced_tiny_skia::core::renderer::Quad;
use iced_tiny_skia::core::{
    alignment, Background, Color, Font, Pixels, Point, Rectangle, Renderer as _, Size, Vector,
};
use iced_tiny_skia::graphics::geometry::{self, Frame, Renderer as _};
use iced_tiny_skia::graphics::Viewport;
use iced_tiny_skia::{Geometry, Layer, Renderer};

const WIDTH: f32 = 400.0;
const ROW_HEIGHT: f32 = 20.0;
const ROWS: usize = 8;
const CANVAS: Size = Size::new(WIDTH, ROW_HEIGHT * ROWS as f32);

type Line = (String, Color);

fn default_lines() -> Vec<Line> {
    (0..ROWS)
        .map(|row| (format!("line-{row:02} console output text"), Color::BLACK))
        .collect()
}

fn build_geometry(renderer: &Renderer, lines: &[Line]) -> Geometry {
    let bounds = Rectangle::new(Point::ORIGIN, CANVAS);
    let mut frame = Frame::with_bounds(renderer, bounds);
    frame.fill_rectangle(Point::ORIGIN, CANVAS, Color::WHITE);

    for (row, (content, color)) in lines.iter().enumerate() {
        frame.fill_text(geometry::Text {
            content: content.clone(),
            position: Point::new(10.0, row as f32 * ROW_HEIGHT + 2.0),
            max_width: f32::INFINITY,
            color: *color,
            size: Pixels(14.0),
            font: Font::default(),
            align_x: alignment::Horizontal::Left.into(),
            align_y: alignment::Vertical::Top,
            ..geometry::Text::default()
        });
    }

    frame.into_geometry()
}

fn layer_for(lines: &[Line]) -> Layer {
    let mut renderer = Renderer::new(Font::default(), Pixels(14.0));
    let bounds = Rectangle::new(Point::ORIGIN, CANVAS);
    renderer.reset(bounds);
    let geometry = build_geometry(&renderer, lines);
    renderer.draw_geometry(geometry);
    renderer
        .layers()
        .first()
        .expect("renderer has a layer")
        .clone()
}

#[test]
fn unchanged_canvas_geometry_produces_no_damage() {
    let lines = default_lines();
    let previous = layer_for(&lines);
    let current = layer_for(&lines);

    let damage = Layer::damage(&previous, &current);
    assert!(
        damage.is_empty(),
        "unchanged canvas geometry must not produce damage, got {damage:?}"
    );
}

#[test]
fn changing_one_line_only_damages_that_line() {
    let previous_lines = default_lines();
    let mut current_lines = previous_lines.clone();
    let changed_row = 4;
    current_lines[changed_row].0 = "changed line content in the console".to_owned();

    let previous = layer_for(&previous_lines);
    let current = layer_for(&current_lines);
    let damage = Layer::damage(&previous, &current);

    assert!(
        !damage.is_empty(),
        "changing one line must damage the changed line"
    );

    let row_top = changed_row as f32 * ROW_HEIGHT;
    let row_bottom = row_top + ROW_HEIGHT;
    let canvas_area = CANVAS.width * CANVAS.height;

    for rect in &damage {
        assert!(
            rect.y >= row_top - 6.0 && rect.y + rect.height <= row_bottom + 6.0,
            "damage rect {rect:?} escapes changed row {row_top}..{row_bottom}"
        );
        assert!(
            rect.height <= ROW_HEIGHT + 12.0,
            "damage rect {rect:?} is taller than the changed row"
        );
        assert!(
            rect.width * rect.height < canvas_area,
            "damage rect {rect:?} must not cover the whole canvas"
        );
    }
}

#[test]
fn partial_row_repaint_does_not_touch_pixels_outside_the_row() {
    let mut renderer = Renderer::new(Font::default(), Pixels(14.0));
    let width = CANVAS.width as u32;
    let height = CANVAS.height as u32;
    let viewport = Viewport::with_physical_size(Size::new(width, height), 1.0);
    let mut pixmap = tiny_skia::Pixmap::new(width, height).expect("create pixmap");
    let mut mask = tiny_skia::Mask::new(width, height).expect("create mask");

    let lines = default_lines();
    let bounds = Rectangle::new(Point::ORIGIN, CANVAS);

    // Frame 1: full repaint.
    renderer.reset(bounds);
    let geometry = build_geometry(&renderer, &lines);
    renderer.draw_geometry(geometry);
    {
        let mut pixels = pixmap.as_mut();
        renderer.draw(&mut pixels, &mut mask, &viewport, &[bounds], Color::WHITE);
    }
    let before = pixmap.data().to_vec();

    // Frame 2: change only the text color of one row and repaint only that row.
    let target_row = 4;
    let mut changed_lines = lines.clone();
    changed_lines[target_row].1 = Color::from_rgb8(0xE0, 0x20, 0x40);
    let row_top = target_row as f32 * ROW_HEIGHT;
    let row_damage = Rectangle::new(
        Point::new(0.0, row_top),
        Size::new(CANVAS.width, ROW_HEIGHT),
    );

    renderer.reset(bounds);
    let geometry = build_geometry(&renderer, &changed_lines);
    renderer.draw_geometry(geometry);
    {
        let mut pixels = pixmap.as_mut();
        renderer.draw(
            &mut pixels,
            &mut mask,
            &viewport,
            &[row_damage],
            Color::WHITE,
        );
    }
    let after = pixmap.data().to_vec();

    let row_start = row_top as u32;
    let row_end = (row_top + ROW_HEIGHT) as u32;
    let mut outside_changed = 0usize;
    let mut inside_changed = 0usize;

    for y in 0..height {
        for x in 0..width {
            let offset = ((y * width + x) * 4) as usize;
            if before[offset..offset + 4] != after[offset..offset + 4] {
                if y >= row_start && y < row_end {
                    inside_changed += 1;
                } else {
                    outside_changed += 1;
                }
            }
        }
    }

    assert_eq!(
        outside_changed, 0,
        "partial row repaint changed pixels outside the damaged row"
    );
    assert!(
        inside_changed > 0,
        "partial row repaint did not repaint the damaged row's text"
    );
}

fn layer_for_translation(lines: &[Line], translation: Vector, bounds: Rectangle) -> Layer {
    let mut renderer = Renderer::new(Font::default(), Pixels(14.0));
    renderer.reset(bounds);
    let geometry = build_geometry(&renderer, lines);
    renderer.with_translation(translation, |renderer| {
        renderer.draw_geometry(geometry);
    });
    renderer
        .layers()
        .first()
        .expect("renderer has a layer")
        .clone()
}

fn damage_covers(damage: &[Rectangle], point: Point) -> bool {
    damage.iter().any(|rect| {
        point.x >= rect.x
            && point.x <= rect.x + rect.width
            && point.y >= rect.y
            && point.y <= rect.y + rect.height
    })
}

#[test]
fn shifting_canvas_translation_damages_old_and_new_text() {
    let lines = default_lines();
    let window = Rectangle::new(Point::ORIGIN, Size::new(WIDTH + 80.0, CANVAS.height + 80.0));
    let previous = layer_for_translation(&lines, Vector::ZERO, window);
    let current = layer_for_translation(&lines, Vector::new(40.0, 30.0), window);

    let damage = Layer::damage(&previous, &current);
    assert!(
        !damage.is_empty(),
        "shifting the canvas translation must damage its text"
    );

    let old_row = Rectangle::new(Point::new(10.0, 2.0), Size::new(120.0, 16.0));
    let new_row = Rectangle::new(Point::new(50.0, 32.0), Size::new(120.0, 16.0));

    for (label, rect) in [("old", old_row), ("new", new_row)] {
        let probes = [
            rect.position(),
            Point::new(rect.x + rect.width, rect.y),
            Point::new(rect.x, rect.y + rect.height),
            Point::new(rect.x + rect.width, rect.y + rect.height),
            rect.center(),
        ];
        for probe in probes {
            assert!(
                damage_covers(&damage, probe),
                "{label} text probe {probe:?} not covered by damage {damage:?}"
            );
        }
    }
}

fn draw_shifted_geometry(
    pixmap: &mut tiny_skia::Pixmap,
    mask: &mut tiny_skia::Mask,
    viewport: &Viewport,
    window: Rectangle,
    translation: Vector,
    geometry: Geometry,
    damage: &[Rectangle],
) {
    let mut renderer = Renderer::new(Font::default(), Pixels(14.0));
    renderer.reset(window);
    renderer.with_translation(translation, |renderer| {
        renderer.draw_geometry(geometry);
    });
    let mut pixels = pixmap.as_mut();
    renderer.draw(&mut pixels, mask, viewport, damage, Color::WHITE);
}

#[test]
fn translated_canvas_text_is_clipped_to_shifted_frame_and_matches_full_on_partial_damage() {
    const WINDOW_W: f32 = 420.0;
    const WINDOW_H: f32 = 240.0;
    const FRAME_W: f32 = 200.0;
    const FRAME_H: f32 = 100.0;

    let window = Rectangle::new(Point::ORIGIN, Size::new(WINDOW_W, WINDOW_H));
    let frame_bounds = Rectangle::new(Point::ORIGIN, Size::new(FRAME_W, FRAME_H));
    let translation = Vector::new(150.0, 80.0);
    let canvas_bg = Color::from_rgb8(0xF0, 0xF2, 0xF4);
    let text_color = Color::BLACK;
    let content = "shifted canvas text must stay visible across the full width";

    let source = Renderer::new(Font::default(), Pixels(14.0));
    let build = |with_text: bool| -> Geometry {
        let mut frame = Frame::with_bounds(&source, frame_bounds);
        frame.fill_rectangle(Point::ORIGIN, frame_bounds.size(), canvas_bg);
        if with_text {
            frame.fill_text(geometry::Text {
                content: content.to_owned(),
                position: Point::new(10.0, 10.0),
                max_width: f32::INFINITY,
                color: text_color,
                size: Pixels(14.0),
                font: Font::default(),
                align_x: alignment::Horizontal::Left.into(),
                align_y: alignment::Vertical::Top,
                ..geometry::Text::default()
            });
        }
        frame.into_geometry()
    };

    let width = WINDOW_W as u32;
    let height = WINDOW_H as u32;
    let viewport = Viewport::with_physical_size(Size::new(width, height), 1.0);
    let mut mask = tiny_skia::Mask::new(width, height).expect("create mask");

    let mut reference = tiny_skia::Pixmap::new(width, height).expect("create reference pixmap");
    draw_shifted_geometry(
        &mut reference,
        &mut mask,
        &viewport,
        window,
        translation,
        build(true),
        &[window],
    );
    let full = reference.data().to_vec();

    let is_dark = |x: u32, y: u32| -> bool {
        let offset = ((y * width + x) * 4) as usize;
        full[offset] < 128 && full[offset + 1] < 128 && full[offset + 2] < 128
    };

    let mut dark_in_right_part = 0usize;
    let mut dark_outside_shifted_frame = 0usize;
    for y in 0..height {
        for x in 0..width {
            if !is_dark(x, y) {
                continue;
            }
            let inside = (150..350).contains(&x) && (80..180).contains(&y);
            if !inside {
                dark_outside_shifted_frame += 1;
            }
            if (250..350).contains(&x) && (80..180).contains(&y) {
                dark_in_right_part += 1;
            }
        }
    }
    assert!(
        dark_in_right_part > 0,
        "translated canvas text must draw glyphs across the shifted frame (x 250..350)"
    );
    assert_eq!(
        dark_outside_shifted_frame, 0,
        "translated canvas text must not draw outside the shifted frame"
    );

    // Partial damage covering the shifted text row must match the full frame
    // inside the damage and keep every pixel outside it untouched.
    let row_damage = Rectangle::new(Point::new(150.0, 80.0), Size::new(FRAME_W, 50.0));
    let mut partial = tiny_skia::Pixmap::new(width, height).expect("create partial pixmap");
    draw_shifted_geometry(
        &mut partial,
        &mut mask,
        &viewport,
        window,
        translation,
        build(false),
        &[window],
    );
    let before = partial.data().to_vec();
    draw_shifted_geometry(
        &mut partial,
        &mut mask,
        &viewport,
        window,
        translation,
        build(true),
        &[row_damage],
    );
    let after = partial.data().to_vec();

    for y in 0..height {
        for x in 0..width {
            let offset = ((y * width + x) * 4) as usize;
            let inside = (x as f32) >= row_damage.x
                && (x as f32) < row_damage.x + row_damage.width
                && (y as f32) >= row_damage.y
                && (y as f32) < row_damage.y + row_damage.height;
            if inside {
                assert_eq!(
                    &after[offset..offset + 4],
                    &full[offset..offset + 4],
                    "pixel ({x},{y}) inside shifted-row damage differs from full render"
                );
            } else {
                assert_eq!(
                    &after[offset..offset + 4],
                    &before[offset..offset + 4],
                    "pixel ({x},{y}) outside shifted-row damage changed"
                );
            }
        }
    }
}

fn build_solid_geometry(renderer: &Renderer, color: Color) -> Geometry {
    let bounds = Rectangle::new(Point::ORIGIN, CANVAS);
    let mut frame = Frame::with_bounds(renderer, bounds);
    frame.fill_rectangle(Point::ORIGIN, CANVAS, color);
    frame.into_geometry()
}

fn render_geometry(
    renderer: &mut Renderer,
    pixmap: &mut tiny_skia::Pixmap,
    mask: &mut tiny_skia::Mask,
    viewport: &Viewport,
    bounds: Rectangle,
    geometry: Geometry,
    damage: &[Rectangle],
) {
    renderer.reset(bounds);
    renderer.draw_geometry(geometry);
    {
        let mut pixels = pixmap.as_mut();
        renderer.draw(&mut pixels, mask, viewport, damage, Color::WHITE);
    }
}

#[test]
fn partial_damage_solid_quad_fast_path_matches_full_render() {
    let width = CANVAS.width as u32;
    let height = CANVAS.height as u32;
    let viewport = Viewport::with_physical_size(Size::new(width, height), 1.0);
    let bounds = Rectangle::new(Point::ORIGIN, CANVAS);
    let color_a = Color::from_rgb8(0x20, 0x30, 0x40);
    let color_b = Color::from_rgb8(0xC0, 0x80, 0x20);
    let damage_rect = Rectangle::new(Point::new(64.0, 40.0), Size::new(37.0, 23.0));

    let mut renderer = Renderer::new(Font::default(), Pixels(14.0));
    let mut mask = tiny_skia::Mask::new(width, height).expect("create mask");

    // Reference: frame B drawn in full into its own buffer.
    let mut reference = tiny_skia::Pixmap::new(width, height).expect("create reference pixmap");
    let geometry_b = build_solid_geometry(&renderer, color_b);
    render_geometry(
        &mut renderer,
        &mut reference,
        &mut mask,
        &viewport,
        bounds,
        geometry_b,
        &[bounds],
    );

    // Partial: start from a fully drawn frame A, then draw frame B only over
    // the small damage rectangle on top.
    let mut partial = tiny_skia::Pixmap::new(width, height).expect("create partial pixmap");
    let geometry_a = build_solid_geometry(&renderer, color_a);
    render_geometry(
        &mut renderer,
        &mut partial,
        &mut mask,
        &viewport,
        bounds,
        geometry_a,
        &[bounds],
    );
    let before = partial.data().to_vec();

    let geometry_b = build_solid_geometry(&renderer, color_b);
    render_geometry(
        &mut renderer,
        &mut partial,
        &mut mask,
        &viewport,
        bounds,
        geometry_b,
        &[damage_rect],
    );
    let after = partial.data().to_vec();
    let reference = reference.data();

    let x0 = damage_rect.x as u32;
    let y0 = damage_rect.y as u32;
    let x1 = (damage_rect.x + damage_rect.width) as u32;
    let y1 = (damage_rect.y + damage_rect.height) as u32;

    for y in 0..height {
        for x in 0..width {
            let offset = ((y * width + x) * 4) as usize;
            let pixel = &after[offset..offset + 4];
            if x >= x0 && x < x1 && y >= y0 && y < y1 {
                assert_eq!(
                    pixel,
                    &reference[offset..offset + 4],
                    "pixel ({x},{y}) inside damage differs from full render"
                );
            } else {
                assert_eq!(
                    pixel,
                    &before[offset..offset + 4],
                    "pixel ({x},{y}) outside damage changed on partial redraw"
                );
            }
        }
    }
}

fn build_spaces_geometry(renderer: &Renderer, content: Option<&str>) -> Geometry {
    let bounds = Rectangle::new(Point::ORIGIN, CANVAS);
    let mut frame = Frame::with_bounds(renderer, bounds);
    frame.fill_rectangle(Point::ORIGIN, CANVAS, Color::WHITE);
    if let Some(content) = content {
        frame.fill_text(geometry::Text {
            content: content.to_owned(),
            position: Point::new(10.0, 4.0),
            max_width: f32::INFINITY,
            color: Color::BLACK,
            size: Pixels(14.0),
            font: Font::default(),
            align_x: alignment::Horizontal::Left.into(),
            align_y: alignment::Vertical::Top,
            ..geometry::Text::default()
        });
    }
    frame.into_geometry()
}

fn render_spaces(renderer: &mut Renderer, content: Option<&str>) -> Vec<u8> {
    let width = CANVAS.width as u32;
    let height = CANVAS.height as u32;
    let viewport = Viewport::with_physical_size(Size::new(width, height), 1.0);
    let bounds = Rectangle::new(Point::ORIGIN, CANVAS);
    let mut pixmap = tiny_skia::Pixmap::new(width, height).expect("create pixmap");
    let mut mask = tiny_skia::Mask::new(width, height).expect("create mask");
    let geometry = build_spaces_geometry(renderer, content);
    render_geometry(
        renderer,
        &mut pixmap,
        &mut mask,
        &viewport,
        bounds,
        geometry,
        &[bounds],
    );
    pixmap.data().to_vec()
}

#[test]
fn space_only_and_trailing_space_text_are_pixel_neutral() {
    let mut renderer = Renderer::new(Font::default(), Pixels(14.0));
    let plain = render_spaces(&mut renderer, None);
    let spaces_only = render_spaces(&mut renderer, Some("                    "));
    assert_eq!(
        spaces_only, plain,
        "text made only of spaces must not change any pixels"
    );

    let text = render_spaces(&mut renderer, Some("hi"));
    let text_with_trailing_spaces = render_spaces(&mut renderer, Some("hi                  "));
    assert_eq!(
        text_with_trailing_spaces, text,
        "trailing spaces must not change rendered pixels"
    );
    assert_ne!(
        text, plain,
        "real text must actually be drawn so the comparison is meaningful"
    );
}

struct FilledQuad {
    bounds: Rectangle,
    quad_bounds: Rectangle,
    color: Color,
}

fn render_quad(
    renderer: &mut Renderer,
    pixmap: &mut tiny_skia::Pixmap,
    mask: &mut tiny_skia::Mask,
    viewport: &Viewport,
    quad: FilledQuad,
    damage: &[Rectangle],
) {
    renderer.reset(quad.bounds);
    renderer.fill_quad(
        Quad {
            bounds: quad.quad_bounds,
            ..Quad::default()
        },
        Background::Color(quad.color),
    );
    {
        let mut pixels = pixmap.as_mut();
        renderer.draw(&mut pixels, mask, viewport, damage, Color::WHITE);
    }
}

#[test]
fn partial_damage_fractional_quad_matches_full_render_and_keeps_aa() {
    let width = CANVAS.width as u32;
    let height = CANVAS.height as u32;
    let viewport = Viewport::with_physical_size(Size::new(width, height), 1.0);
    let bounds = Rectangle::new(Point::ORIGIN, CANVAS);
    let quad_bounds = Rectangle::new(Point::new(40.35, 30.6), Size::new(120.4, 45.25));
    let fill = Color::from_rgb8(0x20, 0x60, 0xC0);
    // Partial damage: covers the whole fractional quad (so the mask is not
    // needed and tiny_skia's masked path cannot introduce rounding) but only
    // part of the canvas.
    let damage_rect = Rectangle::new(Point::new(20.0, 20.0), Size::new(200.0, 100.0));

    let mut renderer = Renderer::new(Font::default(), Pixels(14.0));
    let mut mask = tiny_skia::Mask::new(width, height).expect("create mask");

    // Reference: frame with the fractional quad drawn in full.
    let mut reference = tiny_skia::Pixmap::new(width, height).expect("create reference pixmap");
    render_quad(
        &mut renderer,
        &mut reference,
        &mut mask,
        &viewport,
        FilledQuad {
            bounds,
            quad_bounds,
            color: fill,
        },
        &[bounds],
    );

    // Partial: start from a white frame, then draw the quad over the partial
    // damage rect.
    let mut partial = tiny_skia::Pixmap::new(width, height).expect("create partial pixmap");
    {
        renderer.reset(bounds);
        let mut pixels = partial.as_mut();
        renderer.draw(&mut pixels, &mut mask, &viewport, &[bounds], Color::WHITE);
    }
    render_quad(
        &mut renderer,
        &mut partial,
        &mut mask,
        &viewport,
        FilledQuad {
            bounds,
            quad_bounds,
            color: fill,
        },
        &[damage_rect],
    );

    let x0 = damage_rect.x as u32;
    let y0 = damage_rect.y as u32;
    let x1 = (damage_rect.x + damage_rect.width) as u32;
    let y1 = (damage_rect.y + damage_rect.height) as u32;

    let mut antialiased = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let offset = ((y * width + x) * 4) as usize;
            let partial_pixel = &partial.data()[offset..offset + 4];
            let reference_pixel = &reference.data()[offset..offset + 4];
            assert_eq!(
                partial_pixel, reference_pixel,
                "pixel ({x},{y}) inside damage differs from full render"
            );

            let red = reference_pixel[0];
            if (40..240).contains(&red) {
                antialiased += 1;
            }
        }
    }

    assert!(
        antialiased > 0,
        "fractional quad edges must stay anti-aliased, found no blended pixel"
    );
}

fn build_aligned_text_geometry(
    renderer: &Renderer,
    content: &str,
    position: Point,
    max_width: f32,
    align_x: alignment::Horizontal,
    align_y: alignment::Vertical,
    color: Color,
) -> Geometry {
    let bounds = Rectangle::new(Point::ORIGIN, CANVAS);
    let mut frame = Frame::with_bounds(renderer, bounds);
    frame.fill_rectangle(Point::ORIGIN, CANVAS, Color::WHITE);
    frame.fill_text(geometry::Text {
        content: content.to_owned(),
        position,
        max_width,
        color,
        size: Pixels(20.0),
        font: Font::default(),
        align_x: align_x.into(),
        align_y,
        ..geometry::Text::default()
    });
    frame.into_geometry()
}

fn aligned_layer_for(
    content: &str,
    position: Point,
    max_width: f32,
    align_x: alignment::Horizontal,
    align_y: alignment::Vertical,
    color: Color,
) -> Layer {
    let mut renderer = Renderer::new(Font::default(), Pixels(14.0));
    let bounds = Rectangle::new(Point::ORIGIN, CANVAS);
    renderer.reset(bounds);
    let geometry = build_aligned_text_geometry(
        &renderer, content, position, max_width, align_x, align_y, color,
    );
    renderer.draw_geometry(geometry);
    renderer
        .layers()
        .first()
        .expect("renderer has a layer")
        .clone()
}

#[test]
fn aligned_text_ink_outside_anchor_is_not_culled_on_partial_damage() {
    struct Case {
        name: &'static str,
        position: Point,
        align_x: alignment::Horizontal,
        align_y: alignment::Vertical,
        outside_anchor: fn(u32, u32) -> bool,
    }

    let cases = [
        Case {
            name: "right/top",
            position: Point::new(300.0, 60.0),
            align_x: alignment::Horizontal::Right,
            align_y: alignment::Vertical::Top,
            outside_anchor: |x, _y| x < 300,
        },
        Case {
            name: "center/top",
            position: Point::new(300.0, 60.0),
            align_x: alignment::Horizontal::Center,
            align_y: alignment::Vertical::Top,
            outside_anchor: |x, _y| x < 300,
        },
        Case {
            name: "left/center",
            position: Point::new(80.0, 100.0),
            align_x: alignment::Horizontal::Left,
            align_y: alignment::Vertical::Center,
            outside_anchor: |_x, y| y < 100,
        },
        Case {
            name: "left/bottom",
            position: Point::new(80.0, 120.0),
            align_x: alignment::Horizontal::Left,
            align_y: alignment::Vertical::Bottom,
            outside_anchor: |_x, y| y < 120,
        },
    ];

    let width = CANVAS.width as u32;
    let height = CANVAS.height as u32;
    let viewport = Viewport::with_physical_size(Size::new(width, height), 1.0);
    let bounds = Rectangle::new(Point::ORIGIN, CANVAS);
    let text_color = Color::from_rgb8(0x10, 0x10, 0x10);
    let content = "aligned ink";

    for case in cases {
        let mut renderer = Renderer::new(Font::default(), Pixels(14.0));
        let mut mask = tiny_skia::Mask::new(width, height).expect("create mask");

        // Reference: full render of white background plus aligned text.
        let mut reference = tiny_skia::Pixmap::new(width, height).expect("create reference pixmap");
        let geometry = build_aligned_text_geometry(
            &renderer,
            content,
            case.position,
            160.0,
            case.align_x,
            case.align_y,
            text_color,
        );
        render_geometry(
            &mut renderer,
            &mut reference,
            &mut mask,
            &viewport,
            bounds,
            geometry,
            &[bounds],
        );

        // Baseline: white background only.
        let mut baseline = tiny_skia::Pixmap::new(width, height).expect("create baseline pixmap");
        let background_only = build_solid_geometry(&renderer, Color::WHITE);
        render_geometry(
            &mut renderer,
            &mut baseline,
            &mut mask,
            &viewport,
            bounds,
            background_only,
            &[bounds],
        );

        // Changing an aligned run must damage all of its ink, including ink
        // shifted left/up of the anchor rectangle.
        let previous = aligned_layer_for(
            content,
            case.position,
            160.0,
            case.align_x,
            case.align_y,
            text_color,
        );
        let current = aligned_layer_for(
            content,
            case.position,
            160.0,
            case.align_x,
            case.align_y,
            Color::from_rgb8(0x50, 0x20, 0x20),
        );
        let damage = Layer::damage(&previous, &current);
        assert!(
            !damage.is_empty(),
            "{}: changing aligned text must produce damage",
            case.name
        );
        let mut ink_total = 0usize;
        let mut uncovered = None;
        for y in 0..height {
            for x in 0..width {
                let offset = ((y * width + x) * 4) as usize;
                if reference.data()[offset..offset + 4] == baseline.data()[offset..offset + 4] {
                    continue;
                }
                ink_total += 1;
                let probe = Point::new(x as f32 + 0.5, y as f32 + 0.5);
                if uncovered.is_none() && !damage_covers(&damage, probe) {
                    uncovered = Some((x, y));
                }
            }
        }
        assert!(
            ink_total > 0,
            "{}: aligned text must draw visible ink",
            case.name
        );
        assert!(
            uncovered.is_none(),
            "{}: Layer::damage {damage:?} misses ink pixel {:?}",
            case.name,
            uncovered
        );

        // Find ink pixels (reference differs from baseline) that lie outside
        // the anchor rectangle: old anchor-bounds culling dropped such runs.
        let mut min_x = u32::MAX;
        let mut min_y = u32::MAX;
        let mut max_x = 0u32;
        let mut max_y = 0u32;
        for y in 0..height {
            for x in 0..width {
                let offset = ((y * width + x) * 4) as usize;
                let differs =
                    reference.data()[offset..offset + 4] != baseline.data()[offset..offset + 4];
                if differs && (case.outside_anchor)(x, y) {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        assert!(
            min_x <= max_x,
            "{}: aligned text must draw ink outside its anchor rectangle",
            case.name
        );

        let damage_rect = Rectangle::new(
            Point::new(min_x as f32, min_y as f32),
            Size::new((max_x - min_x + 1) as f32, (max_y - min_y + 1) as f32),
        );

        // Partial: start from the white frame, then redraw the text with damage
        // strictly in the ink area outside the anchor.
        let mut partial = tiny_skia::Pixmap::new(width, height).expect("create partial pixmap");
        let background_only = build_solid_geometry(&renderer, Color::WHITE);
        render_geometry(
            &mut renderer,
            &mut partial,
            &mut mask,
            &viewport,
            bounds,
            background_only,
            &[bounds],
        );

        let geometry = build_aligned_text_geometry(
            &renderer,
            content,
            case.position,
            160.0,
            case.align_x,
            case.align_y,
            text_color,
        );
        render_geometry(
            &mut renderer,
            &mut partial,
            &mut mask,
            &viewport,
            bounds,
            geometry,
            &[damage_rect],
        );

        let mut ink_pixels = 0usize;
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let offset = ((y * width + x) * 4) as usize;
                let partial_pixel = &partial.data()[offset..offset + 4];
                let reference_pixel = &reference.data()[offset..offset + 4];
                assert_eq!(
                    partial_pixel, reference_pixel,
                    "{}: pixel ({x},{y}) inside ink damage differs from full render",
                    case.name
                );
                if partial_pixel != &baseline.data()[offset..offset + 4] {
                    ink_pixels += 1;
                }
            }
        }
        assert!(
            ink_pixels > 0,
            "{}: partial redraw erased the aligned ink outside the anchor",
            case.name
        );
    }
}
