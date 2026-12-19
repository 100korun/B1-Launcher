//! Reusable widgets: badges, big buttons, cards, toasts, the app icon.

use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, IconData, Margin, Response, RichText, Sense, Stroke, Ui,
};

use super::theme;

/// Small rounded label with colored text. Painted at a fixed height and
/// centred on the row, so it lines up with neighbouring text of any size.
pub fn badge(ui: &mut Ui, text: impl Into<String>, color: Color32) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.into(), theme::body(theme::FONT_SMALL), color);
    let size = egui::vec2(
        galley.size().x + f32::from(theme::BADGE_MARGIN_X) * 2.0,
        theme::BADGE_HEIGHT,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), theme::BADGE_BG);
        ui.painter()
            .galley(rect.center() - galley.size() / 2.0, galley, color);
    }
    response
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

/// The "Играть" button. Draws itself so hover/press states use theme colors.
pub fn big_button(
    ui: &mut Ui,
    icon: Option<Icon>,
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
            .rect_filled(rect, CornerRadius::same(theme::RADIUS), fill);
        let galley = ui.painter().layout_no_wrap(
            text.to_string(),
            theme::heading(theme::FONT_PLAY),
            text_color,
        );
        let icon_w = if icon.is_some() {
            theme::ICON_GLYPH * 0.75 + theme::SPACE_SM
        } else {
            0.0
        };
        let left = rect.center().x - (galley.size().x + icon_w) / 2.0;
        if let Some(icon) = icon {
            let size = theme::ICON_GLYPH * 0.75;
            let r = egui::Rect::from_min_size(
                egui::pos2(left, rect.center().y - size / 2.0),
                egui::Vec2::splat(size),
            );
            paint_icon(ui.painter(), r, icon, text_color);
        }
        ui.painter().galley(
            egui::pos2(left + icon_w, rect.center().y - galley.size().y / 2.0),
            galley,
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

/// Line icons drawn with the painter, so no icon font is needed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Gear,
    Folder,
    Plus,
    Import,
    Upload,
    UpDown,
    Image,
    Play,
    Check,
}

/// Draws `icon` inside the square `rect`.
pub fn paint_icon(painter: &egui::Painter, rect: egui::Rect, icon: Icon, color: Color32) {
    let p = |x: f32, y: f32| rect.min + egui::vec2(x, y) * rect.size();
    let stroke = Stroke::new(theme::ICON_STROKE, color);
    let line = |pts: &[(f32, f32)]| {
        let points = pts.iter().map(|&(x, y)| p(x, y)).collect();
        painter.add(egui::Shape::line(points, stroke));
    };
    match icon {
        Icon::Gear => {
            let c = rect.center();
            let r = rect.height() * 0.36;
            let teeth = Stroke::new(r * 0.38, color);
            for i in 0..8 {
                let angle = i as f32 * std::f32::consts::TAU / 8.0;
                let dir = egui::vec2(angle.cos(), angle.sin());
                painter.line_segment([c + dir * r * 0.7, c + dir * r * 1.2], teeth);
            }
            painter.circle_stroke(c, r * 0.72, Stroke::new(r * 0.4, color));
        }
        Icon::Folder => {
            let pts = [
                (0.1, 0.22),
                (0.4, 0.22),
                (0.5, 0.33),
                (0.9, 0.33),
                (0.9, 0.8),
                (0.1, 0.8),
            ];
            let points = pts.iter().map(|&(x, y)| p(x, y)).collect();
            painter.add(egui::Shape::closed_line(points, stroke));
        }
        Icon::Plus => {
            line(&[(0.5, 0.18), (0.5, 0.82)]);
            line(&[(0.18, 0.5), (0.82, 0.5)]);
        }
        Icon::Import => {
            line(&[(0.5, 0.12), (0.5, 0.64)]);
            line(&[(0.28, 0.43), (0.5, 0.65), (0.72, 0.43)]);
            line(&[(0.18, 0.86), (0.82, 0.86)]);
        }
        Icon::Upload => {
            line(&[(0.5, 0.2), (0.5, 0.72)]);
            line(&[(0.28, 0.42), (0.5, 0.2), (0.72, 0.42)]);
            line(&[(0.18, 0.86), (0.82, 0.86)]);
        }
        Icon::UpDown => {
            line(&[(0.3, 0.4), (0.5, 0.2), (0.7, 0.4)]);
            line(&[(0.3, 0.6), (0.5, 0.8), (0.7, 0.6)]);
        }
        Icon::Image => {
            let frame = egui::Rect::from_min_max(p(0.1, 0.18), p(0.9, 0.82));
            painter.rect_stroke(
                frame,
                CornerRadius::same(theme::RADIUS_SM / 2),
                stroke,
                egui::StrokeKind::Middle,
            );
            line(&[
                (0.16, 0.74),
                (0.4, 0.5),
                (0.58, 0.66),
                (0.68, 0.57),
                (0.86, 0.74),
            ]);
            painter.circle_filled(p(0.66, 0.36), rect.width() * 0.06, color);
        }
        Icon::Check => {
            line(&[(0.2, 0.52), (0.42, 0.74), (0.82, 0.28)]);
        }
        Icon::Play => {
            let points = vec![p(0.28, 0.18), p(0.82, 0.5), p(0.28, 0.82)];
            painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
        }
    }
}

/// Square framed button with an icon (folder, settings…).
pub fn icon_button(ui: &mut Ui, icon: Icon) -> Response {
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
        let icon_rect =
            egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(theme::ICON_GLYPH));
        paint_icon(ui.painter(), icon_rect, icon, color);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Small frameless icon button (sidebar header, account bar).
pub fn ghost_icon_button(ui: &mut Ui, icon: Icon) -> Response {
    let size = egui::Vec2::splat(theme::ICON_GHOST);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(theme::RADIUS_SM),
                theme::HOVER_OVERLAY,
            );
        }
        let color = if response.hovered() {
            theme::TEXT
        } else {
            theme::TEXT_DIM
        };
        let icon_rect =
            egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(theme::ICON_GLYPH));
        paint_icon(ui.painter(), icon_rect, icon, color);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Button with a leading icon and a label.
pub fn icon_text_button(
    ui: &mut Ui,
    icon: Icon,
    text: &str,
    fill: Color32,
    text_color: Color32,
    stroke: Stroke,
    height: f32,
) -> Response {
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        theme::body(theme::FONT_BUTTON),
        text_color,
    );
    let pad = theme::SPACE;
    let gap = theme::SPACE_SM - 2.0;
    let width = pad * 2.0 + theme::ICON_GLYPH + gap + galley.size().x;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if response.is_pointer_button_down_on() {
            darken(fill)
        } else if response.hovered() {
            lighten(fill)
        } else {
            fill
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(theme::RADIUS),
            fill,
            stroke,
            egui::StrokeKind::Inside,
        );
        let icon_rect = egui::Rect::from_min_size(
            egui::pos2(rect.left() + pad, rect.center().y - theme::ICON_GLYPH / 2.0),
            egui::Vec2::splat(theme::ICON_GLYPH),
        );
        let icon_size = if icon == Icon::Play { 0.75 } else { 1.0 };
        paint_icon(
            ui.painter(),
            egui::Rect::from_center_size(icon_rect.center(), icon_rect.size() * icon_size),
            icon,
            text_color,
        );
        let text_pos = egui::pos2(
            icon_rect.right() + gap,
            rect.center().y - galley.size().y / 2.0,
        );
        ui.painter().galley(text_pos, galley, text_color);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The settings gear button.
pub fn gear_button(ui: &mut Ui) -> Response {
    ghost_icon_button(ui, Icon::Gear)
}

/// The launcher logo from the embedded PNG.
pub fn logo(ui: &mut Ui, size: f32) -> Response {
    ui.add(
        egui::Image::from_bytes(
            "bytes://b1-logo-48.png",
            include_bytes!("../../assets/logo-48.png").as_slice(),
        )
        .fit_to_exact_size(egui::Vec2::splat(size)),
    )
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
        // Locked switches keep their on/off colours, just dimmed, so the
        // state stays readable.
        let fill = lerp_color(theme::BORDER_STRONG, theme::ACCENT, t);
        let knob = theme::TEXT;
        let (fill, knob) = if enabled {
            (fill, knob)
        } else {
            (
                darken_by(fill, theme::LOCKED_DIM),
                darken_by(knob, theme::LOCKED_DIM),
            )
        };
        let r = rect.height() / 2.0;
        ui.painter()
            .rect_filled(rect, CornerRadius::same(r as u8), fill);
        let x = egui::lerp((rect.left() + r)..=(rect.right() - r), t);
        ui.painter().circle_filled(
            egui::pos2(x, rect.center().y),
            r - theme::TOGGLE_INSET,
            knob,
        );
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Scales the colour's brightness by `factor` (0..1), keeping it opaque.
fn darken_by(c: Color32, factor: f32) -> Color32 {
    let s = |x: u8| (f32::from(x) * factor).round() as u8;
    Color32::from_rgb(s(c.r()), s(c.g()), s(c.b()))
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
            clicked = button(ui, crate::core::i18n::t("Повторить", "Retry")).clicked();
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
        1_000..=999_999 => crate::tr!("{:.1} тыс.", "{:.1}K", n as f64 / 1_000.0)
            .replace('.', crate::core::i18n::t(",", ".")),
        _ => crate::tr!("{:.1} млн", "{:.1}M", n as f64 / 1_000_000.0)
            .replace('.', crate::core::i18n::t(",", ".")),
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
    /// Stays until clicked.
    sticky: bool,
    /// Set on first display so toasts created in the background age correctly.
    shown_at: Option<f64>,
}

#[derive(Default)]
pub struct Toasts {
    items: Vec<Toast>,
}

impl Toasts {
    pub fn push(&mut self, kind: ToastKind, text: impl Into<String>) {
        self.add(kind, text.into(), false);
    }

    fn add(&mut self, kind: ToastKind, text: String, sticky: bool) {
        // Avoid stacking identical messages.
        if self.items.iter().any(|t| t.text == text) {
            return;
        }
        self.items.push(Toast {
            text,
            kind,
            sticky,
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

    /// An error that stays until clicked: for long operations the user is
    /// likely not watching.
    pub fn sticky_error(&mut self, text: impl Into<String>) {
        self.add(ToastKind::Error, text.into(), true);
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        self.items.retain(|t| {
            let ttl = if t.kind == ToastKind::Error {
                10.0
            } else {
                5.0
            };
            t.sticky || t.shown_at.is_none_or(|s| now - s < ttl)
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
                        .on_hover_text(crate::core::i18n::t(
                            "Нажмите, чтобы закрыть",
                            "Click to close",
                        ));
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

/// The window icon: the launcher logo embedded into the binary. Returns
/// `None` only if the embedded PNG cannot be decoded (it is checked by a test).
pub fn app_icon() -> Option<Arc<IconData>> {
    const PNG: &[u8] = include_bytes!("../../assets/icon-256.png");
    let img = image::load_from_memory_with_format(PNG, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (width, height) = img.dimensions();
    Some(Arc::new(IconData {
        rgba: img.into_raw(),
        width,
        height,
    }))
}

/// Underlined tab bar with hover feedback. `rule_overhang` extends the rule
/// under the tabs past the ui edges (to reach panel borders).
pub fn tab_bar<T: Copy + PartialEq>(
    ui: &mut Ui,
    items: &[(T, &str, Option<usize>)],
    current: &mut T,
    rule_overhang: f32,
) {
    let mut underline = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::SPACE_LG;
        for &(tab, label, count) in items {
            let selected = *current == tab;
            let font = if selected {
                theme::heading(theme::FONT_BODY)
            } else {
                theme::body(theme::FONT_BODY)
            };
            let galley = ui
                .painter()
                .layout_no_wrap(label.to_string(), font, theme::TEXT);
            let badge_w = count.map_or(0.0, |n| {
                theme::SPACE_XS * 2.0 + theme::BADGE_MIN_WIDTH.max(n.to_string().len() as f32 * 7.0)
            });
            let size = egui::vec2(galley.size().x + badge_w, theme::TAB_HEIGHT);
            let (rect, response) = ui.allocate_exact_size(size, Sense::click());
            let color = if selected || response.hovered() {
                theme::TEXT
            } else {
                theme::TEXT_DIM
            };
            let text_pos = egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
            ui.painter().galley(text_pos, galley.clone(), color);
            if let Some(n) = count {
                let pill = egui::Rect::from_min_size(
                    egui::pos2(
                        rect.left() + galley.size().x + theme::SPACE_XS + 2.0,
                        rect.center().y - 9.0,
                    ),
                    egui::vec2(badge_w - theme::SPACE_XS - 2.0, 18.0),
                );
                ui.painter().rect_filled(
                    pill,
                    CornerRadius::same(theme::RADIUS_LG),
                    theme::ACCENT_DIM,
                );
                ui.painter().text(
                    pill.center(),
                    Align2::CENTER_CENTER,
                    n.to_string(),
                    theme::body(theme::FONT_SMALL),
                    theme::ACCENT,
                );
            }
            if selected {
                underline = Some(rect.x_range());
            } else if response.hovered() {
                let y = ui.max_rect().top() + theme::TAB_HEIGHT + theme::SPACE_XS;
                ui.painter().hline(
                    rect.x_range(),
                    y - theme::STROKE_THICK / 2.0,
                    Stroke::new(theme::STROKE_THICK, theme::BORDER_STRONG),
                );
            }
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                *current = tab;
            }
        }
    });
    let y = ui.cursor().top() + theme::SPACE_XS;
    let rect = ui.max_rect();
    ui.painter().hline(
        (rect.left() - rule_overhang)..=(rect.right() + rule_overhang),
        y,
        Stroke::new(theme::STROKE, theme::BORDER),
    );
    if let Some(x) = underline {
        ui.painter().hline(
            x,
            y - theme::STROKE_THICK / 2.0,
            Stroke::new(theme::STROKE_THICK, theme::ACCENT),
        );
    }
    ui.add_space(theme::SPACE_XS + theme::STROKE);
}

/// Non-clickable "done" state shaped like a button: check mark and label.
pub fn done_pill(ui: &mut Ui, text: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        theme::body(theme::FONT_BUTTON),
        theme::ACCENT,
    );
    let gap = theme::SPACE_XS + 2.0;
    let size = egui::vec2(
        galley.size().x + theme::ICON_GLYPH + gap + theme::SPACE * 2.0,
        theme::BUTTON_HEIGHT,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect(
            rect,
            CornerRadius::same(theme::RADIUS),
            theme::ACCENT_DIM,
            Stroke::NONE,
            egui::StrokeKind::Inside,
        );
        let icon = egui::Rect::from_min_size(
            egui::pos2(
                rect.left() + theme::SPACE,
                rect.center().y - theme::ICON_GLYPH / 2.0,
            ),
            egui::Vec2::splat(theme::ICON_GLYPH),
        );
        paint_icon(ui.painter(), icon, Icon::Check, theme::ACCENT);
        ui.painter().galley(
            egui::pos2(icon.right() + gap, rect.center().y - galley.size().y / 2.0),
            galley,
            theme::ACCENT,
        );
    }
    response
}

/// Red text button for destructive row actions; fills on hover.
pub fn danger_ghost_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        theme::body(theme::FONT_BUTTON),
        theme::DANGER,
    );
    let size = egui::vec2(
        galley.size().x + theme::SPACE * 2.0,
        theme::BUTTON_HEIGHT - 4.0,
    );
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    if ui.is_rect_visible(rect) {
        let hovered = enabled && response.hovered();
        if hovered {
            ui.painter().rect(
                rect,
                CornerRadius::same(theme::RADIUS),
                theme::DANGER_DIM,
                Stroke::new(theme::STROKE, theme::DANGER),
                egui::StrokeKind::Inside,
            );
        }
        let color = if enabled {
            theme::DANGER
        } else {
            theme::TEXT_FAINT
        };
        ui.painter()
            .galley(rect.center() - galley.size() / 2.0, galley, color);
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Square tile with the first letter of a name (account avatar).
pub fn avatar(ui: &mut Ui, name: Option<&str>, size: f32) {
    let (tile, _) = ui.allocate_exact_size(egui::Vec2::splat(size), Sense::hover());
    ui.painter()
        .rect_filled(tile, CornerRadius::same(theme::RADIUS), theme::AVATAR_BG);
    let letter = name
        .and_then(|n| n.chars().next())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".into());
    ui.painter().text(
        tile.center(),
        Align2::CENTER_CENTER,
        letter,
        theme::heading(size * 0.45),
        theme::ACCENT,
    );
}

/// One row of a custom popup menu: optional leading widget, label, optional
/// trailing check mark. Highlights on hover; returns the click response.
pub fn menu_row(
    ui: &mut Ui,
    leading: impl FnOnce(&mut Ui),
    label: &str,
    checked: bool,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(theme::MENU_WIDTH, theme::MENU_ROW_HEIGHT),
        Sense::click(),
    );
    if response.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(theme::RADIUS),
            theme::HOVER_OVERLAY,
        );
    }
    let inner = rect.shrink2(egui::vec2(theme::SPACE_SM, 0.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = theme::SPACE_SM;
    leading(&mut child);
    child.add(
        egui::Label::new(RichText::new(label).color(theme::TEXT))
            .truncate()
            .selectable(false),
    );
    if checked {
        let icon = egui::Rect::from_center_size(
            egui::pos2(inner.right() - theme::ICON_GLYPH / 2.0, rect.center().y),
            egui::Vec2::splat(theme::ICON_GLYPH),
        );
        paint_icon(ui.painter(), icon, Icon::Check, theme::ACCENT);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Single-line text cut with "…" to fit `max_width`.
pub fn elided_galley(
    ui: &Ui,
    text: &str,
    font: egui::FontId,
    color: Color32,
    max_width: f32,
) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_width);
    ui.fonts_mut(|f| f.layout_job(job))
}

/// "сегодня, 21:40", "вчера, 21:40" or "12.12.2026" in local time.
pub fn format_when(unix: u64) -> String {
    let offset = time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    let Ok(at) = time::OffsetDateTime::from_unix_timestamp(unix as i64) else {
        return String::new();
    };
    let at = at.to_offset(offset);
    let today = time::OffsetDateTime::now_utc().to_offset(offset).date();
    let clock = format!("{:02}:{:02}", at.hour(), at.minute());
    if at.date() == today {
        crate::tr!("сегодня, {clock}", "today, {clock}")
    } else if today.previous_day() == Some(at.date()) {
        crate::tr!("вчера, {clock}", "yesterday, {clock}")
    } else {
        format!("{:02}.{:02}.{}", at.day(), u8::from(at.month()), at.year())
    }
}

/// Size in megabytes for the UI, e.g. "412,5 МБ".
pub fn format_megabytes(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 {
        crate::tr!("{:.1} ГБ", "{:.1} GB", mb / 1024.0).replace('.', crate::core::i18n::t(",", "."))
    } else {
        crate::tr!("{mb:.1} МБ", "{mb:.1} MB").replace('.', crate::core::i18n::t(",", "."))
    }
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

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_icon_decodes() {
        let icon = super::app_icon().expect("icon must decode");
        assert_eq!((icon.width, icon.height), (256, 256));
    }
}
