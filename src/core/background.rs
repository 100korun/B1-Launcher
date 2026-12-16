//! Window background: settings, the built-in emerald gradient and custom
//! images (decoded, scaled and blurred off the UI thread).

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::error::{IoContext, LauncherError, Result};
use super::paths::Paths;

pub const DIM_MAX: u8 = 90;
pub const BLUR_MAX: u8 = 24;
pub const OPACITY_MIN: u8 = 45;
pub const OPACITY_MAX: u8 = 100;
/// File extensions accepted for custom backgrounds.
pub const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp"];

/// Images larger than this are scaled down before use.
const MAX_WIDTH: u32 = 1920;
const MAX_HEIGHT: u32 = 1200;
const GRADIENT_WIDTH: u32 = 640;
const GRADIENT_HEIGHT: u32 = 400;

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Background {
    /// Flat dark theme.
    #[default]
    Plain,
    /// Built-in blurred emerald gradient, generated in code.
    Emerald,
    /// An image copied into the launcher's `backgrounds/` folder.
    Image { file: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub background: Background,
    /// Black overlay over the background, percent.
    pub dim: u8,
    /// Gaussian blur radius for images, pixels.
    pub blur: u8,
    /// Opacity of the sidebar and main panel over the background, percent.
    pub panel_opacity: u8,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            background: Background::Plain,
            dim: 10,
            blur: 0,
            panel_opacity: 55,
        }
    }
}

impl Appearance {
    pub fn sanitize(&mut self) {
        self.dim = self.dim.min(DIM_MAX);
        self.blur = self.blur.min(BLUR_MAX);
        self.panel_opacity = self.panel_opacity.clamp(OPACITY_MIN, OPACITY_MAX);
    }

    /// Blur only matters for images; the gradient is already smooth.
    pub fn effective_blur(&self) -> u8 {
        match self.background {
            Background::Image { .. } => self.blur,
            _ => 0,
        }
    }
}

/// Decoded RGBA pixels, independent of the UI toolkit.
#[derive(Clone, PartialEq, Eq)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl std::fmt::Debug for Rgba {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Rgba({}x{})", self.width, self.height)
    }
}

/// Produces the pixels for a background; `None` for the plain theme.
pub fn render(paths: &Paths, background: &Background, blur: u8) -> Result<Option<Rgba>> {
    match background {
        Background::Plain => Ok(None),
        Background::Emerald => Ok(Some(emerald_gradient(GRADIENT_WIDTH, GRADIENT_HEIGHT))),
        Background::Image { file } => {
            let path = super::archive::safe_join(&paths.backgrounds(), file)?;
            load_image(&path, blur.min(BLUR_MAX)).map(Some)
        }
    }
}

/// Copies a user-picked image into `backgrounds/` and returns its new file
/// name. Older images are removed, except `keep` (the one still saved in the
/// config, in case the settings dialog is cancelled).
pub fn import(paths: &Paths, source: &Path, keep: Option<&str>) -> Result<String> {
    let ext = source
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .filter(|e| IMAGE_EXTENSIONS.contains(&e.as_str()))
        .ok_or_else(|| {
            LauncherError::Unsupported("Поддерживаются только PNG, JPG и WebP".into())
        })?;
    // Make sure it decodes before replacing the current background.
    image::open(source).map_err(|e| LauncherError::parse(source.display().to_string(), e))?;

    let dir = paths.backgrounds();
    std::fs::create_dir_all(&dir).ctx(&dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default();
    let name = format!("background-{stamp}.{ext}");
    let target = dir.join(&name);
    let part = dir.join(format!("{name}.part"));
    std::fs::copy(source, &part).ctx(&part)?;
    std::fs::rename(&part, &target).ctx(&target)?;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            if file != name && Some(file.as_str()) != keep {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    Ok(name)
}

fn load_image(path: &Path, blur: u8) -> Result<Rgba> {
    let mut img = image::open(path)
        .map_err(|e| LauncherError::parse(format!("фон {}", path.display()), e))?;
    if img.width() > MAX_WIDTH || img.height() > MAX_HEIGHT {
        img = img.resize(MAX_WIDTH, MAX_HEIGHT, image::imageops::FilterType::Triangle);
    }
    let mut rgba = img.into_rgba8();
    if blur > 0 {
        // Box-blur approximation: fast enough to re-run while a slider moves.
        rgba = image::imageops::fast_blur(&rgba, f32::from(blur));
    }
    let (width, height) = rgba.dimensions();
    Ok(Rgba {
        width,
        height,
        pixels: rgba.into_raw(),
    })
}

/// Deep emerald gradient with a soft light glow top-left and a faint
/// grey-green glow bottom-right.
pub fn emerald_gradient(width: u32, height: u32) -> Rgba {
    const TOP: [f32; 3] = [6.0, 42.0, 28.0]; // #062a1c
    const BOTTOM: [f32; 3] = [11.0, 61.0, 42.0]; // #0b3d2a
    const GLOW: [f32; 3] = [26.0, 122.0, 82.0]; // #1a7a52
    const GREY_GLOW: [f32; 3] = [74.0, 94.0, 85.0]; // #4a5e55

    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    let (w, h) = (width.max(1) as f32, height.max(1) as f32);
    for y in 0..height {
        for x in 0..width {
            let u = x as f32 / w;
            let v = y as f32 / h;
            let t = (u * 0.35 + v * 0.65).clamp(0.0, 1.0);
            let glow = falloff(u, v, 0.12, 0.08, 0.55) * 0.6;
            let grey = falloff(u, v, 0.92, 0.96, 0.45) * 0.22;
            // Tiny ordered noise breaks up banding after upscaling.
            let dither = (hash(x, y) as f32 / 255.0 - 0.5) * 1.5;
            for c in 0..3 {
                let base = TOP[c] + (BOTTOM[c] - TOP[c]) * t;
                let lit = base + (GLOW[c] - base) * glow;
                let value = lit + (GREY_GLOW[c] - lit) * grey + dither;
                pixels.push(value.round().clamp(0.0, 255.0) as u8);
            }
            pixels.push(255);
        }
    }
    Rgba {
        width,
        height,
        pixels,
    }
}

/// Gaussian-like weight of a glow centred at (cx, cy) with the given radius.
fn falloff(u: f32, v: f32, cx: f32, cy: f32, radius: f32) -> f32 {
    let d2 = (u - cx).powi(2) + (v - cy).powi(2);
    (-d2 / (radius * radius)).exp()
}

fn hash(x: u32, y: u32) -> u8 {
    let mut n = x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263);
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    (n >> 24) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gradient_has_expected_size_and_stays_dark() {
        let img = emerald_gradient(64, 40);
        assert_eq!(img.pixels.len(), 64 * 40 * 4);
        // Every pixel stays dark enough for light text (luminance well below mid-grey).
        for px in img.pixels.chunks(4) {
            let lum =
                0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2]);
            assert!(lum < 110.0, "pixel too bright: {px:?}");
        }
    }

    #[test]
    fn sanitize_clamps_ranges() {
        let mut a = Appearance {
            background: Background::Emerald,
            dim: 200,
            blur: 99,
            panel_opacity: 0,
        };
        a.sanitize();
        assert_eq!(
            (a.dim, a.blur, a.panel_opacity),
            (DIM_MAX, BLUR_MAX, OPACITY_MIN)
        );
        assert_eq!(a.effective_blur(), 0);
    }

    #[test]
    fn background_serde_roundtrip() {
        let bg = Background::Image {
            file: "background-1.png".into(),
        };
        let json = serde_json::to_string(&bg).unwrap();
        assert_eq!(json, r#"{"kind":"image","file":"background-1.png"}"#);
        assert_eq!(serde_json::from_str::<Background>(&json).unwrap(), bg);
    }

    #[test]
    fn render_rejects_escaping_file_names() {
        let tmp = std::env::temp_dir();
        let paths = Paths {
            config_dir: tmp.clone(),
            data_dir: tmp,
        };
        let bg = Background::Image {
            file: "../launcher.json".into(),
        };
        assert!(render(&paths, &bg, 0).is_err());
    }
}
