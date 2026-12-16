//! Custom window background: texture cache, painting and settings rows.

use eframe::egui::{self, Color32, RichText, Stroke, Ui};

use super::{theme, widgets};
use crate::app::App;
use crate::core::background::{
    Appearance, BLUR_MAX, Background, DIM_MAX, OPACITY_MAX, OPACITY_MIN, Rgba,
};
use crate::core::tasks::Command;

type Key = (Background, u8);
/// Title, hint, value, range, unit suffix, enabled.
type SliderSpec<'a> = (
    &'a str,
    &'a str,
    &'a mut u8,
    std::ops::RangeInclusive<u8>,
    &'a str,
    bool,
);

#[derive(Default)]
pub struct BackgroundState {
    /// Frames with their delays in ms; one frame for still images.
    frames: Vec<(egui::TextureHandle, u32)>,
    /// When the animation started (egui time, seconds).
    started: f64,
    /// What `frames` shows (or failed to show).
    shown: Option<Key>,
    /// A render request is in flight; at most one at a time.
    pending: Option<Key>,
    /// Thumbnail of the built-in gradient for the preset card.
    emerald_thumb: Option<egui::TextureHandle>,
}

/// The appearance to draw. The appearance page edits the config directly,
/// so changes show up live.
fn current(app: &App) -> Appearance {
    app.config.settings.appearance.clone()
}

/// Paints the background behind the panels and sets the panel opacity.
/// Returns whether a background is shown.
pub fn paint(app: &mut App, ui: &mut Ui) -> bool {
    let appearance = current(app);
    if appearance.background == Background::Plain {
        theme::set_panel_opacity(1.0);
        return false;
    }
    let key = (appearance.background.clone(), appearance.effective_blur());
    if app.background.shown.as_ref() != Some(&key) && app.background.pending.is_none() {
        app.background.pending = Some(key.clone());
        app.send(Command::RenderBackground {
            background: key.0,
            blur: key.1,
        });
    }

    let rect = ui.ctx().content_rect();
    let now = ui.input(|i| i.time);
    let frame = current_frame(&app.background, now, ui.ctx());
    let painter = ui.painter();
    match frame {
        Some(tex) => {
            painter.image(
                tex.id(),
                rect,
                cover_uv(tex.resolution_vec2(), rect.size()),
                Color32::WHITE,
            );
        }
        None => {
            painter.rect_filled(rect, 0.0, theme::BG);
        }
    }
    let dim = f32::from(appearance.dim) / 100.0;
    painter.rect_filled(rect, 0.0, Color32::from_black_alpha((dim * 255.0) as u8));
    theme::set_panel_opacity(f32::from(appearance.panel_opacity) / 100.0);
    true
}

/// The texture to show now; schedules a repaint for the next GIF frame.
fn current_frame(
    state: &BackgroundState,
    now: f64,
    ctx: &egui::Context,
) -> Option<egui::TextureHandle> {
    let total: u32 = state.frames.iter().map(|(_, d)| *d).sum();
    if state.frames.len() < 2 || total == 0 {
        return state.frames.first().map(|(t, _)| t.clone());
    }
    let elapsed = (((now - state.started) * 1000.0) as u64 % u64::from(total)) as u32;
    let mut acc = 0;
    for (tex, delay) in &state.frames {
        acc += delay;
        if elapsed < acc {
            ctx.request_repaint_after(std::time::Duration::from_millis(u64::from(acc - elapsed)));
            return Some(tex.clone());
        }
    }
    state.frames.last().map(|(t, _)| t.clone())
}

/// UV rectangle that fills `target` with the image, cropping the overflow.
fn cover_uv(image: egui::Vec2, target: egui::Vec2) -> egui::Rect {
    let (ia, ta) = (image.x / image.y.max(1.0), target.x / target.y.max(1.0));
    let (w, h) = if ia > ta {
        (ta / ia, 1.0)
    } else {
        (1.0, ia / ta)
    };
    egui::Rect::from_center_size(egui::pos2(0.5, 0.5), egui::vec2(w, h))
}

pub fn on_rendered(
    app: &mut App,
    ctx: &egui::Context,
    background: Background,
    blur: u8,
    result: Result<Option<Vec<Rgba>>, String>,
) {
    app.background.pending = None;
    match result {
        Ok(Some(images)) => {
            app.background.frames = images
                .iter()
                .enumerate()
                .map(|(i, img)| {
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [img.width as usize, img.height as usize],
                        &img.pixels,
                    );
                    let tex = ctx.load_texture(
                        format!("window-background-{i}"),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    (tex, img.delay_ms)
                })
                .collect();
            app.background.started = ctx.input(|i| i.time);
        }
        Ok(None) => app.background.frames.clear(),
        Err(e) => {
            app.background.frames.clear();
            app.toasts.error(crate::tr!(
                "Не удалось загрузить фон: {e}",
                "Could not load the background: {e}"
            ));
        }
    }
    // Remember failures too, so a broken file is not retried every frame.
    app.background.shown = Some((background, blur));
}

pub fn on_imported(app: &mut App, result: Result<String, String>) {
    match result {
        Ok(file) => {
            let a = &mut app.config.settings.appearance;
            a.custom_image = Some(file.clone());
            a.background = Background::Image { file };
            app.save_config();
        }
        Err(e) => app.toasts.error(crate::tr!(
            "Не удалось установить фон: {e}",
            "Could not set the background: {e}"
        )),
    }
}

/// The "Фон и оформление" page.
pub fn page(app: &mut App, ui: &mut Ui) {
    let mut a = app.config.settings.appearance.clone();
    let mut changed = false;
    let mut save = false;
    {
        {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(
                            RichText::new(crate::core::i18n::t(
                                "Пользовательский фон окна",
                                "Custom window background",
                            ))
                            .font(theme::heading(theme::FONT_BODY))
                            .color(theme::TEXT),
                        );
                        ui.label(
                            RichText::new(crate::core::i18n::t(
                                "Поддерживаются PNG, JPG, WebP и анимированные GIF",
                                "PNG, JPG, WebP and animated GIF are supported",
                            ))
                            .color(theme::TEXT_DIM)
                            .size(theme::FONT_SMALL),
                        );
                    });
                    widgets::right_row(ui, |ui| {
                        let upload = widgets::icon_text_button(
                            ui,
                            widgets::Icon::Upload,
                            crate::core::i18n::t("Загрузить файл", "Upload file"),
                            theme::ACCENT_DIM,
                            theme::ACCENT_HOVER,
                            Stroke::new(theme::STROKE, theme::ACCENT_PRESSED),
                            theme::BUTTON_HEIGHT,
                        );
                        if upload.clicked() {
                            app.send(Command::PickBackground { keep: None });
                        }
                    });
                });
                ui.add_space(theme::SPACE);
                if presets(app, ui, &mut a) {
                    changed = true;
                    save = true;
                }
            });
            ui.add_space(theme::SPACE_LG);

            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                let custom = a.background != Background::Plain;
                let image = matches!(a.background, Background::Image { .. });
                let rows: [SliderSpec; 3] = [
                    (
                        crate::core::i18n::t("Затемнение фона", "Background dimming"),
                        crate::core::i18n::t("Чтобы текст не сливался", "Keeps text readable"),
                        &mut a.dim,
                        0..=DIM_MAX,
                        " %",
                        custom,
                    ),
                    (
                        crate::core::i18n::t("Размытие", "Blur"),
                        crate::core::i18n::t(
                            "Смягчает мелкие детали картинки",
                            "Softens fine details of the image",
                        ),
                        &mut a.blur,
                        0..=BLUR_MAX,
                        " px",
                        image,
                    ),
                    (
                        crate::core::i18n::t("Плотность панелей", "Panel density"),
                        crate::core::i18n::t(
                            "Сайдбар, списки и карточки",
                            "Sidebar, lists and cards",
                        ),
                        &mut a.panel_opacity,
                        OPACITY_MIN..=OPACITY_MAX,
                        " %",
                        custom,
                    ),
                ];
                for (title, hint, value, range, suffix, enabled) in rows {
                    let r = slider_row(ui, title, hint, value, range, suffix, enabled);
                    changed |= r.changed();
                    save |= r.drag_stopped() || (r.changed() && !r.dragged());
                }
                if !custom {
                    ui.label(
                        RichText::new(crate::core::i18n::t(
                            "Ползунки работают, когда выбран градиент или своя картинка",
                            "The sliders work when the gradient or your own image is selected",
                        ))
                        .color(theme::TEXT_FAINT)
                        .size(theme::FONT_SMALL),
                    );
                }
            });
        }
    }
    if changed {
        app.config.settings.appearance = a;
    }
    if save {
        app.save_config();
    }
}

/// Preset cards; returns true when the selection changed.
fn presets(app: &mut App, ui: &mut Ui, a: &mut Appearance) -> bool {
    let emerald = app
        .background
        .emerald_thumb
        .get_or_insert_with(|| {
            let img = crate::core::background::emerald_gradient(192, 108);
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [img.width as usize, img.height as usize],
                &img.pixels,
            );
            ui.ctx()
                .load_texture("emerald-thumb", image, egui::TextureOptions::LINEAR)
        })
        .id();
    let custom_tex = match (
        &a.background,
        &app.background.shown,
        &app.background.frames.first().map(|(t, _)| t.clone()),
    ) {
        (Background::Image { file }, Some((Background::Image { file: shown }, _)), Some(t))
            if file == shown =>
        {
            Some(t.id())
        }
        _ => None,
    };

    let gap = theme::SPACE;
    let width = ((ui.available_width() - gap * 2.0) / 3.0).max(theme::PRESET_MIN_WIDTH);
    let mut picked = None;
    let mut pick_file = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        let em = preset_card(
            ui,
            width,
            crate::core::i18n::t("Изумрудный градиент", "Emerald gradient"),
            crate::core::i18n::t("По умолчанию", "Default"),
            a.background == Background::Emerald,
            |p, r| {
                p.image(
                    emerald,
                    r,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            },
        );
        if em.clicked() {
            picked = Some(Background::Emerald);
        }
        let plain = preset_card(
            ui,
            width,
            crate::core::i18n::t("Тёмный", "Dark"),
            crate::core::i18n::t("Без фона", "No background"),
            a.background == Background::Plain,
            |p, r| {
                p.rect_filled(r, 0.0, theme::BG);
            },
        );
        if plain.clicked() {
            picked = Some(Background::Plain);
        }
        let is_image = matches!(a.background, Background::Image { .. });
        let tag = if a.custom_image.is_some() {
            "PNG / JPG / GIF"
        } else {
            crate::core::i18n::t("Загрузить", "Upload")
        };
        let own = preset_card(
            ui,
            width,
            crate::core::i18n::t("Своя картинка", "Your own image"),
            tag,
            is_image,
            |p, r| {
                p.rect_filled(r, 0.0, theme::INPUT_BG);
                match custom_tex {
                    Some(tex) => {
                        p.image(tex, r, cover_uv_for(r), Color32::WHITE);
                    }
                    None => {
                        let icon = egui::Rect::from_center_size(
                            r.center(),
                            egui::Vec2::splat(theme::ICON_GLYPH * 1.6),
                        );
                        widgets::paint_icon(p, icon, widgets::Icon::Image, theme::TEXT_FAINT);
                    }
                }
            },
        );
        if own.clicked() {
            match &a.custom_image {
                Some(file) => picked = Some(Background::Image { file: file.clone() }),
                None => pick_file = true,
            }
        }
    });
    if pick_file {
        app.send(Command::PickBackground { keep: None });
    }
    match picked {
        Some(bg) if bg != a.background => {
            a.background = bg;
            true
        }
        _ => false,
    }
}

/// UVs for a thumbnail: crop the 16:10-ish texture to the card's aspect.
fn cover_uv_for(r: egui::Rect) -> egui::Rect {
    cover_uv(egui::vec2(16.0, 10.0), r.size())
}

fn preset_card(
    ui: &mut Ui,
    width: f32,
    title: &str,
    tag: &str,
    selected: bool,
    paint: impl FnOnce(&egui::Painter, egui::Rect),
) -> egui::Response {
    let size = egui::vec2(width, theme::PRESET_THUMB + theme::PRESET_LABEL);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let radius = egui::CornerRadius::same(theme::RADIUS);
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, radius, theme::CARD);
    let thumb = egui::Rect::from_min_size(rect.min, egui::vec2(width, theme::PRESET_THUMB));
    paint(&painter, thumb);
    // Tag chip in the top-right corner.
    let galley =
        painter.layout_no_wrap(tag.to_string(), theme::body(theme::FONT_TINY), theme::TEXT);
    let chip = egui::Rect::from_min_size(
        egui::pos2(
            thumb.right() - galley.size().x - theme::SPACE_SM * 2.0,
            thumb.top() + theme::SPACE_SM,
        ),
        galley.size() + egui::vec2(theme::SPACE_SM, theme::SPACE_XS),
    );
    painter.rect_filled(
        chip,
        egui::CornerRadius::same(theme::RADIUS_SM),
        theme::CHIP_BG,
    );
    painter.galley(
        chip.min + egui::vec2(theme::SPACE_SM, theme::SPACE_XS) / 2.0,
        galley,
        theme::TEXT,
    );
    painter.text(
        egui::pos2(
            rect.left() + theme::SPACE,
            thumb.bottom() + theme::PRESET_LABEL / 2.0,
        ),
        egui::Align2::LEFT_CENTER,
        title,
        theme::heading(theme::FONT_ROW),
        theme::TEXT,
    );
    let stroke = if selected {
        Stroke::new(theme::STROKE_THICK, theme::ACCENT)
    } else if response.hovered() {
        Stroke::new(theme::STROKE, theme::BORDER_STRONG)
    } else {
        Stroke::new(theme::STROKE, theme::BORDER)
    };
    ui.painter()
        .rect_stroke(rect, radius, stroke, egui::StrokeKind::Inside);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn slider_row(
    ui: &mut Ui,
    title: &str,
    hint: &str,
    value: &mut u8,
    range: std::ops::RangeInclusive<u8>,
    suffix: &str,
    enabled: bool,
) -> egui::Response {
    let mut response = None;
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(theme::SLIDER_LABEL_WIDTH, theme::ROW_HEIGHT),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_min_width(theme::SLIDER_LABEL_WIDTH);
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(
                    RichText::new(title)
                        .font(theme::heading(theme::FONT_ROW))
                        .color(theme::TEXT),
                );
                ui.label(
                    RichText::new(hint)
                        .color(theme::TEXT_DIM)
                        .size(theme::FONT_SMALL),
                );
            },
        );
        let value_text = format!("{value}{suffix}");
        let slider_width = ui.available_width() - theme::SLIDER_VALUE_WIDTH - theme::SPACE;
        ui.spacing_mut().slider_width = slider_width.max(theme::SPACE_XL);
        let r = ui.add_enabled(enabled, egui::Slider::new(value, range).show_value(false));
        widgets::right_row(ui, |ui| {
            ui.label(RichText::new(value_text).color(theme::TEXT));
        });
        response = Some(r);
    });
    ui.add_space(theme::SPACE_XS);
    response.unwrap_or_else(|| ui.label(""))
}

#[cfg(test)]
mod tests {
    use super::cover_uv;
    use eframe::egui::vec2;

    #[test]
    fn cover_crops_the_longer_side() {
        // Wide image in a square window: crop left and right.
        let uv = cover_uv(vec2(200.0, 100.0), vec2(100.0, 100.0));
        assert!((uv.width() - 0.5).abs() < 1e-6 && (uv.height() - 1.0).abs() < 1e-6);
        // Tall image in a wide window: crop top and bottom.
        let uv = cover_uv(vec2(100.0, 200.0), vec2(200.0, 100.0));
        assert!((uv.width() - 1.0).abs() < 1e-6 && (uv.height() - 0.25).abs() < 1e-6);
    }
}
