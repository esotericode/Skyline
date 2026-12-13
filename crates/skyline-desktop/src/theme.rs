use eframe::egui::{self, Color32, FontId, Frame, Stroke, TextStyle};

pub const SURFACE: Color32 = Color32::from_rgb(23, 31, 43);
pub const BASE: Color32 = Color32::from_rgb(15, 21, 31);
pub const RULE: Color32 = Color32::from_rgb(45, 58, 75);
pub const MUTED: Color32 = Color32::from_rgb(159, 178, 199);
pub const ACCENT: Color32 = Color32::from_rgb(103, 224, 195);

pub fn panel() -> Frame {
    Frame::new().fill(SURFACE).inner_margin(16)
}

pub fn install(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BASE;
    v.window_fill = SURFACE;
    v.extreme_bg_color = Color32::from_rgb(11, 17, 26);
    v.faint_bg_color = Color32::from_rgb(20, 28, 39);
    v.widgets.noninteractive.fg_stroke.color = Color32::from_rgb(214, 225, 237);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, RULE);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(40, 54, 72);
    v.widgets.inactive.fg_stroke.color = Color32::from_rgb(220, 231, 244);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(49, 70, 91);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, MUTED);
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.selection.bg_fill = Color32::from_rgb(27, 73, 79);
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    v.hyperlink_color = ACCENT;
    v.weak_text_color = Some(MUTED);
    ctx.set_visuals(v);
    ctx.style_mut(|style| {
        style.spacing.button_padding = egui::vec2(11., 6.);
        style.spacing.item_spacing = egui::vec2(8., 7.);
        style.spacing.interact_size.y = 29.;
        for (kind, size) in [
            (TextStyle::Small, 13.),
            (TextStyle::Body, 15.),
            (TextStyle::Button, 15.),
            (TextStyle::Heading, 20.),
        ] {
            style.text_styles.insert(kind, FontId::proportional(size));
        }
    });
}

pub fn primary(label: &str, width: f32) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(label).strong().color(BASE))
        .fill(ACCENT)
        .corner_radius(6)
        .min_size(egui::vec2(width, 36.))
}

pub fn brand(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(32., 32.), egui::Sense::hover());
    for (i, h) in [12., 22., 29., 18.].into_iter().enumerate() {
        let x = r.left() + i as f32 * 8.;
        ui.painter().rect_filled(
            egui::Rect::from_min_size(egui::pos2(x, r.bottom() - h - 2.), egui::vec2(5.5, h)),
            1.5,
            ACCENT,
        );
    }
}

/// Small vector cityscape for the first-run view. Drawn in logical pixels at any DPI.
pub fn city(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(300., 112.), egui::Sense::hover());
    let p = ui.painter();
    let at = |x, y| r.min + egui::vec2(x, y);
    let block = |x, y, w, h, color| {
        p.rect_filled(
            egui::Rect::from_min_size(at(x, y), egui::vec2(w, h)),
            1.,
            color,
        );
    };
    let far = Color32::from_rgb(30, 59, 75);
    let mid = Color32::from_rgb(40, 95, 111);
    let near = Color32::from_rgb(24, 48, 65);
    p.circle_filled(at(170., 52.), 42., ACCENT);
    for (x, y, w) in [
        (31., 82., 26.),
        (55., 73., 13.),
        (73., 49., 18.),
        (95., 69., 17.),
        (120., 54., 24.),
        (160., 65., 15.),
        (182., 48., 24.),
        (209., 70., 22.),
        (233., 61., 12.),
        (250., 81., 16.),
    ] {
        block(x, y, w, 95. - y, far);
    }
    for (x, y, w) in [
        (49., 83., 25.),
        (85., 56., 20.),
        (110., 35., 22.),
        (116., 29., 10.),
        (120., 19., 2.),
        (139., 59., 24.),
        (168., 73., 16.),
        (192., 40., 18.),
        (197., 33., 8.),
        (201., 23., 1.),
        (216., 63., 14.),
        (235., 80., 18.),
    ] {
        block(x, y, w, 95. - y, mid);
    }
    for (x, y, w) in [
        (64., 76., 23.),
        (96., 85., 18.),
        (125., 70., 24.),
        (154., 78., 38.),
        (181., 67., 15.),
        (206., 76., 25.),
    ] {
        block(x, y, w, 95. - y, near);
    }
    for (x, y, n) in [
        (90., 61., 2),
        (115., 41., 4),
        (144., 64., 2),
        (196., 46., 3),
        (220., 68., 1),
    ] {
        for i in 0..n {
            block(x, y + i as f32 * 7., 6., 2., ACCENT);
        }
    }
    for (x, y, w) in [
        (6., 94., 288.),
        (54., 100., 55.),
        (126., 100., 92.),
        (92., 106., 54.),
        (167., 106., 26.),
    ] {
        block(x, y, w, 1.5, mid);
    }
    for (x, y) in [(64., 31.), (92., 15.), (226., 29.), (249., 47.)] {
        block(x - 2., y, 5., 1., MUTED);
        block(x, y - 2., 1., 5., MUTED);
    }
}
