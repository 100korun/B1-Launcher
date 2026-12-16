//! Reusable widgets: badges, big buttons, cards, toasts, the app icon.

use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, IconData, Margin, Response, RichText, Sense, Stroke, Ui,
};

use super::theme;

/// Small rounded label with colored text.
pub fn badge(ui: &mut Ui, text: impl Into<String>, color: Color32) -> Response {
    egui::Frame::new()
        .fill(theme::BADGE_BG)
        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
        .inner_margin(Margin::symmetric(
            theme::BADGE_MARGIN_X,
            theme::BADGE_MARGIN_Y,
        ))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text.into())
                    .color(color)
                    .size(theme::FONT_SMALL),
            )
        })
        .response
}

/// Accent-filled primary button.
pub fn primary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let button = egui::Button::new(RichText::new(text).color(theme::ON_ACCENT).strong())
        .fill(theme::ACCENT)
        .stroke(Stroke::NONE)
        .min_size(egui::vec2(0.0, theme::BUTTON_HEIGHT));
    ui.add_enabled(enabled, button)
}

/// Plain secondary button with the standard height.
pub fn button(ui: &mut Ui, text: &str) -> Response {
    ui.add(egui::Button::new(text).min_size(egui::vec2(0.0, theme::BUTTON_HEIGHT)))
}

/// Red button for destructive actions.
pub fn danger_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text).color(theme::DANGER))
            .fill(theme::DANGER_DIM)
            .stroke(Stroke::new(theme::STROKE, theme::DANGER))
            .min_size(egui::vec2(0.0, theme::BUTTON_HEIGHT)),
    )
}

/// The big "Играть" button. Draws itself so hover/press states use theme colors.
pub fn big_button(
    ui: &mut Ui,
    text: &str,
    fill: Color32,
    text_color: Color32,
    enabled: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(theme::PLAY_BUTTON_SIZE, sense);
    if ui.is_rect_visible(rect) {
        let fill = if !enabled {
            theme::BORDER
        } else if response.is_pointer_button_down_on() {
            darken(fill)
        } else if response.hovered() {
            lighten(fill)
        } else {
            fill
        };
        let text_color = if enabled {
            text_color
        } else {
            theme::TEXT_FAINT
        };
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_LG), fill);
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            text,
            theme::heading(theme::FONT_PLAY),
            text_color,
        );
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

fn lighten(c: Color32) -> Color32 {
    if c == theme::ACCENT {
        return theme::ACCENT_HOVER;
    }
    c.gamma_multiply(theme::HOVER_GAIN)
}

fn darken(c: Color32) -> Color32 {
    if c == theme::ACCENT {
        return theme::ACCENT_PRESSED;
    }
    c.gamma_multiply(theme::PRESS_GAIN)
}

/// Square button with a painted gear icon.
pub fn gear_button(ui: &mut Ui) -> Response {
    let size = egui::vec2(theme::ICON_BUTTON, theme::ICON_BUTTON);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        ui.painter().rect(
            rect,
            CornerRadius::same(theme::RADIUS),
            visuals.bg_fill,
            visuals.bg_stroke,
            egui::StrokeKind::Inside,
        );
        let color = if response.hovered() {
            theme::TEXT
        } else {
            theme::TEXT_DIM
        };
        let c = rect.center();
        let r = rect.height() * 0.28;
        let stroke = Stroke::new(r * 0.38, color);
        for i in 0..8 {
            let angle = i as f32 * std::f32::consts::TAU / 8.0;
            let dir = egui::vec2(angle.cos(), angle.sin());
            ui.painter()
                .line_segment([c + dir * r * 0.7, c + dir * r * 1.25], stroke);
        }
        ui.painter()
            .circle_stroke(c, r * 0.72, Stroke::new(r * 0.45, color));
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Project icon loaded by URL, or a letter placeholder.
pub fn mod_icon(ui: &mut Ui, url: Option<&str>, title: &str, size: f32) {
    let radius = CornerRadius::same(theme::RADIUS);
    match url.filter(|u| u.starts_with("https://")) {
        Some(url) => {
            ui.add(
                egui::Image::new(url)
                    .fit_to_exact_size(egui::vec2(size, size))
                    .corner_radius(radius)
                    .show_loading_spinner(true),
            );
        }
        None => {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), Sense::hover());
            ui.painter().rect_filled(rect, radius, theme::BADGE_BG);
            let letter: String = title
                .chars()
                .next()
                .map(|c| c.to_uppercase().collect())
                .unwrap_or_default();
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                letter,
                theme::heading(size * 0.45),
                theme::TEXT_DIM,
            );
        }
    }
}

/// iOS-style on/off switch.
pub fn toggle(ui: &mut Ui, on: &mut bool, enabled: bool) -> Response {
    let height = ui.spacing().interact_size.y;
    let size = egui::vec2(height * 1.8, height);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut response) = ui.allocate_exact_size(size, sense);
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_responsive(response.id, *on);
        let off_color = theme::BORDER_STRONG;
        let fill = if enabled {
            lerp_color(off_color, theme::ACCENT, t)
        } else {
            theme::BORDER
        };
        let r = rect.height() / 2.0;
        ui.painter()
            .rect_filled(rect, CornerRadius::same(r as u8), fill);
        let x = egui::lerp((rect.left() + r)..=(rect.right() - r), t);
        ui.painter().circle_filled(
            egui::pos2(x, rect.center().y),
            r - theme::TOGGLE_INSET,
            theme::TEXT,
        );
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// Text limited to `rows` lines with an ellipsis.
pub fn clamped_text(ui: &mut Ui, text: &str, rows: usize, size: f32, color: Color32) {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_string(),
        egui::TextFormat {
            font_id: theme::body(size),
            color,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: ui.available_width(),
        max_rows: rows,
        break_anywhere: false,
        overflow_character: Some('…'),
    };
    ui.label(job);
}

/// Section caption in small caps style.
pub fn caption(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text.to_uppercase())
            .size(theme::FONT_SMALL)
            .color(theme::TEXT_FAINT)
            .strong(),
    );
}

/// Inline error block with an optional retry button. Returns `true` on retry.
pub fn error_block(ui: &mut Ui, message: &str, retry: bool) -> bool {
    let mut clicked = false;
    theme::error_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(message).color(theme::TEXT));
        });
        if retry {
            ui.add_space(theme::SPACE_XS);
            clicked = button(ui, "Повторить").clicked();
        }
    });
    clicked
}

/// Centered placeholder text for empty states.
pub fn empty_state(ui: &mut Ui, title: &str, subtitle: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(theme::SPACE_XL * 2.0);
        ui.label(
            RichText::new(title)
                .font(theme::heading(theme::FONT_HEADING))
                .color(theme::TEXT_DIM),
        );
        ui.add_space(theme::SPACE_XS);
        ui.label(RichText::new(subtitle).color(theme::TEXT_FAINT));
    });
}

/// Human-friendly number: 1234567 -> "1,2 млн".
pub fn format_count(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1} тыс.", n as f64 / 1_000.0).replace('.', ","),
        _ => format!("{:.1} млн", n as f64 / 1_000_000.0).replace('.', ","),
    }
}

// ---- Toasts -----------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

struct Toast {
    text: String,
    kind: ToastKind,
    /// Set on first display so toasts created in the background age correctly.
    shown_at: Option<f64>,
}

#[derive(Default)]
pub struct Toasts {
    items: Vec<Toast>,
}

impl Toasts {
    pub fn push(&mut self, kind: ToastKind, text: impl Into<String>) {
        let text = text.into();
        // Avoid stacking identical messages.
        if self.items.iter().any(|t| t.text == text) {
            return;
        }
        self.items.push(Toast {
            text,
            kind,
            shown_at: None,
        });
        if self.items.len() > 6 {
            self.items.remove(0);
        }
    }

    pub fn info(&mut self, text: impl Into<String>) {
        self.push(ToastKind::Info, text);
    }

    pub fn success(&mut self, text: impl Into<String>) {
        self.push(ToastKind::Success, text);
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.push(ToastKind::Error, text);
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        self.items.retain(|t| {
            let ttl = if t.kind == ToastKind::Error {
                10.0
            } else {
                5.0
            };
            t.shown_at.is_none_or(|s| now - s < ttl)
        });
        if self.items.is_empty() {
            return;
        }
        let mut dismissed = None;
        egui::Area::new(egui::Id::unique("toasts"))
            .anchor(Align2::RIGHT_BOTTOM, [-theme::SPACE_LG, -theme::SPACE_LG])
            .order(egui::Order::Foreground)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_width(theme::TOAST_WIDTH);
                for (i, toast) in self.items.iter_mut().enumerate() {
                    toast.shown_at.get_or_insert(now);
                    let accent = match toast.kind {
                        ToastKind::Info => theme::INFO,
                        ToastKind::Success => theme::ACCENT,
                        ToastKind::Error => theme::DANGER,
                    };
                    let resp = egui::Frame::new()
                        .fill(theme::PANEL)
                        .stroke(Stroke::new(theme::STROKE, accent))
                        .corner_radius(CornerRadius::same(theme::RADIUS))
                        .inner_margin(Margin::same(theme::CARD_MARGIN))
                        .show(ui, |ui| {
                            ui.set_width(theme::TOAST_WIDTH - 2.0 * f32::from(theme::CARD_MARGIN));
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(&toast.text).color(theme::TEXT));
                            });
                        })
                        .response
                        .interact(Sense::click())
                        .on_hover_text("Нажмите, чтобы закрыть");
                    if resp.clicked() {
                        dismissed = Some(i);
                    }
                }
            });
        if let Some(i) = dismissed {
            self.items.remove(i);
        }
        // Keep ticking so expired toasts disappear without user input.
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
    }
}

// ---- App icon ---------------------------------------------------------------

/// Generates the window icon: a green rounded tile with a pixel "B1".
pub fn app_icon() -> Arc<IconData> {
    const SIZE: usize = 64;
    // 5x7 pixel glyphs.
    const B: [&str; 7] = [
        "1111.", "1...1", "1...1", "1111.", "1...1", "1...1", "1111.",
    ];
    const ONE: [&str; 7] = [
        "..1..", ".11..", "..1..", "..1..", "..1..", "..1..", ".111.",
    ];
    let [ar, ag, ab, _] = theme::ACCENT.to_array();
    let [dr, dg, db, _] = theme::ON_ACCENT.to_array();

    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    let radius = 12.0f32;
    for y in 0..SIZE {
        for x in 0..SIZE {
            // Rounded-square mask.
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let cx = fx.clamp(radius, SIZE as f32 - radius);
            let cy = fy.clamp(radius, SIZE as f32 - radius);
            let inside = (fx - cx).powi(2) + (fy - cy).powi(2) <= radius * radius;
            if !inside {
                continue;
            }
            let i = (y * SIZE + x) * 4;
            rgba[i..i + 4].copy_from_slice(&[ar, ag, ab, 255]);
        }
    }
    let scale = 4;
    let glyph_w = 5 * scale;
    let gap = scale;
    let total_w = glyph_w * 2 + gap;
    let x0 = (SIZE - total_w) / 2;
    let y0 = (SIZE - 7 * scale) / 2;
    for (gi, glyph) in [B, ONE].iter().enumerate() {
        let gx = x0 + gi * (glyph_w + gap);
        for (row, line) in glyph.iter().enumerate() {
            for (col, ch) in line.chars().enumerate() {
                if ch != '1' {
                    continue;
                }
                for dy in 0..scale {
                    for dx in 0..scale {
                        let x = gx + col * scale + dx;
                        let y = y0 + row * scale + dy;
                        let i = (y * SIZE + x) * 4;
                        rgba[i..i + 4].copy_from_slice(&[dr, dg, db, 255]);
                    }
                }
            }
        }
    }
    Arc::new(IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    })
}

/// A row exactly one button high whose contents are aligned to the right edge.
/// Unlike a bare `right_to_left` layout it does not swallow the remaining
/// height of auto-sized containers such as modals.
pub fn right_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), theme::BUTTON_HEIGHT),
        egui::Layout::right_to_left(egui::Align::Center),
        add,
    )
    .inner
}
