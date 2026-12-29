use crate::core::alignment;
use crate::core::text::{Alignment, Shaping};
use crate::core::{Color, Font, Pixels, Point, Rectangle, Size, Transformation};
use crate::graphics::text::cache::{self, Cache};
use crate::graphics::text::editor;
use crate::graphics::text::font_system;
use crate::graphics::text::paragraph;

use rustc_hash::{FxHashMap, FxHashSet};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::hash_map;

#[derive(Debug)]
pub struct Pipeline {
    glyph_cache: GlyphCache,
    cache: RefCell<Cache>,
    // Local hive patch (same kind as the shadow-clipping fix in engine.rs): keep the
    // `SwashCache` alive across draws instead of allocating a fresh one in `draw()` on every
    // text run. Creating `cosmic_text::SwashCache::new()` per run costs ~120 µs and made a
    // 100x40 console canvas cost ~28 ms/frame; reusing it cuts that roughly in half.
    swash_cache: cosmic_text::SwashCache,
}

impl Pipeline {
    pub fn new() -> Self {
        Pipeline {
            glyph_cache: GlyphCache::new(),
            cache: RefCell::new(Cache::new()),
            swash_cache: cosmic_text::SwashCache::new(),
        }
    }

    // TODO: Shared engine
    #[allow(dead_code)]
    pub fn load_font(&mut self, bytes: Cow<'static, [u8]>) {
        font_system()
            .write()
            .expect("Write font system")
            .load_font(bytes);

        self.cache = RefCell::new(Cache::new());
        self.swash_cache = cosmic_text::SwashCache::new();
    }

    pub fn draw_paragraph(
        &mut self,
        paragraph: &paragraph::Weak,
        position: Point,
        color: Color,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        clip_mask: Option<&tiny_skia::Mask>,
        transformation: Transformation,
    ) {
        let Some(paragraph) = paragraph.upgrade() else {
            return;
        };

        let mut font_system = font_system().write().expect("Write font system");

        draw(
            font_system.raw(),
            &mut self.glyph_cache,
            &mut self.swash_cache,
            paragraph.buffer(),
            position,
            color,
            pixels,
            clip_mask,
            None,
            transformation,
        );
    }

    pub fn draw_editor(
        &mut self,
        editor: &editor::Weak,
        position: Point,
        color: Color,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        clip_mask: Option<&tiny_skia::Mask>,
        transformation: Transformation,
    ) {
        let Some(editor) = editor.upgrade() else {
            return;
        };

        let mut font_system = font_system().write().expect("Write font system");

        draw(
            font_system.raw(),
            &mut self.glyph_cache,
            &mut self.swash_cache,
            editor.buffer(),
            position,
            color,
            pixels,
            clip_mask,
            None,
            transformation,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_cached(
        &mut self,
        content: &str,
        bounds: Rectangle,
        color: Color,
        size: Pixels,
        line_height: Pixels,
        font: Font,
        align_x: Alignment,
        align_y: alignment::Vertical,
        shaping: Shaping,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        clip_mask: Option<&tiny_skia::Mask>,
        effective_clip: Rectangle,
        transformation: Transformation,
    ) {
        let line_height = f32::from(line_height);

        let mut font_system = font_system().write().expect("Write font system");
        let font_system = font_system.raw();

        let key = cache::Key {
            bounds: bounds.size(),
            content,
            font,
            size: size.into(),
            line_height,
            shaping,
            align_x,
        };

        let (_, entry) = self.cache.get_mut().allocate(font_system, key);

        let width = entry.min_bounds.width;
        let height = entry.min_bounds.height;

        let x = match align_x {
            Alignment::Default | Alignment::Left | Alignment::Justified => {
                bounds.x
            }
            Alignment::Center => bounds.x - width / 2.0,
            Alignment::Right => bounds.x - width,
        };

        let y = match align_y {
            alignment::Vertical::Top => bounds.y,
            alignment::Vertical::Center => bounds.y - height / 2.0,
            alignment::Vertical::Bottom => bounds.y - height,
        };

        draw(
            font_system,
            &mut self.glyph_cache,
            &mut self.swash_cache,
            &entry.buffer,
            Point::new(x, y),
            color,
            pixels,
            clip_mask,
            Some(effective_clip),
            transformation,
        );
    }

    pub fn draw_raw(
        &mut self,
        buffer: &cosmic_text::Buffer,
        position: Point,
        color: Color,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        clip_mask: Option<&tiny_skia::Mask>,
        transformation: Transformation,
    ) {
        let mut font_system = font_system().write().expect("Write font system");

        draw(
            font_system.raw(),
            &mut self.glyph_cache,
            &mut self.swash_cache,
            buffer,
            position,
            color,
            pixels,
            clip_mask,
            None,
            transformation,
        );
    }

    pub fn trim_cache(&mut self) {
        self.cache.get_mut().trim();
        self.glyph_cache.trim();
    }
}

#[allow(clippy::too_many_arguments)]
fn draw(
    font_system: &mut cosmic_text::FontSystem,
    glyph_cache: &mut GlyphCache,
    swash: &mut cosmic_text::SwashCache,
    buffer: &cosmic_text::Buffer,
    position: Point,
    color: Color,
    pixels: &mut tiny_skia::PixmapMut<'_>,
    clip_mask: Option<&tiny_skia::Mask>,
    effective_clip: Option<Rectangle>,
    transformation: Transformation,
) {
    let position = position * transformation;

    // Local hive patch: `swash` is owned by `Pipeline` and reused across draws (see `Pipeline`).
    for run in buffer.layout_runs() {
        for glyph in run.glyphs {
            let physical_glyph = glyph.physical(
                (position.x, position.y),
                transformation.scale_factor(),
            );

            if let Some((buffer, placement)) = glyph_cache.allocate(
                physical_glyph.cache_key,
                glyph.color_opt.map(from_color).unwrap_or(color),
                font_system,
                swash,
            ) {
                let pixmap = tiny_skia::PixmapRef::from_bytes(
                    buffer,
                    placement.width,
                    placement.height,
                )
                .expect("Create glyph pixel map");

                let opacity = color.a
                    * glyph
                        .color_opt
                        .map(|c| c.a() as f32 / 255.0)
                        .unwrap_or(1.0);

                let dest_x = physical_glyph.x + placement.left;
                let dest_y = physical_glyph.y - placement.top
                    + (run.line_y * transformation.scale_factor()).round()
                        as i32;

                // Local hive patch: a canvas text run carries
                // `max_width = inf` (so its conservative anchor bounds are
                // clamped to `1e9`), which would keep a clip mask alive for
                // every run on a full frame. Now that the glyph bitmap's
                // destination rect is known, drop the mask per glyph when the
                // glyph already lies inside the effective clip.
                let glyph_clip_mask = match (clip_mask, effective_clip) {
                    (Some(mask), Some(bounds)) => {
                        let destination = Rectangle::new(
                            Point::new(dest_x as f32, dest_y as f32),
                            Size::new(
                                placement.width as f32,
                                placement.height as f32,
                            ),
                        );

                        if destination.is_within(&bounds) {
                            None
                        } else {
                            Some(mask)
                        }
                    }
                    (mask, _) => mask,
                };

                pixels.draw_pixmap(
                    dest_x,
                    dest_y,
                    pixmap,
                    &tiny_skia::PixmapPaint {
                        opacity,
                        ..tiny_skia::PixmapPaint::default()
                    },
                    tiny_skia::Transform::identity(),
                    glyph_clip_mask,
                );
            }
        }
    }
}

fn from_color(color: cosmic_text::Color) -> Color {
    let [r, g, b, a] = color.as_rgba();

    Color::from_rgba8(r, g, b, a as f32 / 255.0)
}

#[derive(Debug, Clone, Default)]
struct GlyphCache {
    entries: FxHashMap<
        (cosmic_text::CacheKey, [u8; 3]),
        (Vec<u32>, cosmic_text::Placement),
    >,
    // Local hive patch: negative cache for glyphs with zero-area images
    // (spaces and other empty glyphs). `swash.get_image_uncached` returns an
    // image with `placement.width * height == 0` and `allocate` used to return
    // `None` without remembering it, so every space in every text run paid for
    // a fresh swash lookup on every frame. Bounded and pruned like `entries`.
    empty: FxHashSet<(cosmic_text::CacheKey, [u8; 3])>,
    recently_used: FxHashSet<(cosmic_text::CacheKey, [u8; 3])>,
    trim_count: usize,
    // Test-only counter of actual `swash.get_image_uncached` lookups, used to
    // prove the negative cache skips swash on repeated draws.
    #[cfg(test)]
    swash_calls: usize,
}

impl GlyphCache {
    const TRIM_INTERVAL: usize = 300;
    const CAPACITY_LIMIT: usize = 16 * 1024;

    fn new() -> Self {
        GlyphCache::default()
    }

    fn allocate(
        &mut self,
        cache_key: cosmic_text::CacheKey,
        color: Color,
        font_system: &mut cosmic_text::FontSystem,
        swash: &mut cosmic_text::SwashCache,
    ) -> Option<(&[u8], cosmic_text::Placement)> {
        let [r, g, b, _a] = color.into_rgba8();
        let key = (cache_key, [r, g, b]);

        if self.empty.contains(&key) {
            let _ = self.recently_used.insert(key);
            return None;
        }

        if let hash_map::Entry::Vacant(entry) = self.entries.entry(key) {
            // TODO: Outline support
            #[cfg(test)]
            {
                self.swash_calls += 1;
            }

            let image = swash.get_image_uncached(font_system, cache_key)?;

            let glyph_size = image.placement.width as usize
                * image.placement.height as usize;

            if glyph_size == 0 {
                drop(entry);
                let _ = self.empty.insert(key);
                let _ = self.recently_used.insert(key);
                return None;
            }

            let mut buffer = vec![0u32; glyph_size];

            match image.content {
                cosmic_text::SwashContent::Mask => {
                    let mut i = 0;

                    // TODO: Blend alpha

                    for _y in 0..image.placement.height {
                        for _x in 0..image.placement.width {
                            buffer[i] = bytemuck::cast(
                                tiny_skia::ColorU8::from_rgba(
                                    b,
                                    g,
                                    r,
                                    image.data[i],
                                )
                                .premultiply(),
                            );

                            i += 1;
                        }
                    }
                }
                cosmic_text::SwashContent::Color => {
                    let mut i = 0;

                    for _y in 0..image.placement.height {
                        for _x in 0..image.placement.width {
                            // TODO: Blend alpha
                            buffer[i >> 2] = bytemuck::cast(
                                tiny_skia::ColorU8::from_rgba(
                                    image.data[i + 2],
                                    image.data[i + 1],
                                    image.data[i],
                                    image.data[i + 3],
                                )
                                .premultiply(),
                            );

                            i += 4;
                        }
                    }
                }
                cosmic_text::SwashContent::SubpixelMask => {
                    // TODO
                }
            }

            let _ = entry.insert((buffer, image.placement));
        }

        let _ = self.recently_used.insert(key);

        self.entries.get(&key).map(|(buffer, placement)| {
            (bytemuck::cast_slice(buffer.as_slice()), *placement)
        })
    }

    pub fn trim(&mut self) {
        if self.trim_count > Self::TRIM_INTERVAL
            || self.recently_used.len() >= Self::CAPACITY_LIMIT
        {
            self.entries
                .retain(|key, _| self.recently_used.contains(key));
            self.empty
                .retain(|key| self.recently_used.contains(key));

            self.recently_used.clear();

            self.entries.shrink_to(Self::CAPACITY_LIMIT);
            self.empty.shrink_to(Self::CAPACITY_LIMIT);
            self.recently_used.shrink_to(Self::CAPACITY_LIMIT);

            self.trim_count = 0;
        } else {
            self.trim_count += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::alignment;
    use crate::core::text::{Alignment, Shaping};
    use crate::core::{Font, Pixels, Point, Size, Transformation};

    #[test]
    fn empty_glyphs_are_negatively_cached() {
        let mut pipeline = Pipeline::new();
        let mut pixmap =
            tiny_skia::Pixmap::new(160, 48).expect("create pixmap");

        let draw = |pipeline: &mut Pipeline, pixmap: &mut tiny_skia::Pixmap| {
            let mut pixels = pixmap.as_mut();
            pipeline.draw_cached(
                "a b  c",
                Rectangle::new(Point::ORIGIN, Size::new(160.0, 48.0)),
                Color::BLACK,
                Pixels(14.0),
                Pixels(18.0),
                Font::default(),
                Alignment::Left,
                alignment::Vertical::Top,
                Shaping::Advanced,
                &mut pixels,
                None,
                Rectangle::new(Point::ORIGIN, Size::new(160.0, 48.0)),
                Transformation::IDENTITY,
            );
            pipeline.glyph_cache.swash_calls
        };

        let first = draw(&mut pipeline, &mut pixmap);
        assert!(
            first > 0,
            "first draw must rasterize glyphs through swash"
        );
        assert!(
            !pipeline.glyph_cache.empty.is_empty(),
            "space glyphs must be recorded in the negative cache"
        );

        let second = draw(&mut pipeline, &mut pixmap);
        assert_eq!(
            second, first,
            "repeated draw must not call swash again for cached empty glyphs"
        );
    }
}
