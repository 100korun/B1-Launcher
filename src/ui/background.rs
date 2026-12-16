//! Custom window background: texture cache, painting and settings rows.

use eframe::egui::{self, Color32, RichText, Ui};

use super::dialogs::Dialog;
use super::theme;
use crate::app::App;
use crate::core::background::{
    Appearance, BLUR_MAX, Background, DIM_MAX, OPACITY_MAX, OPACITY_MIN, Rgba,
};
use crate::core::tasks::Command;

type Key = (Background, u8);

#[derive(Default)]
pub struct BackgroundState {
    texture: Option<egui::TextureHandle>,
    /// What `texture` shows (or failed to show).
    shown: Option<Key>,
    /// A render request is in flight; at most one at a time.
    pending: Option<Key>,
}

/// The appearance to draw: the unsaved settings while the settings dialog is
/// open (live preview), otherwise the saved one.
fn current(app: &App) -> Appearance {
    match &app.dialog {
        Some(Dialog::Settings(s) | Dialog::Versions(s)) => s.appearance.clone(),
        _ => app.config.settings.appearance.clone(),
    }
}

/// Paints the background behind the panels and returns the panel opacity.
pub fn paint(app: &mut App, ui: &mut Ui) -> f32 {
    let appearance = current(app);
    if appearance.background == Background::Plain {
        return 1.0;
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
    let painter = ui.painter();
    match &app.background.texture {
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
    f32::from(appearance.panel_opacity) / 100.0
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
    result: Result<Option<Rgba>, String>,
) {
    app.background.pending = None;
    match result {
        Ok(Some(img)) => {
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [img.width as usize, img.height as usize],
                &img.pixels,
            );
            app.background.texture =
                Some(ctx.load_texture("window-background", image, egui::TextureOptions::LINEAR));
        }
        Ok(None) => app.background.texture = None,
        Err(e) => {
            app.background.texture = None;
            app.toasts.error(format!("Не удалось загрузить фон: {e}"));
        }
    }
    // Remember failures too, so a broken file is not retried every frame.
    app.background.shown = Some((background, blur));
}

pub fn on_imported(app: &mut App, result: Result<String, String>) {
    match result {
        Ok(file) => {
            let background = Background::Image { file };
            match app.dialog.as_mut() {
                Some(Dialog::Settings(s)) => s.appearance.background = background,
                _ => {
                    app.config.settings.appearance.background = background;
                    app.save_config();
                }
            }
        }
        Err(e) => app.toasts.error(format!("Не удалось установить фон: {e}")),
    }
}

/// Grid rows for the launcher settings dialog.
pub fn settings_rows(app: &mut App, ui: &mut Ui, appearance: &mut Appearance) {
    ui.label("Фон окна");
    ui.vertical(|ui| {
        let label = |bg: &Background| match bg {
            Background::Plain => "Обычный тёмный",
            Background::Emerald => "Изумрудный градиент",
            Background::Image { .. } => "Своя картинка",
        };
        let mut pick = false;
        egui::ComboBox::from_id_salt("background_kind")
            .selected_text(label(&appearance.background))
            .width(theme::FIELD_WIDTH_WITH_BUTTON)
            .show_ui(ui, |ui| {
                for bg in [Background::Plain, Background::Emerald] {
                    let text = label(&bg);
                    ui.selectable_value(&mut appearance.background, bg, text);
                }
                let is_image = matches!(appearance.background, Background::Image { .. });
                if ui.selectable_label(is_image, "Своя картинка…").clicked() && !is_image
                {
                    pick = true;
                }
            });
        if matches!(appearance.background, Background::Image { .. }) {
            pick |= ui.link("Выбрать другую картинку…").clicked();
        }
        if pick {
            let keep = match &app.config.settings.appearance.background {
                Background::Image { file } => Some(file.clone()),
                _ => None,
            };
            app.send(Command::PickBackground { keep });
        }
        ui.label(
            RichText::new("PNG, JPG или WebP; картинка копируется в папку лаунчера")
                .color(theme::TEXT_FAINT)
                .size(theme::FONT_SMALL),
        );
    });
    ui.end_row();

    if appearance.background == Background::Plain {
        return;
    }
    ui.label("Затемнение");
    ui.add(egui::Slider::new(&mut appearance.dim, 0..=DIM_MAX).suffix(" %"));
    ui.end_row();
    if matches!(appearance.background, Background::Image { .. }) {
        ui.label("Размытие");
        ui.add(egui::Slider::new(&mut appearance.blur, 0..=BLUR_MAX).suffix(" px"));
        ui.end_row();
    }
    ui.label("Непрозрачность панелей");
    ui.add(
        egui::Slider::new(&mut appearance.panel_opacity, OPACITY_MIN..=OPACITY_MAX).suffix(" %"),
    );
    ui.end_row();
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
