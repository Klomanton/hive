//! Regression test for the vendored `iced_tiny_skia` shadow clipping patch.
//!
//! Previously `draw_quad` drew the shadow pixmap with an unclipped `None`
//! clip mask, so every partial-damage repaint stamped the shadow over the
//! whole quad area — overlays progressively darkened to near-black.

use iced_tiny_skia::core::renderer::Quad;
use iced_tiny_skia::core::{
    Background, Border, Color, Font, Pixels, Point, Rectangle, Renderer as _, Shadow, Size, Vector,
};
use iced_tiny_skia::graphics::Viewport;
use iced_tiny_skia::Renderer;

fn draw_quad_with_shadow(renderer: &mut Renderer) {
    renderer.reset(Rectangle::new(Point::ORIGIN, Size::new(100.0, 100.0)));

    renderer.fill_quad(
        Quad {
            bounds: Rectangle::new(Point::new(20.0, 20.0), Size::new(60.0, 60.0)),
            border: Border::default(),
            shadow: Shadow {
                color: Color::from_rgba8(0, 0, 0, 1.0),
                offset: Vector::ZERO,
                blur_radius: 10.0,
            },
            snap: true,
        },
        Background::Color(Color::WHITE),
    );
}

#[test]
fn partial_damage_does_not_darken_outside_the_damage_rect() {
    let mut renderer = Renderer::new(Font::default(), Pixels(13.0));
    let viewport = Viewport::with_physical_size(Size::new(100, 100), 1.0);

    let mut pixmap = tiny_skia::Pixmap::new(100, 100).expect("create pixmap");
    let mut mask = tiny_skia::Mask::new(100, 100).expect("create mask");

    // Frame 1: full repaint of the shadowed white quad.
    draw_quad_with_shadow(&mut renderer);
    {
        let mut pixels = pixmap.as_mut();
        renderer.draw(
            &mut pixels,
            &mut mask,
            &viewport,
            &[Rectangle::new(Point::ORIGIN, Size::new(100.0, 100.0))],
            Color::WHITE,
        );
    }
    let first = pixmap.pixel(50, 50).expect("pixel in bounds").red();
    assert!(
        first >= 250,
        "frame 1 pixel should be near-white, got {first}"
    );

    // Frame 2: partial damage overlapping the shadowed quad's corner. The
    // shadow must be clipped to the damage mask so (50, 50) stays white.
    draw_quad_with_shadow(&mut renderer);
    {
        let mut pixels = pixmap.as_mut();
        renderer.draw(
            &mut pixels,
            &mut mask,
            &viewport,
            &[Rectangle::new(
                Point::new(20.0, 20.0),
                Size::new(10.0, 10.0),
            )],
            Color::WHITE,
        );
    }

    let after = pixmap.pixel(50, 50).expect("pixel in bounds").red();
    assert!(
        after >= 250,
        "pixel outside the damage rect must stay near-white after a partial \
         redraw, got {after} (shadow was stamped unclipped)"
    );

    // A pixel inside the damage rect was repainted white.
    let inside = pixmap.pixel(25, 25).expect("pixel in bounds").red();
    assert!(
        inside >= 250,
        "pixel inside the damage rect should be repainted white, got {inside}"
    );
}
