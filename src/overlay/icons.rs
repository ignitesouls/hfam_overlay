//! Pictures the overlay draws: the HUD logo and the Torrent icon.
//!
//! Both are PNG files in the `data` folder beside the DLL, uploaded to the
//! graphics card once when the overlay starts (hudhook's `initialize`), so
//! changing a picture file needs a game restart. The medals (medal.rs) are
//! built into the DLL instead: `load_png_bytes`.
//!
//! Sharp edges: the graphics card shrinks a big picture by skipping pixels,
//! which makes edges look jagged. So each picture is also prepared at a range
//! of smaller heights with a high-quality filter, and every frame draws the
//! copy closest to the size actually shown (like the HUD font's sizes).

use std::{fs, path::Path};

use hudhook::RenderContext;
use image::{ImageBuffer, Rgba, RgbaImage, imageops::FilterType};
use imgui::TextureId;

use crate::debug_log;

/// The heights (in real screen pixels) pictures are prepared at. They cover
/// the logo (58 px at 1080p) and the Torrent icon (64 px at 1080p) on 1080p,
/// 1440p and 4K screens, with room for `scale`.
const PREPARED_HEIGHTS: [u32; 12] = [32, 40, 48, 58, 64, 72, 77, 86, 96, 116, 128, 154];

/// A picture uploaded to the graphics card at several heights, ready to draw.
pub struct LoadedIcon {
    /// (height in pixels, texture), smallest first. The last is the original.
    copies: Vec<(f32, TextureId)>,
    /// Width ÷ height of the original picture.
    aspect: f32,
}

impl LoadedIcon {
    /// Width for a given height, keeping the picture's shape.
    pub fn width_for_height(&self, height: f32) -> f32 {
        height * self.aspect
    }

    /// The prepared copy to draw at `height`: the smallest one at least that
    /// tall (shrinking a little stays smooth), or the original if none is.
    pub fn texture_for_height(&self, height: f32) -> TextureId {
        self.copies
            .iter()
            .find(|(prepared, _)| *prepared + 0.5 >= height)
            .or(self.copies.last())
            .map(|&(_, texture)| texture)
            .expect("a loaded icon always has its original copy")
    }
}

/// Shrinks a picture to `height` with a Lanczos filter. Colours are weighted
/// by their opacity while shrinking, so see-through pixels can't leave a dark
/// or light fringe around the edges.
fn shrink(image: &RgbaImage, height: u32) -> RgbaImage {
    let width =
        ((image.width() as f32 * height as f32 / image.height() as f32).round() as u32).max(1);
    let premultiplied: ImageBuffer<Rgba<f32>, Vec<f32>> =
        ImageBuffer::from_fn(image.width(), image.height(), |x, y| {
            let [r, g, b, a] = image
                .get_pixel(x, y)
                .0
                .map(|channel| f32::from(channel) / 255.0);
            Rgba([r * a, g * a, b * a, a])
        });
    let small = image::imageops::resize(&premultiplied, width, height, FilterType::Lanczos3);
    ImageBuffer::from_fn(width, height, |x, y| {
        let [r, g, b, a] = small.get_pixel(x, y).0;
        let a = a.clamp(0.0, 1.0);
        let unpremultiply = |channel: f32| {
            let value = if a > 0.0 { channel / a } else { 0.0 };
            (value.clamp(0.0, 1.0) * 255.0).round() as u8
        };
        Rgba([
            unpremultiply(r),
            unpremultiply(g),
            unpremultiply(b),
            (a * 255.0).round() as u8,
        ])
    })
}

/// Reads `data/<file>` beside the DLL and uploads it (plus its smaller copies).
/// Returns `None` (and logs why) if the file is missing or isn't a valid PNG;
/// the overlay keeps working.
pub fn load_png(
    dll_directory: &Path,
    file: &str,
    ctx: &mut dyn RenderContext,
) -> Option<LoadedIcon> {
    let path = dll_directory.join("data").join(file);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            debug_log!("[icons] ❌ Could not read '{}': {error}", path.display());
            return None;
        }
    };
    load_png_bytes(&path.display().to_string(), &bytes, ctx)
}

/// Uploads a PNG that's already in memory. `name` is only for the log.
pub fn load_png_bytes(name: &str, bytes: &[u8], ctx: &mut dyn RenderContext) -> Option<LoadedIcon> {
    let original = match image::load_from_memory_with_format(bytes, image::ImageFormat::Png) {
        Ok(image) => image.into_rgba8(),
        Err(error) => {
            debug_log!("[icons] ❌ '{name}' is not a valid PNG: {error}");
            return None;
        }
    };
    let (width, height) = original.dimensions();

    let mut copies = Vec::new();
    for prepared in PREPARED_HEIGHTS
        .into_iter()
        .filter(|&prepared| prepared < height)
    {
        let small = shrink(&original, prepared);
        match ctx.load_texture(small.as_raw(), small.width(), small.height()) {
            Ok(texture) => copies.push((prepared as f32, texture)),
            Err(error) => debug_log!(
                "[icons] ⚠ Could not upload {prepared}px copy of '{name}': {error:?}"
            ),
        }
    }
    match ctx.load_texture(original.as_raw(), width, height) {
        Ok(texture) => copies.push((height as f32, texture)),
        Err(error) => {
            debug_log!("[icons] ❌ Could not upload '{name}': {error:?}");
            return None;
        }
    }

    debug_log!(
        "[icons] ✅ Loaded '{name}' ({width}x{height}, {} sizes)",
        copies.len()
    );
    Some(LoadedIcon {
        copies,
        aspect: width as f32 / height.max(1) as f32,
    })
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage};

    use super::shrink;

    #[test]
    fn shrinking_keeps_shape_and_leaves_no_dark_fringe() {
        // A solid gold square on a fully transparent, BLACK background.
        let mut image = RgbaImage::from_pixel(100, 50, Rgba([0, 0, 0, 0]));
        for x in 25..75 {
            for y in 0..50 {
                image.put_pixel(x, y, Rgba([240, 200, 100, 255]));
            }
        }
        let small = shrink(&image, 20);
        assert_eq!(small.dimensions(), (40, 20));
        // Edge pixels are partly see-through but still gold, not darkened.
        for pixel in small.pixels().filter(|pixel| pixel.0[3] > 20) {
            assert!(pixel.0[0] > 200, "dark fringe: {pixel:?}");
        }
    }
}