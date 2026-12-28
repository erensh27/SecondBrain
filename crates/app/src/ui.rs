//! Look and feel: one accent, neutral greys, an 8-point grid.

use egui::{
    text::{LayoutJob, TextFormat},
    Color32, FontId, Pos2, Rect, Response, Rounding, Sense, Stroke, Ui, Vec2,
};

pub const BG: Color32 = Color32::from_rgb(0x12, 0x14, 0x18);
pub const PANEL: Color32 = Color32::from_rgb(0x17, 0x1a, 0x1f);
pub const PANEL_HI: Color32 = Color32::from_rgb(0x1f, 0x23, 0x2a);
pub const ROW_HOVER: Color32 = Color32::from_rgb(0x1c, 0x20, 0x26);
pub const LINE: Color32 = Color32::from_rgb(0x2a, 0x2f, 0x38);
pub const TEXT: Color32 = Color32::from_rgb(0xe8, 0xeb, 0xf0);
pub const DIM: Color32 = Color32::from_rgb(0x9b, 0xa5, 0xb4);
pub const FAINT: Color32 = Color32::from_rgb(0x6d, 0x77, 0x85);
pub const ACCENT: Color32 = Color32::from_rgb(0x63, 0x9f, 0xf5);

pub const PAD: f32 = 8.0;

pub fn install_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL_HI;
    v.extreme_bg_color = BG;
    v.faint_bg_color = PANEL_HI;
    v.override_text_color = Some(TEXT);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, DIM);
    v.widgets.inactive.weak_bg_fill = PANEL_HI;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.hovered.weak_bg_fill = ROW_HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
    v.widgets.active.weak_bg_fill = PANEL_HI;
    v.selection.bg_fill = ACCENT.gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0, TEXT);
    v.window_stroke = Stroke::new(1.0, LINE);
    v.window_rounding = Rounding::same(12.0);
    v.window_shadow = egui::epaint::Shadow {
        offset: egui::vec2(0.0, 8.0),
        blur: 24.0,
        spread: 0.0,
        color: Color32::from_black_alpha(160),
    };
    style.visuals = v;
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(10.0, 6.0);
    style.spacing.scroll.bar_width = 8.0;
    style.text_styles = [
        // Three sizes, no more: 18 headings, 14 rows and body, 12 metadata.
        (egui::TextStyle::Heading, FontId::proportional(18.0)),
        (egui::TextStyle::Body, FontId::proportional(14.0)),
        (egui::TextStyle::Button, FontId::proportional(14.0)),
        (egui::TextStyle::Small, FontId::proportional(12.0)),
        (egui::TextStyle::Monospace, FontId::monospace(12.0)),
    ]
    .into();
    ctx.set_style(style);
}

pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

/// One clipped line of text, drawn by hand so rows keep an exact height.
pub fn text_at(
    ui: &Ui,
    pos: Pos2,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> Rect {
    let mut job = LayoutJob::single_section(
        text.to_string(),
        TextFormat {
            font_id: font,
            color,
            ..Default::default()
        },
    );
    job.wrap.max_width = max_width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.fonts(|f| f.layout_job(job));
    let rect = Rect::from_min_size(pos, galley.size());
    ui.painter().galley(pos, galley, color);
    rect
}

/// A rounded dot used as the category marker.
pub fn dot(ui: &Ui, center: Pos2, radius: f32, color: Color32) {
    ui.painter()
        .circle_filled(center, radius, color);
}

pub fn pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) -> Response {
    let galley = ui.fonts(|f| {
        f.layout_no_wrap(text.to_string(), mono(12.0), fg)
    });
    let size = Vec2::new(galley.size().x + 16.0, galley.size().y + 8.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, Rounding::same(6.0), bg);
    let pos = Pos2::new(rect.center().x - galley.size().x / 2.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(pos, galley, fg);
    resp
}

pub fn hline(ui: &mut Ui) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, Rounding::ZERO, LINE);
}

pub fn section_label(ui: &mut Ui, text: &str) {
    ui.add_space(10.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover());
    text_at(
        ui,
        rect.min + Vec2::new(4.0, 3.0),
        &text.to_uppercase(),
        mono(12.0),
        FAINT.gamma_multiply(0.7),
        rect.width(),
    );
    ui.add_space(2.0);
}

/// A full-width row that behaves like a list entry: returns whether it was clicked.
pub fn nav_row(
    ui: &mut Ui,
    label: &str,
    count: Option<i64>,
    selected: bool,
    height: f32,
) -> Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let hovered = resp.hovered();
    if selected {
        ui.painter().rect_filled(rect, Rounding::same(6.0), PANEL_HI);
        ui.painter().rect_filled(
            Rect::from_min_size(rect.min + Vec2::new(0.0, 4.0), Vec2::new(2.0, rect.height() - 8.0)),
            Rounding::same(1.0),
            ACCENT,
        );
    } else if hovered {
        ui.painter().rect_filled(rect, Rounding::same(6.0), ROW_HOVER);
    }
    let text_color = if selected { TEXT } else { DIM };
    text_at(
        ui,
        rect.min + Vec2::new(16.0, (height - 16.0) / 2.0),
        label,
        body(14.0),
        text_color,
        width - 60.0,
    );
    if let Some(c) = count {
        let s = c.to_string();
        let w = 30.0;
        text_at(
            ui,
            Pos2::new(rect.max.x - w - 8.0, rect.min.y + (height - 14.0) / 2.0),
            &s,
            mono(12.0),
            if selected { ACCENT } else { FAINT },
            w,
        );
    }
    resp
}

pub fn relative_time(ts: &str) -> String {
    use chrono::{DateTime, Local};
    let Ok(dt) = DateTime::parse_from_rfc3339(ts) else {
        return String::new();
    };
    let dt = dt.with_timezone(&Local);
    let now = Local::now();
    let secs = (now - dt).num_seconds();
    if secs < 60 {
        "now".to_string()
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86_400 {
        format!("{}h", secs / 3600)
    } else if secs < 86_400 * 7 {
        format!("{}d", secs / 86_400)
    } else {
        dt.format("%d %b").to_string()
    }
}

/// Cheap subsequence match for the command palette.
pub fn fuzzy(label: &str, needle: &str) -> bool {
    let l = label.to_lowercase();
    let n = needle.to_lowercase();
    if n.is_empty() {
        return true;
    }
    let mut chars = n.chars();
    let mut cur = match chars.next() {
        Some(c) => c,
        None => return true,
    };
    for ch in l.chars() {
        if ch == cur {
            match chars.next() {
                Some(next) => cur = next,
                None => return true,
            }
        }
    }
    false
}

/// A ring around the keyboard-focused row, so the app is usable without a mouse
/// and you can always see where you are.
pub fn focus_ring(ui: &Ui, rect: Rect) {
    ui.painter().rect_stroke(
        rect.expand(1.0),
        Rounding::same(7.0),
        Stroke::new(1.0_f32, ACCENT.gamma_multiply(0.7)),
    );
}
