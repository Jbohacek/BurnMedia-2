//! Vzhled aplikace: písma (Segoe UI), barvy a vlastní widgety.

use std::sync::Arc;

use egui::{
    Button, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin, Response, RichText,
    Sense, Stroke, Ui, Vec2, Widget,
};

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub header: Color32,
    pub panel: Color32,
    pub border: Color32,
    pub hover: Color32,
    pub track: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent2: Color32,
    pub accent_soft: Color32,
    /// Výplň tlačítek s bílým textem (kontrast ≥ 4,5 : 1).
    pub button: Color32,
    pub danger: Color32,
    pub ok_strong: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub error: Color32,
}

impl Palette {
    pub fn for_dark(dark: bool) -> Self {
        if dark {
            Palette {
                bg: Color32::from_rgb(0x17, 0x19, 0x1d),
                header: Color32::from_rgb(0x1f, 0x22, 0x27),
                panel: Color32::from_rgb(0x22, 0x25, 0x2b),
                border: Color32::from_rgb(0x34, 0x38, 0x40),
                hover: Color32::from_rgb(0x2b, 0x2f, 0x36),
                track: Color32::from_rgb(0x30, 0x34, 0x3b),
                muted: Color32::from_rgb(0x9a, 0xa1, 0xab),
                accent: Color32::from_rgb(0xff, 0x7a, 0x1a),
                accent2: Color32::from_rgb(0xff, 0xa4, 0x52),
                accent_soft: Color32::from_rgba_unmultiplied(0xff, 0x7a, 0x1a, 0x26),
                button: Color32::from_rgb(0xc2, 0x41, 0x0c),
                danger: Color32::from_rgb(0xc6, 0x28, 0x28),
                ok_strong: Color32::from_rgb(0x1b, 0x7a, 0x43),
                ok: Color32::from_rgb(0x3f, 0xc2, 0x7a),
                warn: Color32::from_rgb(0xf2, 0xb2, 0x2e),
                error: Color32::from_rgb(0xef, 0x53, 0x50),
            }
        } else {
            Palette {
                bg: Color32::from_rgb(0xf4, 0xf5, 0xf7),
                header: Color32::from_rgb(0xff, 0xff, 0xff),
                panel: Color32::from_rgb(0xff, 0xff, 0xff),
                border: Color32::from_rgb(0xdd, 0xe0, 0xe5),
                hover: Color32::from_rgb(0xf0, 0xf2, 0xf5),
                track: Color32::from_rgb(0xe4, 0xe7, 0xeb),
                muted: Color32::from_rgb(0x6b, 0x72, 0x7d),
                accent: Color32::from_rgb(0xe8, 0x62, 0x00),
                accent2: Color32::from_rgb(0xf5, 0x8a, 0x2c),
                accent_soft: Color32::from_rgba_unmultiplied(0xe8, 0x62, 0x00, 0x1f),
                button: Color32::from_rgb(0xb1, 0x3a, 0x00),
                danger: Color32::from_rgb(0xb7, 0x1c, 0x1c),
                ok_strong: Color32::from_rgb(0x1b, 0x6e, 0x3c),
                ok: Color32::from_rgb(0x1e, 0x9e, 0x5a),
                warn: Color32::from_rgb(0xc7, 0x8a, 0x00),
                error: Color32::from_rgb(0xd3, 0x2f, 0x2f),
            }
        }
    }
}

fn load_font(name: &str) -> Option<Vec<u8>> {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    std::fs::read(format!("{windir}\\Fonts\\{name}")).ok()
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    let mut front = Vec::new();
    if let Some(d) = load_font("segoeui.ttf") {
        fonts.font_data.insert("segoe".into(), Arc::new(FontData::from_owned(d)));
        front.push("segoe".to_string());
    }
    for (i, n) in front.iter().enumerate() {
        prop.insert(i, n.clone());
    }
    // Symboly (⏏ ⟳ ✔ …) – Segoe UI Symbol jako záloha za výchozími písmy egui.
    if let Some(d) = load_font("seguisym.ttf") {
        fonts.font_data.insert("segoe_sym".into(), Arc::new(FontData::from_owned(d)));
        fonts.families.get_mut(&FontFamily::Proportional).unwrap().push("segoe_sym".into());
        fonts.families.entry(FontFamily::Monospace).or_default().push("segoe_sym".into());
    }
    // Tučné písmo
    let mut bold = Vec::new();
    if let Some(d) = load_font("segoeuib.ttf") {
        fonts.font_data.insert("segoe_bold".into(), Arc::new(FontData::from_owned(d)));
        bold.push("segoe_bold".to_string());
    }
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    bold.extend(fallback);
    fonts.families.insert(FontFamily::Name("bold".into()), bold);
    if let Some(d) = load_font("consola.ttf") {
        fonts.font_data.insert("consolas".into(), Arc::new(FontData::from_owned(d)));
        fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "consolas".into());
    }
    ctx.set_fonts(fonts);

    for dark in [true, false] {
        let pal = Palette::for_dark(dark);
        let theme = if dark { egui::Theme::Dark } else { egui::Theme::Light };
        ctx.style_mut_of(theme, |s| {
            s.spacing.item_spacing = Vec2::new(8.0, 6.0);
            s.spacing.button_padding = Vec2::new(12.0, 6.0);
            s.spacing.interact_size.y = 30.0;
            s.spacing.combo_height = 300.0;
            for (ts, size) in [
                (egui::TextStyle::Body, 14.0),
                (egui::TextStyle::Button, 14.0),
                (egui::TextStyle::Small, 11.5),
                (egui::TextStyle::Heading, 20.0),
                (egui::TextStyle::Monospace, 12.5),
            ] {
                if let Some(f) = s.text_styles.get_mut(&ts) {
                    f.size = size;
                }
            }
            let v = &mut s.visuals;
            v.selection.bg_fill = pal.button;
            v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
            v.hyperlink_color = pal.accent;
            v.window_corner_radius = CornerRadius::same(14);
            v.menu_corner_radius = CornerRadius::same(8);
            v.panel_fill = pal.bg;
            v.window_fill = pal.panel;
            v.extreme_bg_color = if dark { Color32::from_rgb(0x13, 0x15, 0x18) } else { Color32::WHITE };
            for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open, &mut v.widgets.noninteractive] {
                w.corner_radius = CornerRadius::same(7);
            }
            // Čitelnější (kontrastnější) základní text.
            v.widgets.noninteractive.fg_stroke.color = if dark { Color32::from_rgb(0xe4, 0xe6, 0xea) } else { Color32::from_rgb(0x1f, 0x23, 0x29) };
            v.widgets.inactive.fg_stroke.color = if dark { Color32::from_rgb(0xdc, 0xdf, 0xe4) } else { Color32::from_rgb(0x25, 0x29, 0x30) };
            v.widgets.inactive.bg_stroke = Stroke::new(1.0, pal.border);
            v.widgets.hovered.bg_stroke = Stroke::new(1.0, pal.accent);
            v.widgets.active.bg_stroke = Stroke::new(1.0, pal.accent);
        });
    }
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn card<R>(ui: &mut Ui, pal: Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(pal.panel)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

pub fn primary_button(text: &str, pal: Palette) -> Button<'static> {
    Button::new(RichText::new(text.to_string()).color(Color32::WHITE).strong())
        .fill(pal.button)
        .stroke(Stroke::NONE)
        .corner_radius(7)
}

pub fn big_button(text: &str, pal: Palette) -> Button<'static> {
    Button::new(RichText::new(text.to_string()).font(bold(16.0)).color(Color32::WHITE))
        .fill(pal.button)
        .stroke(Stroke::NONE)
        .min_size(Vec2::new(200.0, 44.0))
        .corner_radius(10)
}

pub fn danger_button(text: &str, pal: Palette) -> Button<'static> {
    Button::new(RichText::new(text.to_string()).color(Color32::WHITE).strong())
        .fill(pal.danger)
        .stroke(Stroke::NONE)
        .min_size(Vec2::new(0.0, 34.0))
        .corner_radius(8)
}

pub fn secondary_button(text: &str) -> Button<'static> {
    Button::new(text.to_string()).corner_radius(7)
}

pub fn secondary_button_big(text: &str) -> Button<'static> {
    Button::new(RichText::new(text.to_string()).size(15.0)).min_size(Vec2::new(170.0, 44.0)).corner_radius(10)
}

pub fn icon_button(icon: &str, tip: &'static str) -> impl Widget + 'static {
    let icon = icon.to_string();
    move |ui: &mut Ui| {
        ui.add(Button::new(RichText::new(icon).size(17.0)).min_size(Vec2::new(34.0, 32.0)).corner_radius(7))
            .on_hover_text(tip)
    }
}

pub fn status_dot(ui: &mut Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 5.0, color);
    ui.painter().circle_stroke(r.center(), 7.0, Stroke::new(2.0, color.gamma_multiply(0.3)));
}

/// Logo – stylizovaný disk.
pub fn logo(ui: &mut Ui, size: f32, accent: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let p = ui.painter();
    let c = r.center();
    let rad = size / 2.0;
    p.circle_filled(c, rad, accent);
    p.circle_stroke(c, rad * 0.72, Stroke::new(1.2, Color32::from_white_alpha(90)));
    p.circle_stroke(c, rad * 0.5, Stroke::new(1.0, Color32::from_white_alpha(60)));
    p.circle_filled(c, rad * 0.2, ui.visuals().panel_fill);
    // odlesk
    p.line_segment(
        [c + Vec2::new(-rad * 0.55, -rad * 0.15), c + Vec2::new(-rad * 0.15, -rad * 0.55)],
        Stroke::new(2.0, Color32::from_white_alpha(140)),
    );
}

pub fn nav_item(ui: &mut Ui, pal: Palette, active: bool, icon: &str, title: &str, sub: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 48.0), Sense::click());
    let p = ui.painter();
    if active {
        p.rect_filled(rect, 9, pal.accent_soft);
        p.rect_filled(egui::Rect::from_min_size(rect.min + Vec2::new(0.0, 10.0), Vec2::new(3.0, 28.0)), 2, pal.accent);
    } else if resp.hovered() {
        p.rect_filled(rect, 9, pal.hover);
    }
    let x = rect.left() + 14.0;
    p.text(egui::pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, icon, FontId::proportional(18.0), if active { pal.accent } else { pal.muted });
    p.text(
        egui::pos2(x + 30.0, rect.center().y - 8.0),
        egui::Align2::LEFT_CENTER,
        title,
        bold(14.0),
        if active { ui.visuals().strong_text_color() } else { ui.visuals().text_color() },
    );
    p.text(egui::pos2(x + 30.0, rect.center().y + 10.0), egui::Align2::LEFT_CENTER, sub, FontId::proportional(11.5), pal.muted);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Zaoblený progress bar s plynulou animací hodnoty.
pub fn bar(ui: &mut Ui, frac: f32, height: f32, color: Color32, pal: Palette) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let frac = ui.ctx().animate_value_with_time(resp.id.with("v"), frac.clamp(0.0, 1.0), 0.25);
    let p = ui.painter();
    let r = (height / 2.0) as u8;
    p.rect_filled(rect, r, pal.track);
    if frac > 0.0 {
        let mut fill = rect;
        fill.set_width((rect.width() * frac).max(height));
        p.rect_filled(fill, r, color);
        // jemný lesk
        let mut gloss = fill;
        gloss.set_height(height * 0.45);
        p.rect_filled(gloss, r, Color32::from_white_alpha(28));
    }
}

/// Neurčitý průběh – pohybující se pruh.
pub fn indeterminate_bar(ui: &mut Ui, height: f32, color: Color32, pal: Palette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let t = ui.input(|i| i.time) as f32;
    let p = ui.painter_at(rect);
    let r = (height / 2.0) as u8;
    p.rect_filled(rect, r, pal.track);
    let w = rect.width() * 0.28;
    let x = rect.left() - w + ((t * 0.6).fract()) * (rect.width() + w);
    let seg = egui::Rect::from_min_size(egui::pos2(x, rect.top()), Vec2::new(w, height));
    p.rect_filled(seg, r, color);
    ui.ctx().request_repaint();
}

/// Kroky úlohy (✔ hotovo, ● probíhá, ○ čeká).
pub fn stepper(ui: &mut Ui, pal: Palette, steps: &[&str], current: usize, failed: bool) {
    let n = steps.len().max(1);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::hover());
    let p = ui.painter();
    let step_w = rect.width() / n as f32;
    let cy = rect.top() + 14.0;
    for (i, name) in steps.iter().enumerate() {
        let cx = rect.left() + step_w * (i as f32 + 0.5);
        if i + 1 < n {
            let nx = rect.left() + step_w * (i as f32 + 1.5);
            let col = if i < current { pal.accent } else { pal.track };
            p.line_segment([egui::pos2(cx + 12.0, cy), egui::pos2(nx - 12.0, cy)], Stroke::new(2.0, col));
        }
        let (fill, txt, tcol) = if i < current {
            (pal.button, "✔", Color32::WHITE)
        } else if i == current {
            if failed {
                (pal.danger, "!", Color32::WHITE)
            } else {
                (pal.accent_soft, "●", pal.accent)
            }
        } else {
            (pal.track, "", pal.muted)
        };
        p.circle_filled(egui::pos2(cx, cy), 11.0, fill);
        if i == current && !failed {
            p.circle_stroke(egui::pos2(cx, cy), 11.0, Stroke::new(2.0, pal.accent));
        }
        p.text(egui::pos2(cx, cy), egui::Align2::CENTER_CENTER, txt, FontId::proportional(11.0), tcol);
        p.text(
            egui::pos2(cx, cy + 24.0),
            egui::Align2::CENTER_CENTER,
            *name,
            FontId::proportional(12.0),
            if i <= current { ui.visuals().text_color() } else { pal.muted },
        );
    }
}

/// Záložka (filtr) se zvýrazněním.
pub fn tab(ui: &mut Ui, pal: Palette, active: bool, text: &str) -> Response {
    let (fill, col) = if active { (pal.button, Color32::WHITE) } else { (pal.panel, ui.visuals().text_color()) };
    ui.add(
        Button::new(RichText::new(text).size(14.0).color(col).strong())
            .fill(fill)
            .stroke(if active { Stroke::NONE } else { Stroke::new(1.0, pal.border) })
            .corner_radius(16)
            .min_size(Vec2::new(0.0, 32.0)),
    )
}

/// Kroužek s číslem kroku.
pub fn step_badge(ui: &mut Ui, pal: Palette, n: u32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 13.0, pal.button);
    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, n.to_string(), bold(14.0), Color32::WHITE);
}

/// Barevný rámeček s textem.
pub fn notice(ui: &mut Ui, color: Color32, text: &str) {
    Frame::new().fill(color.gamma_multiply(0.15)).corner_radius(8).inner_margin(Margin::same(10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lum(c: Color32) -> f64 {
        let ch = |v: u8| {
            let s = v as f64 / 255.0;
            if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f64 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// Bílý text na tlačítkách musí splnit WCAG AA (≥ 4,5 : 1).
    #[test]
    fn white_text_contrast() {
        for dark in [true, false] {
            let p = Palette::for_dark(dark);
            for (name, c) in [("button", p.button), ("danger", p.danger), ("ok_strong", p.ok_strong)] {
                let r = contrast(Color32::WHITE, c);
                assert!(r >= 4.5, "{name} (dark={dark}): {r:.2}");
            }
        }
    }
}
