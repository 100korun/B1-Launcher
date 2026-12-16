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
pub const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "gif"];

/// Images larger than this are scaled down before use.
const MAX_WIDTH: u32 = 1920;
const MAX_HEIGHT: u32 = 1200;
/// Animated GIFs: at most this many frames, and all frames together at most
/// this many pixels (frames are scaled down to fit), to keep memory sane.
const GIF_MAX_FRAMES: usize = 240;
const GIF_PIXEL_BUDGET: u64 = 24_000_000;
/// Frame delays below this are treated as 100 ms, like browsers do.
const GIF_MIN_DELAY_MS: u32 = 20;
const GRADIENT_WIDTH: u32 = 640;
const GRADIENT_HEIGHT: u32 = 400;

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Background {
    /// Flat dark theme.
    Plain,
    /// Built-in blurred emerald gradient, generated in code (the default).
    #[default]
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
    /// Last imported image, offered again after switching to a preset.
    pub custom_image: Option<String>,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            background: Background::Emerald,
            dim: 50,
            blur: 2,
            panel_opacity: 50,
            custom_image: None,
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

/// Decoded RGBA pixels, independent of the UI toolkit. For an animation
/// frame, `delay_ms` is how long it stays on screen (0 for still images).
#[derive(Clone, PartialEq, Eq)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub delay_ms: u32,
}

impl std::fmt::Debug for Rgba {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Rgba({}x{})", self.width, self.height)
    }
}

/// Produces the frames for a background (one for still images); `None` for
/// the plain theme.
pub fn render(paths: &Paths, background: &Background, blur: u8) -> Result<Option<Vec<Rgba>>> {
    match background {
        Background::Plain => Ok(None),
        Background::Emerald => Ok(Some(vec![emerald_gradient(
            GRADIENT_WIDTH,
            GRADIENT_HEIGHT,
        )])),
        Background::Image { file } => {
            let path = super::archive::safe_join(&paths.backgrounds(), file)?;
            let blur = blur.min(BLUR_MAX);
            let is_gif = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("gif"));
            if is_gif {
                load_gif(&path, blur).map(Some)
            } else {
                load_image(&path, blur).map(|img| Some(vec![img]))
            }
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
            LauncherError::Unsupported(
                crate::core::i18n::t(
                    "Поддерживаются только PNG, JPG, WebP и GIF",
                    "Only PNG, JPG, WebP and GIF are supported",
                )
                .into(),
            )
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
    let mut img = image::open(path).map_err(|e| {
        LauncherError::parse(crate::tr!("фон {}", "background {}", path.display()), e)
    })?;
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
        delay_ms: 0,
    })
}

fn load_gif(path: &Path, blur: u8) -> Result<Vec<Rgba>> {
    use image::AnimationDecoder;
    let parse_err = |e: image::ImageError| {
        LauncherError::parse(crate::tr!("фон {}", "background {}", path.display()), e)
    };
    let file = std::fs::File::open(path).ctx(path)?;
    let decoder =
        image::codecs::gif::GifDecoder::new(std::io::BufReader::new(file)).map_err(parse_err)?;
    let frames: Vec<image::Frame> = decoder
        .into_frames()
        .take(GIF_MAX_FRAMES)
        .collect::<std::result::Result<_, _>>()
        .map_err(parse_err)?;
    let Some(first) = frames.first() else {
        return Err(LauncherError::parse(
            path.display().to_string(),
            crate::core::i18n::t("пустой GIF", "empty GIF"),
        ));
    };
    let (w, h) = first.buffer().dimensions();
    let (tw, th) = gif_frame_size(w, h, frames.len());
    Ok(frames
        .into_iter()
        .map(|frame| {
            let (numer, denom) = frame.delay().numer_denom_ms();
            let delay = numer / denom.max(1);
            let delay_ms = if delay < GIF_MIN_DELAY_MS { 100 } else { delay };
            let mut buf = frame.into_buffer();
            if buf.dimensions() != (tw, th) {
                buf = image::imageops::resize(&buf, tw, th, image::imageops::FilterType::Triangle);
            }
            if blur > 0 {
                buf = image::imageops::fast_blur(&buf, f32::from(blur));
            }
            Rgba {
                width: tw,
                height: th,
                pixels: buf.into_raw(),
                delay_ms,
            }
        })
        .collect())
}

/// Size every GIF frame is scaled to: within the still-image limits and the
/// total pixel budget, keeping the aspect ratio.
fn gif_frame_size(width: u32, height: u32, frames: usize) -> (u32, u32) {
    let (w, h) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let per_frame = GIF_PIXEL_BUDGET as f64 / frames.max(1) as f64;
    let scale = (f64::from(MAX_WIDTH) / w)
        .min(f64::from(MAX_HEIGHT) / h)
        .min((per_frame / (w * h)).sqrt())
        .min(1.0);
    (
        ((w * scale).round() as u32).max(1),
        ((h * scale).round() as u32).max(1),
    )
}

/// One soft light spot: centre and radii in 0..1 image coordinates.
struct Glow {
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    /// Rotation of the `rx` axis, radians.
    angle: f32,
    color: [f32; 3],
    strength: f32,
}

/// Deep emerald backdrop: a bright green glow top-left, a grey-green glow
/// right of centre that trails down-left, and a faint lift top-right.
/// Tuned against the reference picture `gradient.jpeg`.
pub fn emerald_gradient(width: u32, height: u32) -> Rgba {
    const BASE: [f32; 3] = [1.0, 34.0, 19.0]; // #012213
    const GREEN: [f32; 3] = [24.0, 118.0, 80.0]; // #187650
    const SAGE: [f32; 3] = [72.0, 100.0, 86.0]; // #486456
    const GLOWS: [Glow; 3] = [
        Glow {
            cx: 0.17,
            cy: 0.14,
            rx: 0.24,
            ry: 0.28,
            angle: 0.0,
            color: GREEN,
            strength: 1.0,
        },
        // Elongated towards the bottom-left.
        Glow {
            cx: 0.63,
            cy: 0.66,
            rx: 0.30,
            ry: 0.13,
            angle: 2.1,
            color: SAGE,
            strength: 1.0,
        },
        Glow {
            cx: 0.88,
            cy: 0.18,
            rx: 0.20,
            ry: 0.25,
            angle: 0.0,
            color: GREEN,
            strength: 0.12,
        },
    ];

    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    let (w, h) = (width.max(1) as f32, height.max(1) as f32);
    for y in 0..height {
        for x in 0..width {
            let u = (x as f32 + 0.5) / w;
            let v = (y as f32 + 0.5) / h;
            let mut rgb = BASE;
            for g in &GLOWS {
                let (sin, cos) = g.angle.sin_cos();
                let (dx, dy) = (u - g.cx, v - g.cy);
                let along = dx * cos + dy * sin;
                let across = dy * cos - dx * sin;
                let d2 = (along / g.rx).powi(2) + (across / g.ry).powi(2);
                let weight = (-d2).exp() * g.strength;
                for c in 0..3 {
                    rgb[c] += (g.color[c] - BASE[c]) * weight;
                }
            }
            // Tiny noise breaks up banding after the texture is upscaled.
            let dither = (f32::from(hash(x, y)) / 255.0 - 0.5) * 1.5;
            for value in rgb {
                pixels.push((value + dither).round().clamp(0.0, 255.0) as u8);
            }
            pixels.push(255);
        }
    }
    Rgba {
        width,
        height,
        pixels,
        delay_ms: 0,
    }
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

    /// Writes the gradient to `B1_GRADIENT_OUT` for a visual check.
    #[test]
    #[ignore]
    fn dump_gradient() {
        let out = std::env::var("B1_GRADIENT_OUT").expect("set B1_GRADIENT_OUT");
        let img = emerald_gradient(1377, 704);
        image::save_buffer(
            &out,
            &img.pixels,
            img.width,
            img.height,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }

    #[test]
    fn gif_frames_fit_the_budget() {
        assert_eq!(gif_frame_size(400, 300, 10), (400, 300));
        let (w, h) = gif_frame_size(1920, 1080, 120);
        assert!(u64::from(w) * u64::from(h) * 120 <= GIF_PIXEL_BUDGET);
        assert!((f64::from(w) / f64::from(h) - 1920.0 / 1080.0).abs() < 0.02);
    }

    #[test]
    fn decodes_an_animated_gif() {
        use image::codecs::gif::{GifEncoder, Repeat};
        let dir = std::env::temp_dir().join(format!("b1-gif-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("anim.gif");
        {
            let file = std::fs::File::create(&path).unwrap();
            let mut enc = GifEncoder::new(file);
            enc.set_repeat(Repeat::Infinite).unwrap();
            for shade in [0u8, 255] {
                let img = image::RgbaImage::from_pixel(8, 4, image::Rgba([shade, 0, 0, 255]));
                let delay = image::Delay::from_numer_denom_ms(50, 1);
                enc.encode_frame(image::Frame::from_parts(img, 0, 0, delay))
                    .unwrap();
            }
        }
        let frames = load_gif(&path, 0).unwrap();
        assert_eq!(frames.len(), 2);
        assert_eq!(
            (frames[0].width, frames[0].height, frames[0].delay_ms),
            (8, 4, 50)
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn sanitize_clamps_ranges() {
        let mut a = Appearance {
            background: Background::Emerald,
            dim: 200,
            blur: 99,
            panel_opacity: 0,
            custom_image: None,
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
