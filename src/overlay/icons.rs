//! Pictures the overlay draws: the HUD logo and the Torrent icon.
//!
//! Both are PNG files in the `data` folder beside the DLL. They're uploaded to
//! the graphics card once, when the overlay starts (hudhook's `initialize`),
//! so changing a picture file needs a game restart.

use std::{fs, path::Path};

use hudhook::RenderContext;
use imgui::TextureId;

use crate::debug_log;

/// A picture uploaded to the graphics card, ready to draw.
pub struct LoadedIcon {
    pub texture: TextureId,
    /// The picture's own size in pixels, used to keep its shape when scaled.
    pub size: [f32; 2],
}

impl LoadedIcon {
    /// Width for a given height, keeping the picture's shape.
    pub fn width_for_height(&self, height: f32) -> f32 {
        height * self.size[0] / self.size[1].max(1.0)
    }
}

/// Reads `data/<file>` beside the DLL and uploads it. Returns `None` (and logs
/// why) if the file is missing or isn't a valid PNG; the overlay keeps working.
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
    let image = match image::load_from_memory_with_format(&bytes, image::ImageFormat::Png) {
        Ok(image) => image.into_rgba8(),
        Err(error) => {
            debug_log!(
                "[icons] ❌ '{}' is not a valid PNG: {error}",
                path.display()
            );
            return None;
        }
    };
    let (width, height) = image.dimensions();
    match ctx.load_texture(image.as_raw(), width, height) {
        Ok(texture) => {
            debug_log!("[icons] ✅ Loaded '{}' ({width}x{height})", path.display());
            Some(LoadedIcon {
                texture,
                size: [width as f32, height as f32],
            })
        }
        Err(error) => {
            debug_log!(
                "[icons] ❌ Could not upload '{}': {error:?}",
                path.display()
            );
            None
        }
    }
}
