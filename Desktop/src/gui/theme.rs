use std::{env, fs, path::PathBuf, sync::Arc};

use eframe::egui::{self, *};

#[derive(Clone, Copy)]
pub struct Palette {
    pub paper: Color32,
    pub rail: Color32,
    pub ink: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub line: Color32,
    pub accent: Color32,
    pub tint: Color32,
    pub warning: Color32,
}

fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

impl Palette {
    pub fn new(dark: bool) -> Self {
        let c = |light, night| rgb(if dark { night } else { light });
        Self {
            paper: c(0xfdfcf9, 0x191b1c),
            rail: c(0xf4f4f0, 0x212324),
            ink: c(0x1d2328, 0xeeefec),
            muted: c(0x616970, 0xadb4ba),
            faint: c(0x889097, 0x90989f),
            line: c(0xdcdeda, 0x373b3c),
            accent: c(0x155e83, 0x94c6ed),
            tint: c(0xe5eff3, 0x283e50),
            warning: c(0xb24c32, 0xffa38e),
        }
    }

    pub fn apply(self, ctx: &Context, dark: bool) {
        let mut visuals = if dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        visuals.panel_fill = self.paper;
        visuals.window_fill = self.paper;
        visuals.extreme_bg_color = self.rail;
        visuals.faint_bg_color = self.rail;
        visuals.override_text_color = Some(self.ink);
        visuals.weak_text_color = Some(self.muted);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, self.line);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, self.muted);
        visuals.widgets.inactive.bg_fill = self.line;
        visuals.widgets.inactive.weak_bg_fill = self.rail;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1_f32, self.line);
        for widget in [
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widget.corner_radius = CornerRadius::same(5);
            widget.expansion = 0.;
            widget.fg_stroke.color = self.muted;
        }
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, self.accent);
        visuals.widgets.hovered.weak_bg_fill = self.tint;
        visuals.widgets.active.weak_bg_fill = self.tint;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, self.accent);
        visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, self.accent);
        visuals.selection.bg_fill = self.accent.gamma_multiply(0.33);
        visuals.selection.stroke = Stroke::new(1.6_f32, self.accent);
        visuals.window_shadow = Shadow::NONE;
        visuals.popup_shadow = Shadow::NONE;
        visuals.window_stroke = Stroke::new(1.0_f32, self.line);
        ctx.set_theme(if dark { Theme::Dark } else { Theme::Light });
        ctx.set_visuals(visuals);
        ctx.all_styles_mut(|style| {
            style.animation_time = 0.15;
            style.interaction.selectable_labels = false;
            style.interaction.multi_widget_text_select = false;
            style.spacing.scroll = egui::style::ScrollStyle {
                bar_width: 4.,
                floating_width: 4.,
                floating_allocated_width: 10.,
                handle_min_length: 32.,
                dormant_background_opacity: 0.,
                active_background_opacity: 0.,
                interact_background_opacity: 0.,
                dormant_handle_opacity: 0.36,
                active_handle_opacity: 0.46,
                interact_handle_opacity: 0.68,
                ..egui::style::ScrollStyle::floating()
            };
            style.spacing.item_spacing = vec2(8.0, 6.0);
            style.spacing.interact_size.y = 30.0;
            style.spacing.slider_rail_height = 3.;
            style.spacing.combo_height = 280.0;
            style.spacing.button_padding = vec2(10.0, 4.0);
            style
                .text_styles
                .insert(TextStyle::Body, FontId::proportional(14.0));
            style
                .text_styles
                .insert(TextStyle::Button, FontId::proportional(14.0));
            style
                .text_styles
                .insert(TextStyle::Small, FontId::proportional(12.0));
            style
                .text_styles
                .insert(TextStyle::Monospace, FontId::monospace(13.0));
        });
    }
}

#[derive(Clone, Copy)]
struct Motion {
    from: f32,
    target: f32,
    start: f64,
}

impl Motion {
    fn sample(&mut self, now: f64, target: f32, duration: f32) -> f32 {
        let t = ((now - self.start) as f32 / duration).clamp(0., 1.);
        let value = self.target + (self.from - self.target) * (1. - t).powi(3);
        if target != self.target {
            *self = Self {
                from: value,
                target,
                start: now,
            };
        }
        value
    }
}

pub fn motion(ctx: &Context, key: impl std::hash::Hash, target: f32, duration: f32) -> f32 {
    let now = ctx.input(|i| i.time);
    let value = ctx.data_mut(|d| {
        d.get_temp_mut_or_insert_with(Id::new(key), || Motion {
            from: target,
            target,
            start: now,
        })
        .sample(now, target, duration)
    });
    if (value - target).abs() > 0.001 {
        ctx.request_repaint();
        value
    } else {
        target
    }
}

pub fn field<'a>(text: &'a mut String, hint: &str, p: Palette) -> TextEdit<'a> {
    TextEdit::singleline(text)
        .font(TextStyle::Body)
        .hint_text(RichText::new(hint).color(p.muted))
        .margin(Margin::symmetric(10, 0))
        .min_size(vec2(0., 34.))
        .desired_width(f32::INFINITY)
        .vertical_align(Align::Center)
}

pub fn fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let system = PathBuf::from(env::var_os("WINDIR").unwrap_or_default()).join("Fonts");
    let cjk = [
        system.join("msyh.ttc"),
        system.join("simhei.ttf"),
        PathBuf::from("/System/Library/Fonts/PingFang.ttc"),
        PathBuf::from("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"),
        PathBuf::from("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc"),
    ];
    if let Some(bytes) = cjk.iter().find_map(|p| fs::read(p).ok()) {
        fonts
            .font_data
            .insert("zh".into(), Arc::new(FontData::from_owned(bytes)));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push("zh".into());
        }
    }
    let mut bold = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if let Ok(bytes) = fs::read(system.join("seguisb.ttf")) {
        fonts
            .font_data
            .insert("semibold".into(), Arc::new(FontData::from_owned(bytes)));
        bold.insert(0, "semibold".into());
    }
    if let Ok(bytes) = fs::read(system.join("msyhbd.ttc")) {
        fonts
            .font_data
            .insert("zh-bold".into(), Arc::new(FontData::from_owned(bytes)));
        if let Some(zh) = bold.iter_mut().find(|s| s.as_str() == "zh") {
            *zh = "zh-bold".into();
        }
    }
    fonts
        .families
        .insert(FontFamily::Name("display".into()), bold);
    ctx.set_fonts(fonts);
}

pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

pub fn heading(text: impl Into<String>, p: Palette) -> RichText {
    RichText::new(text).font(display(17.0)).color(p.ink)
}

pub fn muted(text: impl Into<String>, p: Palette) -> RichText {
    RichText::new(text).color(p.muted).size(13.0)
}

pub fn label(ui: &mut Ui, p: Palette, key: &str, value: impl Into<String>) {
    ui.horizontal(|ui| {
        ui.label(muted(key, p));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(value).size(14.0).color(p.ink));
        });
    });
}

pub fn rule(ui: &mut Ui, p: Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0_f32, p.line),
    );
}

pub fn action(ui: &mut Ui, p: Palette, label: &str, enabled: bool) -> bool {
    button(ui, p, label, None, enabled, false)
}

#[derive(Clone, Copy)]
pub enum Icon {
    Add,
    Connect,
    Refresh,
    Record,
    Stop,
    Meter,
    Network,
    Graph,
    Pulse,
    File,
    Protocol,
    Settings,
    Left,
    Folder,
    Minus,
    Close,
}

pub fn icon(pen: &Painter, center: Pos2, glyph: Icon, color: Color32) {
    let s = Stroke::new(1.5_f32, color);
    let pt = |x: f32, y: f32| center + vec2(x, y);
    let line =
        |xy: &[(f32, f32)]| pen.add(Shape::line(xy.iter().map(|&(x, y)| pt(x, y)).collect(), s));
    let outline = |x, y, w, h| {
        pen.rect_stroke(
            Rect::from_center_size(pt(x, y), vec2(w, h)),
            2,
            s,
            StrokeKind::Middle,
        )
    };
    match glyph {
        Icon::Add | Icon::Minus => {
            line(&[(-5., 0.), (5., 0.)]);
            if matches!(glyph, Icon::Add) {
                line(&[(0., -5.), (0., 5.)]);
            }
        }
        Icon::Close => {
            line(&[(-4., -4.), (4., 4.)]);
            line(&[(-4., 4.), (4., -4.)]);
        }
        Icon::Connect | Icon::Refresh => {
            let refresh = matches!(glyph, Icon::Refresh);
            let (from, span) = if refresh { (0.24, 5.32) } else { (-1.03, 5.20) };
            let path = (0..=22)
                .map(|i| {
                    let a: f32 = from + span * i as f32 / 22.;
                    pt(6.6 * a.cos(), 6.6 * a.sin() + 0.5)
                })
                .collect();
            pen.add(Shape::line(path, s));
            if refresh {
                line(&[(5.5, -8.), (5.5, -3.6), (1.2, -3.6)]);
            } else {
                line(&[(0., -8.), (0., 0.)]);
            }
        }
        Icon::Record => {
            pen.circle_stroke(center, 6.7, s);
            pen.circle_filled(center, 3., color);
        }
        Icon::Stop => {
            pen.rect_filled(Rect::from_center_size(center, Vec2::splat(10.)), 1, color);
        }
        Icon::Meter => {
            outline(0., 0., 13., 15.);
            line(&[(-4., -1.), (-2., -1.), (0., -4.), (2., 1.), (4., -1.)]);
            line(&[(-2., 4.), (2., 4.)]);
        }
        Icon::Network => {
            outline(0., -1., 16., 11.);
            line(&[(0., 4.), (0., 7.)]);
            line(&[(-4., 7.), (4., 7.)]);
        }
        Icon::Graph => {
            line(&[(-7., -7.), (-7., 7.), (8., 7.)]);
            line(&[(-4., 2.), (0., -3.), (3., 0.), (8., -6.)]);
        }
        Icon::Pulse => {
            line(&[
                (-9., 0.),
                (-4., 0.),
                (-1., -7.),
                (2., 7.),
                (5., 0.),
                (9., 0.),
            ]);
        }
        Icon::Protocol => {
            line(&[(-7., -3.), (7., -3.), (3., -7.)]);
            line(&[(7., 3.), (-7., 3.), (-3., 7.)]);
        }
        Icon::File => {
            outline(0., 0., 13., 16.);
            for y in [-3., 0., 3.] {
                line(&[(-3., y), (3., y)]);
            }
        }
        Icon::Settings => {
            for (y, x) in [(-5., -2.), (1., 3.), (6., -3.)] {
                line(&[(-8., y), (x - 2., y)]);
                line(&[(x + 2., y), (8., y)]);
                pen.circle_stroke(pt(x, y), 1.9, s);
            }
        }
        Icon::Left => {
            line(&[(-1., -6.), (-7., 0.), (-1., 6.)]);
            line(&[(-7., 0.), (7., 0.)]);
        }
        Icon::Folder => {
            line(&[
                (-8., 6.),
                (-8., -6.),
                (-2., -6.),
                (0., -4.),
                (8., -4.),
                (8., 6.),
                (-8., 6.),
            ]);
        }
    }
}

pub fn button(
    ui: &mut Ui,
    p: Palette,
    title: &str,
    glyph: Option<Icon>,
    enabled: bool,
    outlined: bool,
) -> bool {
    let font = if outlined {
        display(13.)
    } else {
        FontId::proportional(13.)
    };
    let w = ui
        .painter()
        .layout_no_wrap(title.to_owned(), font.clone(), p.ink)
        .size()
        .x;
    let lead = if glyph.is_some() && !title.is_empty() {
        23.
    } else if glyph.is_some() {
        16.
    } else {
        0.
    };
    let pad = if outlined { 11. } else { 6. };
    let (r, resp) =
        ui.allocate_exact_size(vec2((w + lead + pad * 2.).max(30.), 32.), Sense::click());
    let active = enabled && ui.is_enabled();
    let hover =
        ui.ctx()
            .animate_bool_with_time(resp.id.with("hover"), active && resp.hovered(), 0.105);
    let fg = if !active {
        p.faint
    } else if outlined {
        p.ink
    } else {
        p.accent
    };
    let bg = if resp.is_pointer_button_down_on() && active {
        p.tint
    } else {
        p.tint.gamma_multiply(hover * 0.85)
    };
    let border = if outlined {
        Stroke::new(1_f32, if hover > 0.4 { p.accent } else { p.line })
    } else {
        Stroke::NONE
    };
    ui.painter().rect(r, 6, bg, border, StrokeKind::Inside);
    if let Some(glyph) = glyph {
        icon(
            ui.painter(),
            pos2(
                if title.is_empty() {
                    r.center().x
                } else {
                    r.left() + pad + 8.
                },
                r.center().y,
            ),
            glyph,
            fg,
        );
    }
    if !title.is_empty() {
        ui.painter().text(
            pos2(r.center().x + lead / 2., r.center().y),
            Align2::CENTER_CENTER,
            title,
            font,
            fg,
        );
    }
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, active, title));
    active && resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

pub fn segments(
    ui: &mut Ui,
    p: Palette,
    labels: &[&str],
    index: usize,
    width: f32,
) -> Option<usize> {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 32.), Sense::hover());
    let cell = (rect.width() - 4.) / labels.len() as f32;
    let y = rect.center().y;
    let x = motion(
        ui.ctx(),
        ui.next_auto_id().with("position"),
        index as f32,
        0.17,
    );
    let pen = ui.painter();
    pen.rect_filled(rect, 7, p.line.gamma_multiply(0.43));
    if index < labels.len() {
        pen.rect(
            Rect::from_center_size(
                pos2(rect.left() + 2. + (x + 0.5) * cell, y),
                vec2(cell, 28.),
            ),
            5,
            p.paper,
            Stroke::new(1_f32, p.line),
            StrokeKind::Inside,
        );
    }
    let mut value = None;
    for (n, label) in labels.iter().enumerate() {
        let r = Rect::from_center_size(
            pos2(rect.left() + 2. + (n as f32 + 0.5) * cell, y),
            vec2(cell, 32.),
        );
        let resp = ui
            .interact(r, ui.next_auto_id().with(("choice", n)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let fg = if index == n {
            p.accent
        } else if resp.hovered() {
            p.ink
        } else {
            p.muted
        };
        pen.text(
            r.center(),
            Align2::CENTER_CENTER,
            label,
            if n == index {
                display(13.)
            } else {
                FontId::proportional(13.)
            },
            fg,
        );
        resp.widget_info(|| {
            WidgetInfo::selected(WidgetType::RadioButton, ui.is_enabled(), n == index, *label)
        });
        if resp.clicked() {
            value = Some(n);
        }
    }
    value
}

pub fn toggle(ui: &mut Ui, p: Palette, label: &str, value: &mut bool) -> bool {
    let w = ui
        .painter()
        .layout_no_wrap(label.to_owned(), FontId::proportional(14.), p.ink)
        .size()
        .x;
    let (r, resp) = ui.allocate_exact_size(vec2(w + 47., 30.), Sense::click());
    if resp.clicked() {
        *value = !*value;
    }
    let t = motion(
        ui.ctx(),
        resp.id.with("toggle"),
        if *value { 1. } else { 0. },
        0.165,
    );
    let pos = r.left_center();
    ui.painter().rect_filled(
        Rect::from_center_size(pos + vec2(16., 0.), vec2(32., 18.)),
        9,
        p.faint.gamma_multiply(0.5).lerp_to_gamma(p.accent, t),
    );
    ui.painter()
        .circle_filled(pos + vec2(9. + 14. * t, 0.), 6.5, p.paper);
    ui.painter().text(
        pos + vec2(42., 0.),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.),
        p.ink,
    );
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *value, label));
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

pub fn tab(ui: &mut Ui, p: Palette, label: &str, selected: bool) -> bool {
    let w = ui
        .painter()
        .layout_no_wrap(label.to_owned(), display(13.), p.ink)
        .size()
        .x
        + 17.;
    let (r, resp) = ui.allocate_exact_size(vec2(w, 30.), Sense::click());
    if selected || resp.hovered() {
        ui.painter()
            .rect_filled(r, 5, if selected { p.tint } else { p.rail });
    }
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        label,
        if selected {
            display(13.)
        } else {
            FontId::proportional(13.)
        },
        if selected { p.accent } else { p.muted },
    );
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

pub fn brand(ui: &mut Ui, p: Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
    let points = [
        (0., 16.),
        (6., 16.),
        (11., 4.),
        (18., 28.),
        (24., 12.),
        (27., 16.),
        (32., 16.),
    ]
    .into_iter()
    .map(|(x, y)| rect.min + vec2(x, y))
    .collect();
    ui.painter()
        .add(Shape::line(points, Stroke::new(2.3_f32, p.accent)));
    ui.label(
        RichText::new("PowerZ Link")
            .font(display(20.0))
            .color(p.ink),
    );
}

pub fn window_buttons(ui: &mut Ui, p: Palette) {
    let max = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
    ui.spacing_mut().item_spacing.x = 0.0;
    for idx in 0..3 {
        let (rect, response) = ui.allocate_exact_size(vec2(40.0, 36.0), Sense::click());
        let color = if response.hovered() && idx == 0 {
            p.warning
        } else if response.hovered() {
            p.ink
        } else {
            p.muted
        };
        let s = Stroke::new(1.3_f32, color);
        let square = Rect::from_center_size(rect.center(), Vec2::splat(11.0));
        match idx {
            0 => {
                ui.painter()
                    .line_segment([square.left_top(), square.right_bottom()], s);
                ui.painter()
                    .line_segment([square.right_top(), square.left_bottom()], s);
            }
            1 => {
                if max {
                    ui.painter().rect_stroke(
                        square.translate(vec2(2., -2.)),
                        1,
                        s,
                        StrokeKind::Inside,
                    );
                }
                ui.painter().rect(square, 1, p.paper, s, StrokeKind::Inside);
            }
            _ => {
                ui.painter().hline(square.x_range(), rect.center().y, s);
            }
        }
        if response.clicked() {
            ui.ctx().send_viewport_cmd(match idx {
                0 => ViewportCommand::Close,
                1 => ViewportCommand::Maximized(!max),
                _ => ViewportCommand::Minimized(true),
            });
        }
    }
}

pub fn resize(ctx: &egui::Context, screen: Rect) {
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let Some(pos) = ctx.pointer_hover_pos() else {
        return;
    };
    let x = if pos.x < screen.left() + 6.0 {
        -1
    } else if pos.x > screen.right() - 6.0 {
        1
    } else {
        0
    };
    let y = if pos.y < screen.top() + 6.0 {
        -1
    } else if pos.y > screen.bottom() - 6.0 {
        1
    } else {
        0
    };
    use egui::ResizeDirection::*;
    let (direction, cursor) = match (x, y) {
        (-1, -1) => (NorthWest, CursorIcon::ResizeNwSe),
        (1, -1) => (NorthEast, CursorIcon::ResizeNeSw),
        (-1, 1) => (SouthWest, CursorIcon::ResizeNeSw),
        (1, 1) => (SouthEast, CursorIcon::ResizeNwSe),
        (-1, 0) => (West, CursorIcon::ResizeHorizontal),
        (1, 0) => (East, CursorIcon::ResizeHorizontal),
        (0, -1) => (North, CursorIcon::ResizeVertical),
        (0, 1) => (South, CursorIcon::ResizeVertical),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn motion_retargets_from_the_current_position() {
        let mut track = Motion {
            from: 0.,
            target: 0.,
            start: 0.,
        };
        assert_eq!(track.sample(1., 10., 0.2), 0.);
        let mid = track.sample(1.08, 10., 0.2);
        assert!(mid > 0. && mid < 10.);
        assert_eq!(track.sample(1.08, 0., 0.2), mid);
        let back = track.sample(1.12, 0., 0.2);
        assert!(back < mid);
        assert_eq!(track.sample(1.12, 6., 0.2), back);
        assert_eq!(track.sample(1.4, 6., 0.2), 6.);
    }
}
