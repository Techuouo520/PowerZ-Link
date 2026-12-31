use crate::gui::cable::Identity;
use crate::gui::theme::{self, Icon, Palette};
use eframe::egui::*;
use std::time::{Duration, Instant};

#[derive(Clone)]
struct Details {
    cable: Identity,
    copied: Option<(&'static str, Instant)>,
}

fn key() -> Id {
    Id::new("cable-detail")
}

pub fn is_open(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp::<Details>(key()).is_some())
}

pub fn open(ctx: &Context, cable: Identity) {
    ctx.data_mut(|data| {
        data.insert_temp(
            key(),
            Details {
                cable,
                copied: None,
            },
        )
    });
}

fn copy_button(
    ui: &mut Ui,
    p: Palette,
    details: &mut Details,
    label: &'static str,
    content: impl FnOnce() -> String,
) {
    if let Some((target, at)) = details.copied
        && target == label
        && at.elapsed() < Duration::from_secs(1)
    {
        ui.ctx()
            .request_repaint_after(Duration::from_secs(1).saturating_sub(at.elapsed()));
        ui.label(theme::muted("已复制", p));
    } else if theme::action(ui, p, label, true) {
        ui.ctx().copy_text(content());
        details.copied = Some((label, Instant::now()));
    }
}

fn section(ui: &mut Ui, p: Palette, title: &str, rows: &[(&str, String)]) {
    ui.spacing_mut().item_spacing = vec2(4., 3.);
    ui.spacing_mut().interact_size.y = 26.;
    ui.label(
        RichText::new(title)
            .font(theme::display(15.))
            .color(p.accent),
    );
    ui.add_space(8.);
    for (label, value) in rows {
        theme::label(ui, p, label, value);
    }
}

pub fn show(ctx: &Context, p: Palette) {
    let Some(mut details) = ctx.data(|data| data.get_temp::<Details>(key())) else {
        return;
    };
    let info = details.cable;
    let electrical = info.electrical();
    let identification = info.identification();
    let raw = info.hex();
    let response = Modal::new(key())
        .frame(
            Frame::NONE
                .fill(p.paper)
                .stroke(Stroke::new(1_f32, p.line))
                .corner_radius(9)
                .inner_margin(Margin::symmetric(26, 20)),
        )
        .backdrop_color(Color32::from_black_alpha(62))
        .show(ctx, |ui| {
            ui.set_width(670.);
            ui.horizontal(|ui| {
                ui.label(RichText::new("线缆详情").font(theme::display(21.)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::button(ui, p, "", Some(Icon::Close), true, false) {
                        ui.close();
                    }
                    copy_button(ui, p, &mut details, "复制详情", || {
                        let mut lines: Vec<_> = electrical
                            .iter()
                            .chain(&identification)
                            .map(|(k, v)| format!("{k}\t{v}"))
                            .collect();
                        lines.push(format!("SOP′ Discover Identity ACK\t{raw}"));
                        lines.join("\n")
                    });
                });
            });
            ui.add_space(6.);
            theme::rule(ui, p);
            ui.add_space(12.);
            ScrollArea::vertical()
                .id_salt("identity")
                .max_height((ctx.content_rect().height() - 230.).max(160.))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 44.;
                    ui.columns(2, |cols| {
                        section(&mut cols[0], p, "电气与传输", &electrical);
                        section(&mut cols[1], p, "设备与协议", &identification);
                    });
                });
            ui.add_space(12.);
            theme::rule(ui, p);
            ui.horizontal(|ui| {
                ui.label(RichText::new("SOP′   Discover Identity ACK").font(theme::display(14.)));
                ui.label(theme::muted(
                    format!("{} B", raw.split_whitespace().count()),
                    p,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    copy_button(ui, p, &mut details, "复制 HEX", || raw.replace(' ', ""))
                });
            });
            ui.add(
                Label::new(RichText::new(raw).monospace().color(p.muted))
                    .wrap()
                    .selectable(false),
            );
        });
    let close = response.should_close();
    ctx.data_mut(|data| {
        if close {
            data.remove::<Details>(key());
        } else {
            data.insert_temp(key(), details);
        }
    });
}
