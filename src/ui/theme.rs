//! The single source of colors, sizes, spacing and fonts for the UI.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow,
    Stroke, TextStyle, Vec2,
};

// ---- Colors ---------------------------------------------------------------

pub const BG: Color32 = Color32::from_rgb(0x16, 0x18, 0x1D);
pub const SIDEBAR_BG: Color32 = Color32::from_rgb(0x1A, 0x1C, 0x22);
pub const PANEL: Color32 = Color32::from_rgb(0x1E, 0x21, 0x28);
pub const CARD: Color32 = Color32::from_rgb(0x23, 0x26, 0x2E);
pub const CARD_HOVER: Color32 = Color32::from_rgb(0x2A, 0x2E, 0x37);
pub const INPUT_BG: Color32 = Color32::from_rgb(0x12, 0x14, 0x18);
pub const BORDER: Color32 = Color32::from_rgb(0x2E, 0x32, 0x3C);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0x3A, 0x3F, 0x4B);

pub const TEXT: Color32 = Color32::from_rgb(0xE6, 0xE8, 0xEB);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x9B, 0xA1, 0xAB);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x6B, 0x72, 0x80);

pub const ACCENT: Color32 = Color32::from_rgb(0x3F, 0xB9, 0x50);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0x4F, 0xCB, 0x60);
pub const ACCENT_PRESSED: Color32 = Color32::from_rgb(0x2E, 0xA0, 0x43);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(0x1F, 0x3A, 0x26);
/// Text drawn on top of an accent fill.
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x0B, 0x12, 0x0D);

pub const DANGER: Color32 = Color32::from_rgb(0xF8, 0x51, 0x49);
pub const DANGER_DIM: Color32 = Color32::from_rgb(0x3D, 0x1D, 0x1F);
pub const WARNING: Color32 = Color32::from_rgb(0xD2, 0x99, 0x22);
pub const INFO: Color32 = Color32::from_rgb(0x58, 0xA6, 0xFF);

pub const BADGE_BG: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x3A);

pub const MODAL_BACKDROP: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 160);
/// Light wash over hovered / selected rows; works over any background.
pub const HOVER_OVERLAY: Color32 = Color32::from_rgba_premultiplied(14, 14, 14, 14);
pub const SELECTED_OVERLAY: Color32 = Color32::from_rgba_premultiplied(24, 24, 24, 24);
/// Translucent card over the background (content blocks in the main area).
pub const SURFACE: Color32 = Color32::from_rgba_premultiplied(17, 18, 21, 215);
/// Avatar tile behind the account letter.
pub const AVATAR_BG: Color32 = Color32::from_rgb(0x1F, 0x3A, 0x2A);
/// Dark chip over thumbnails.
pub const CHIP_BG: Color32 = Color32::from_rgba_premultiplied(10, 11, 13, 200);
pub const SHADOW: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 110);

// ---- Sizes & spacing --------------------------------------------------------

pub const SIDEBAR_WIDTH: f32 = 250.0;
pub const RADIUS_SM: u8 = 4;
pub const RADIUS: u8 = 6;
pub const RADIUS_LG: u8 = 10;

pub const SPACE_XS: f32 = 4.0;
pub const SPACE_SM: f32 = 8.0;
pub const SPACE: f32 = 12.0;
pub const SPACE_LG: f32 = 20.0;
pub const SPACE_XL: f32 = 28.0;

pub const PANEL_MARGIN: i8 = 16;
pub const CARD_MARGIN: i8 = 12;
pub const BADGE_MARGIN_X: i8 = 6;
pub const BADGE_MARGIN_Y: i8 = 2;

pub const PLAY_BUTTON_SIZE: Vec2 = Vec2::new(132.0, ACTION_HEIGHT);
pub const BUTTON_HEIGHT: f32 = 32.0;
pub const ROW_HEIGHT: f32 = 44.0;
pub const PROGRESS_HEIGHT: f32 = 6.0;
/// Reserved space for the launch progress / "game running" line.
pub const STATUS_HEIGHT: f32 = 30.0;
pub const STATUS_WIDTH: f32 = 420.0;
pub const ICON_SM: f32 = 32.0;
pub const DIALOG_WIDTH: f32 = 440.0;
pub const DIALOG_WIDE: f32 = 560.0;
pub const TOAST_WIDTH: f32 = 340.0;
pub const LOG_LINES_MAX: usize = 5000;

/// Regular border width.
pub const STROKE: f32 = 1.0;
/// Underline of the active tab.
pub const STROKE_THICK: f32 = 2.0;
/// Accent bar left of the selected instance.
pub const SELECTION_BAR_WIDTH: f32 = 3.0;
/// Brightness change of custom buttons on hover / press.
pub const HOVER_GAIN: f32 = 1.15;
pub const PRESS_GAIN: f32 = 0.85;
/// Square framed icon buttons (folder next to "Играть").
pub const ICON_BUTTON: f32 = BUTTON_HEIGHT + 4.0;
/// Small frameless icon buttons.
pub const ICON_GHOST: f32 = 24.0;
/// Drawn icon glyph size and line width.
pub const ICON_GLYPH: f32 = 15.0;
pub const ICON_STROKE: f32 = 1.4;
/// Account avatar tile and the logo in the sidebar header.
pub const AVATAR: f32 = 30.0;
pub const LOGO: f32 = 24.0;
/// Height of the "Играть" button and the folder button next to it.
pub const ACTION_HEIGHT: f32 = 36.0;
/// Appearance page: preset cards, slider rows.
pub const PRESET_MIN_WIDTH: f32 = 150.0;
pub const PRESET_THUMB: f32 = 78.0;
pub const PRESET_LABEL: f32 = 38.0;
pub const SLIDER_LABEL_WIDTH: f32 = 210.0;
pub const SLIDER_VALUE_WIDTH: f32 = 56.0;
/// Catalog list rows.
pub const CATALOG_ROW_HEIGHT: f32 = 72.0;
pub const CATALOG_ICON: f32 = 48.0;
/// Downloads + install button column.
pub const CATALOG_RIGHT_WIDTH: f32 = 250.0;
/// Installed mods table.
pub const TABLE_HEADER_HEIGHT: f32 = 30.0;
pub const MOD_ROW_HEIGHT: f32 = 48.0;
/// Toggle, gaps and icon in front of the mod title (header alignment).
pub const TOGGLE_COLUMN: f32 = 44.0 + SPACE_SM * 3.0 + ICON_SM - 1.0;
/// Height of one text line in table cells.
pub const LINE_HEIGHT: f32 = 17.0;
pub const VERSION_COLUMN: f32 = 150.0;
pub const ACTIONS_COLUMN: f32 = 150.0;
/// Account menu.
pub const MENU_WIDTH: f32 = 210.0;
pub const MENU_ROW_HEIGHT: f32 = 34.0;
pub const AVATAR_SM: f32 = 22.0;
/// Tab bar label height and the minimum width of its count pill.
pub const TAB_HEIGHT: f32 = 24.0;
pub const BADGE_MIN_WIDTH: f32 = 18.0;
/// Compact instance row in the sidebar.
pub const INSTANCE_ROW_HEIGHT: f32 = 46.0;
/// Gap between the toggle knob and its track.
pub const TOGGLE_INSET: f32 = 3.0;
/// Text field widths in dialogs and settings.
pub const FIELD_WIDTH: f32 = DIALOG_WIDTH - 80.0;
pub const FIELD_WIDTH_WIDE: f32 = DIALOG_WIDTH - 40.0;
pub const FIELD_WIDTH_WITH_BUTTON: f32 = DIALOG_WIDTH - 140.0;
pub const NAME_FIELD_WIDTH: f32 = DIALOG_WIDTH - 120.0;
pub const FILTER_WIDTH: f32 = DIALOG_WIDTH / 2.0;
/// Height of opened combo box lists.
pub const COMBO_LIST_HEIGHT: f32 = BUTTON_HEIGHT * 10.0;

// ---- Text -------------------------------------------------------------------

pub const FONT_SMALL: f32 = 12.0;
pub const FONT_TINY: f32 = 10.5;
pub const FONT_BODY: f32 = 14.0;
pub const FONT_BUTTON: f32 = 14.0;
pub const FONT_HEADING: f32 = 22.0;
pub const FONT_BRAND: f32 = 15.0;
pub const FONT_ROW: f32 = 13.5;
pub const FONT_TITLE: f32 = 24.0;
pub const FONT_PLAY: f32 = 15.0;
pub const FONT_MONO: f32 = 12.5;

/// Family for headings; falls back to the regular font when no bold face exists.
pub fn bold_family() -> FontFamily {
    FontFamily::Name("bold".into())
}

pub fn heading(size: f32) -> FontId {
    FontId::new(size, bold_family())
}

pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Loads a system UI font with Cyrillic glyphs where available.
/// Called once at startup, before the first frame.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let candidates: &[(&str, &str)] = if cfg!(windows) {
        &[(
            "C:\\Windows\\Fonts\\segoeui.ttf",
            "C:\\Windows\\Fonts\\seguisb.ttf",
        )]
    } else {
        &[
            (
                "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
                "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
            ),
            (
                "/usr/share/fonts/noto/NotoSans-Regular.ttf",
                "/usr/share/fonts/noto/NotoSans-Bold.ttf",
            ),
            (
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            ),
        ]
    };

    let mut bold_name = None;
    for (regular, bold) in candidates {
        if let Ok(bytes) = std::fs::read(regular) {
            fonts
                .font_data
                .insert("ui".into(), Arc::new(FontData::from_owned(bytes)));
            if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
                list.insert(0, "ui".into());
            }
            if let Ok(bytes) = std::fs::read(bold) {
                fonts
                    .font_data
                    .insert("ui-bold".into(), Arc::new(FontData::from_owned(bytes)));
                bold_name = Some("ui-bold".to_string());
            }
            break;
        }
    }

    let mut bold_list = Vec::new();
    if let Some(name) = bold_name {
        bold_list.push(name);
    }
    if let Some(list) = fonts.families.get(&FontFamily::Proportional) {
        bold_list.extend(list.iter().cloned());
    }
    fonts.families.insert(bold_family(), bold_list);
    ctx.set_fonts(fonts);
}

/// Applies the dark theme to every style egui keeps.
pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, body(FONT_SMALL)),
            (TextStyle::Body, body(FONT_BODY)),
            (TextStyle::Button, body(FONT_BUTTON)),
            (TextStyle::Heading, heading(FONT_HEADING)),
            (TextStyle::Monospace, FontId::monospace(FONT_MONO)),
        ]
        .into();

        let s = &mut style.spacing;
        s.item_spacing = Vec2::new(SPACE_SM, SPACE_SM);
        s.button_padding = Vec2::new(SPACE, SPACE_XS + 2.0);
        s.interact_size.y = BUTTON_HEIGHT - 8.0;
        s.window_margin = Margin::same(PANEL_MARGIN);
        s.menu_margin = Margin::same(CARD_MARGIN / 2);
        s.combo_height = 320.0;
        s.slider_width = 240.0;
        s.text_edit_width = 260.0;

        let v = &mut style.visuals;
        v.dark_mode = true;
        v.override_text_color = None;
        v.panel_fill = BG;
        v.window_fill = PANEL;
        v.window_stroke = Stroke::new(STROKE, BORDER);
        v.window_corner_radius = CornerRadius::same(RADIUS_LG);
        v.menu_corner_radius = CornerRadius::same(RADIUS);
        v.window_shadow = Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: SHADOW,
        };
        v.popup_shadow = Shadow {
            offset: [0, 4],
            blur: 12,
            spread: 0,
            color: SHADOW,
        };
        v.faint_bg_color = CARD;
        v.extreme_bg_color = INPUT_BG;
        v.text_edit_bg_color = Some(INPUT_BG);
        v.hyperlink_color = ACCENT_HOVER;
        v.warn_fg_color = WARNING;
        v.error_fg_color = DANGER;
        v.selection.bg_fill = ACCENT_DIM;
        v.selection.stroke = Stroke::new(STROKE, ACCENT);
        v.slider_trailing_fill = true;

        let radius = CornerRadius::same(RADIUS);
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = PANEL;
        w.noninteractive.weak_bg_fill = PANEL;
        w.noninteractive.bg_stroke = Stroke::new(STROKE, BORDER);
        w.noninteractive.fg_stroke = Stroke::new(STROKE, TEXT_DIM);
        w.noninteractive.corner_radius = radius;

        w.inactive.bg_fill = CARD;
        w.inactive.weak_bg_fill = CARD;
        w.inactive.bg_stroke = Stroke::new(STROKE, BORDER);
        w.inactive.fg_stroke = Stroke::new(STROKE, TEXT);
        w.inactive.corner_radius = radius;

        w.hovered.bg_fill = CARD_HOVER;
        w.hovered.weak_bg_fill = CARD_HOVER;
        w.hovered.bg_stroke = Stroke::new(STROKE, BORDER_STRONG);
        w.hovered.fg_stroke = Stroke::new(1.5, TEXT);
        w.hovered.corner_radius = radius;
        w.hovered.expansion = 0.0;

        w.active.bg_fill = BORDER_STRONG;
        w.active.weak_bg_fill = BORDER_STRONG;
        w.active.bg_stroke = Stroke::new(STROKE, ACCENT);
        w.active.fg_stroke = Stroke::new(1.5, TEXT);
        w.active.corner_radius = radius;
        w.active.expansion = 0.0;

        w.open.bg_fill = CARD_HOVER;
        w.open.weak_bg_fill = CARD_HOVER;
        w.open.bg_stroke = Stroke::new(STROKE, BORDER_STRONG);
        w.open.fg_stroke = Stroke::new(STROKE, TEXT);
        w.open.corner_radius = radius;
    });
}

/// Opacity of panels over a custom background (1.0 for the plain theme).
/// Set once per frame by the background painter; read by the frames below.
static PANEL_OPACITY: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(1.0f32.to_bits());

pub fn set_panel_opacity(opacity: f32) {
    PANEL_OPACITY.store(
        opacity.clamp(0.0, 1.0).to_bits(),
        std::sync::atomic::Ordering::Relaxed,
    );
}

pub fn panel_opacity() -> f32 {
    f32::from_bits(PANEL_OPACITY.load(std::sync::atomic::Ordering::Relaxed))
}

/// A panel colour with the current panel opacity applied.
pub fn translucent(color: Color32) -> Color32 {
    color.gamma_multiply(panel_opacity())
}

/// Frame for the left sidebar.
/// `opacity` < 1 lets a custom window background show through.
pub fn sidebar_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(translucent(SIDEBAR_BG))
        .inner_margin(Margin::same(PANEL_MARGIN))
        .stroke(Stroke::new(STROKE, BORDER))
}

/// Frame for the main area.
/// The main area is see-through when a background is set; only the blocks
/// inside it (cards, tables) get the panel opacity.
pub fn central_frame(has_background: bool) -> egui::Frame {
    egui::Frame::new()
        .fill(if has_background {
            Color32::TRANSPARENT
        } else {
            BG
        })
        .inner_margin(Margin::symmetric(PANEL_MARGIN + 8, PANEL_MARGIN))
}

/// Translucent block over the window background (appearance page, lists).
pub fn surface_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(translucent(SURFACE))
        .stroke(Stroke::new(STROKE, BORDER))
        .corner_radius(CornerRadius::same(RADIUS_LG))
        .inner_margin(Margin::same(PANEL_MARGIN + 4))
}

/// Table container: like `surface_frame` but with tighter vertical padding.
pub fn table_frame() -> egui::Frame {
    surface_frame().inner_margin(Margin::symmetric(PANEL_MARGIN, SPACE_XS as i8))
}

/// Frame for cards and grouped blocks.
pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(translucent(CARD))
        .stroke(Stroke::new(STROKE, BORDER))
        .corner_radius(CornerRadius::same(RADIUS_LG))
        .inner_margin(Margin::same(CARD_MARGIN))
}

/// Frame for modal dialogs.
pub fn dialog_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(STROKE, BORDER_STRONG))
        .corner_radius(CornerRadius::same(RADIUS_LG))
        .inner_margin(Margin::same(PANEL_MARGIN + 4))
        .shadow(Shadow {
            offset: [0, 8],
            blur: 32,
            spread: 0,
            color: SHADOW,
        })
}

/// Frame for the error block shown inside panels.
pub fn error_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(DANGER_DIM)
        .stroke(Stroke::new(STROKE, DANGER))
        .corner_radius(CornerRadius::same(RADIUS))
        .inner_margin(Margin::same(CARD_MARGIN))
}
