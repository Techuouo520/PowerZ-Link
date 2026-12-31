use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::*;
use powerz_link::protocol::*;

use crate::gui::backend::{Backend, Command, Panel, Shared, Source, Target, lock};
use crate::gui::cable::{Identity, Reader};
use crate::gui::theme::{self, Icon, Palette};
use powerz_link::config::MeterMode;

#[derive(Default)]
pub struct Controls {
    generation: u64,
    protocol: usize,
    emulation: usize,
    sink: usize,
    selected: Option<TriggerPdoInfo>,
    mv: u16,
    ma: u16,
    sent: Option<(u8, u16, u16)>,
    follow: bool,
    dirty_at: Option<Instant>,
    busy: Option<Instant>,
    reader: Reader,
    terminal: String,
}

fn request(pdo: TriggerPdoInfo, mv: u16, ma: u16) -> Option<Vec<u8>> {
    if !(1..=15).contains(&pdo.index) {
        return None;
    }
    let valid = match pdo.kind {
        TRIGGER_KIND_FIXED => mv == 0 && ma == 0 && pdo.max_mv > 0 && pdo.max_ma > 0,
        TRIGGER_KIND_PPS => {
            (pdo.min_mv..=pdo.max_mv).contains(&mv)
                && mv > 0
                && mv.is_multiple_of(20)
                && (50..=pdo.max_ma).contains(&ma)
                && ma.is_multiple_of(50)
        }
        _ => false,
    };
    if !valid {
        return None;
    }
    let mut payload = vec![2, pdo.index];
    payload.extend(mv.to_le_bytes());
    payload.extend(ma.to_le_bytes());
    Some(payload)
}

fn range(pdo: &TriggerPdoInfo) -> Option<(u16, u16, u16)> {
    let min = pdo.min_mv.div_ceil(20).checked_mul(20)?;
    let max = pdo.max_mv / 20 * 20;
    let current = pdo.max_ma / 50 * 50;
    (pdo.kind == TRIGGER_KIND_PPS && min > 0 && min <= max && current >= 50)
        .then_some((min, max, current))
}

fn pps_title(pdo: TriggerPdoInfo) -> String {
    format!(
        "#{}   {:.2}–{:.2} V   /   {:.2} A",
        pdo.index,
        pdo.min_mv as f64 / 1000.,
        pdo.max_mv as f64 / 1000.,
        pdo.max_ma as f64 / 1000.
    )
}

fn control(
    ui: &mut Ui,
    p: Palette,
    label: &str,
    value: &mut u16,
    min: u16,
    max: u16,
    step: u16,
) -> bool {
    let before = *value;
    let mut v = *value as f64 / 1000.;
    ui.horizontal(|ui| {
        ui.label(theme::muted(label, p));
        let edit = DragValue::new(&mut v)
            .speed(step as f64 / 1000.)
            .fixed_decimals(2)
            .range(min as f64 / 1000.0..=max as f64 / 1000.0)
            .suffix(if step == 20 { " V" } else { " A" });
        if ui.add_sized([104., 31.], edit).changed() {
            *value =
                (((v * 1000. / step as f64).round() as u16).saturating_mul(step)).clamp(min, max);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::button(ui, p, "", Some(Icon::Add), *value < max, true) {
                *value = value.saturating_add(step).min(max);
            }
            if theme::button(ui, p, "", Some(Icon::Minus), *value > min, true) {
                *value = value.saturating_sub(step).max(min);
            }
        });
    });
    if max > min {
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 22.), Sense::click_and_drag());
        let line = r.shrink2(vec2(8., 0.));
        if (response.clicked() || response.dragged())
            && let Some(position) = response.interact_pointer_pos()
        {
            let steps = (max - min) / step;
            let fraction = ((position.x - line.left()) / line.width().max(1.)).clamp(0., 1.);
            *value = min + (fraction * f32::from(steps)).round() as u16 * step;
        }
        let x = line.left() + line.width() * f32::from(*value - min) / f32::from(max - min);
        let y = line.center().y;
        let pen = ui.painter();
        pen.hline(line.x_range(), y, Stroke::new(2_f32, p.line));
        pen.hline(line.left()..=x, y, Stroke::new(2_f32, p.accent));
        let fill = if response.hovered() || response.dragged() {
            p.tint
        } else {
            p.paper
        };
        pen.circle(pos2(x, y), 5., fill, Stroke::new(1.8_f32, p.accent));
        response.on_hover_cursor(CursorIcon::ResizeHorizontal);
    }
    before != *value
}

fn options(ui: &mut Ui, p: Palette, label: &str, index: &mut usize, choices: &[&str]) {
    ui.label(theme::muted(label, p));
    if let Some(next) = theme::segments(ui, p, choices, *index, ui.available_width()) {
        *index = next;
    }
    ui.add_space(7.);
}

impl Controls {
    fn submit(&mut self, backend: &Backend, payload: Vec<u8>) {
        self.dirty_at = None;
        backend.send(Command::Trigger(payload));
        self.busy = Some(Instant::now());
    }

    fn enter(&self) -> Vec<u8> {
        vec![
            0,
            self.protocol as u8,
            self.emulation as u8,
            self.sink as u8,
        ]
    }

    pub fn sync(&mut self, ctx: &Context, backend: &Backend, panel: &Panel, visible: bool) {
        if self.generation != panel.generation || !panel.online() {
            self.generation = panel.generation;
            self.reader = Reader::default();
            self.busy = None;
            self.sent = None;
            self.dirty_at = None;
            self.follow = false;
        }
        if !panel.active() || !self.selected.is_some_and(|p| panel.pdos.contains(&p)) {
            self.sent = None;
            self.selected = None;
            self.dirty_at = None;
        }
        if !visible {
            self.dirty_at = None;
        }
        if let Some(start) = self.busy {
            if start.elapsed() > Duration::from_millis(400) {
                self.busy = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(70));
            }
        }
        if let Some(command) = self.reader.poll(panel, Instant::now()) {
            self.submit(backend, command);
        }
        if self.reader.busy() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn read_cable(&mut self, backend: &Backend) {
        let command = self
            .reader
            .begin(&lock(&backend.live).panel, Instant::now());
        if let Some(command) = command {
            self.submit(backend, command);
        }
    }

    pub fn draw(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        backend: &Backend,
        panel: &Panel,
        target: &Target,
    ) -> bool {
        let mut switch_to_auto = false;
        let hid_only = cfg!(windows)
            && target.source != Source::Remote
            && panel.online()
            && panel.info.as_ref().is_some_and(|i| i.mode == 1)
            && panel.cable.current().is_none();
        let busy = self.busy.is_some() || self.reader.busy();
        let state = panel.trigger.as_ref().map_or(0, |s| s.state);
        let opened = matches!(state, 1 | 2 | 4) && !self.reader.temporary();
        ui.horizontal(|ui| {
            ui.label(theme::heading("PD 调压", p));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if opened {
                    if theme::button(ui, p, "退出", Some(Icon::Connect), !busy, false) {
                        self.submit(backend, vec![3]);
                        return;
                    }
                    if theme::button(
                        ui,
                        p,
                        "刷新",
                        Some(Icon::Refresh),
                        panel.active() && !busy,
                        false,
                    ) {
                        self.submit(backend, vec![1]);
                    }
                } else if theme::button(
                    ui,
                    p,
                    "启动",
                    Some(Icon::Connect),
                    panel.online() && !busy,
                    true,
                ) {
                    self.submit(backend, self.enter());
                }
            });
        });
        ui.add_space(7.);
        if !opened {
            options(
                ui,
                p,
                "协议",
                &mut self.protocol,
                &["自动", "PD 3.0", "PD 3.1", "私有 PPS"],
            );
            options(
                ui,
                p,
                "E-Marker 模拟",
                &mut self.emulation,
                &["关闭", "20 V  5 A", "50 V  5 A"],
            );
            options(ui, p, "受端能力", &mut self.sink, &["3 A PPS", "5 A PPS"]);
            if let Some(info) = &panel.trigger
                && state == 3
            {
                ui.colored_label(p.warning, &info.text);
            }
        } else if !panel.active() || panel.pdos.is_empty() {
            ui.label(theme::muted(
                if state == 1 {
                    "正在协商…"
                } else {
                    "等待电源档位"
                },
                p,
            ));
        } else {
            ui.add_enabled_ui(!busy, |ui| {
                if let Some(first) = panel.pdos.iter().find(|pdo| range(pdo).is_some()).copied() {
                    let mut pdo = self.selected.unwrap_or(first);
                    ui.label(theme::muted("PPS 档位", p));
                    for d in panel.pdos.iter().filter(|d| range(d).is_some()) {
                        let (r, hit) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::click());
                        let selected = *d == pdo;
                        if selected || hit.hovered() {
                            ui.painter().rect_filled(r, 5, p.tint);
                        }
                        let color = if selected { p.accent } else { p.ink };
                        ui.painter().circle_stroke(
                            r.left_center() + vec2(14., 0.),
                            5.6,
                            Stroke::new(1.4_f32, color),
                        );
                        if selected {
                            ui.painter()
                                .circle_filled(r.left_center() + vec2(14., 0.), 3., color);
                        }
                        ui.painter().text(
                            r.left_center() + vec2(29., 0.),
                            Align2::LEFT_CENTER,
                            pps_title(*d),
                            theme::display(14.),
                            color,
                        );
                        if hit.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            pdo = *d;
                        }
                    }
                    self.pps(ui, p, backend, pdo);
                    ui.add_space(5.);
                    theme::rule(ui, p);
                }
                if panel.pdos.iter().any(|d| d.kind == 0) {
                    ui.add_space(5.);
                    ui.label(theme::heading("固定档", p));
                    for d in panel.pdos.iter().filter(|d| d.kind == 0) {
                        ui.horizontal(|ui| {
                            ui.label(theme::muted(format!("#{}", d.index), p));
                            ui.label(format!(
                                "{:.2} V    /    {:.2} A",
                                d.max_mv as f64 / 1000.,
                                d.max_ma as f64 / 1000.
                            ));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if theme::action(ui, p, "请求", true)
                                    && let Some(bytes) = request(*d, 0, 0)
                                {
                                    self.submit(backend, bytes);
                                    self.sent = Some((d.index, 0, 0));
                                }
                            });
                        });
                    }
                }
            });
        }
        ui.add_space(9.);
        theme::rule(ui, p);
        ui.add_space(9.);
        ui.horizontal(|ui| {
            ui.label(theme::heading("线缆", p));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.reader.busy() {
                    ui.label(theme::muted("读取中…", p));
                } else if panel.active() && panel.cable.current().is_some() {
                    ui.label(theme::muted("已识别", p));
                } else if hid_only {
                    if target.mode == MeterMode::Hid && !opened && panel.record.is_none() {
                        switch_to_auto =
                            theme::action(ui, p, "切换自动并重连", !busy && !backend.stopping());
                    }
                } else if theme::action(
                    ui,
                    p,
                    "读取 E-Marker",
                    panel.online() && !busy && state != TRIGGER_STATE_OPENING,
                ) {
                    self.read_cable(backend);
                }
            });
        });
        if let Some(volts) = self.reader.remaining_voltage(panel, Instant::now()) {
            ui.colored_label(p.warning, format!("退出后 VBUS 仍为 {volts:.2} V"));
        }
        if let Some(info) = self.reader.result(panel) {
            ui.horizontal(|ui| {
                ui.label(theme::muted(
                    if panel.active() {
                        "当前连接"
                    } else {
                        "上次读取"
                    },
                    p,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::action(ui, p, "线缆详情", true) {
                        crate::gui::cable_view::open(ui.ctx(), info);
                    }
                });
            });
            for (name, value) in info.fields() {
                theme::label(ui, p, name, value);
            }
        } else if hid_only {
            ui.label(theme::muted(
                if target.mode == MeterMode::Auto {
                    "未找到 Vendor 接口，检查 WinUSB 驱动"
                } else if panel.active() || panel.record.is_some() {
                    "结束记录和调压后切换到自动接口"
                } else {
                    "读取 E-Marker 需要 Vendor 接口"
                },
                p,
            ));
        } else if self.reader.failed(panel) && state != TRIGGER_STATE_ERROR {
            let hint = if panel.info.as_ref().is_some_and(|i| i.mode == 1) {
                "未收到线缆报文，请尝试自动接口"
            } else {
                "未收到线缆回复"
            };
            ui.colored_label(p.warning, hint);
        } else if !self.reader.busy() {
            ui.label(theme::muted("未读取", p));
        }
        ui.add_space(10.);
        theme::rule(ui, p);
        ui.add_space(6.);
        ui.collapsing("串口终端", |ui| {
            let ready = panel.active() && !busy;
            let edit = ui.add_enabled(ready, theme::field(&mut self.terminal, "pd cmd=18", p));
            let line = self.terminal.trim();
            let valid = ready
                && (1..=120).contains(&line.len())
                && line.bytes().all(|b| (32..=126).contains(&b));
            if theme::action(ui, p, "发送", valid)
                || (valid && edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
            {
                self.submit(backend, raw(line));
                self.terminal.clear();
            }
            for line in panel.log.iter().rev().take(30) {
                ui.monospace(line);
            }
        });
        switch_to_auto
    }

    fn pps(&mut self, ui: &mut Ui, p: Palette, backend: &Backend, pdo: TriggerPdoInfo) {
        let Some((min, max, ma)) = range(&pdo) else {
            return;
        };
        if self.selected != Some(pdo) {
            self.selected = Some(pdo);
            self.mv = 5000u16.clamp(min, max);
            self.ma = ma;
            self.dirty_at = None;
            self.sent = None;
        }
        ui.add_space(6.);
        let mut changed = control(ui, p, "电压", &mut self.mv, min, max, 20);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            for v in [5, 9, 12, 15, 20] {
                if (min..=max).contains(&(v * 1000))
                    && theme::tab(ui, p, &format!("{v} V"), self.mv == v * 1000)
                {
                    self.mv = v * 1000;
                    changed = true;
                }
            }
        });
        ui.add_space(4.);
        changed |= control(ui, p, "电流", &mut self.ma, 50, ma, 50);
        let target = (pdo.index, self.mv, self.ma);
        let dirty = self.sent != Some(target);
        if changed {
            self.dirty_at = Some(Instant::now());
        }
        let apply = ui
            .horizontal(|ui| {
                if theme::toggle(ui, p, "自动跟调", &mut self.follow) {
                    self.dirty_at = None;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    theme::button(
                        ui,
                        p,
                        if dirty { "应用" } else { "已发送" },
                        None,
                        dirty,
                        true,
                    )
                })
                .inner
            })
            .inner;
        let armed = self.follow
            && self
                .sent
                .is_some_and(|(idx, v, _)| idx == pdo.index && v > 0);
        let auto = armed
            && dirty
            && self
                .dirty_at
                .is_some_and(|t| t.elapsed() >= Duration::from_millis(280))
            && !ui.input(|i| i.pointer.any_down());
        if armed && dirty && self.dirty_at.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        if (apply || auto)
            && ui.is_enabled()
            && let Some(bytes) = request(pdo, self.mv, self.ma)
        {
            self.submit(backend, bytes);
            self.sent = Some(target);
        }
        if let Some((_, v, a)) = self.sent
            && v > 0
        {
            ui.label(theme::muted(
                format!(
                    "已请求   {:.2} V   /   {:.2} A",
                    v as f64 / 1000.,
                    a as f64 / 1000.
                ),
                p,
            ));
        }
    }
}

fn raw(text: &str) -> Vec<u8> {
    let mut bytes = vec![4];
    bytes.extend_from_slice(text.as_bytes());
    bytes
}

fn word(data: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(i..i + 4)?.try_into().ok()?))
}

#[derive(Default)]
pub struct Inspector {
    filter: String,
    hide_crc: bool,
    selected: Option<Arc<PdRecord>>,
}

fn header(row: &PdRecord) -> Option<u16> {
    Some(u16::from_le_bytes(row.raw.get(0..2)?.try_into().ok()?))
}

fn direction(row: &PdRecord) -> &'static str {
    if row.sop != 0 {
        return "线缆";
    }
    match header(row) {
        Some(h) if h & 0x100 != 0 => "源端 → 受端",
        Some(_) => "受端 → 源端",
        _ => "事件",
    }
}

impl Inspector {
    pub fn draw(&mut self, ui: &mut Ui, p: Palette, live: &Shared) -> Option<f64> {
        let mut jump = None;
        let (start, rows) = {
            let state = lock(live);
            let keyword = self.filter.trim().to_lowercase();
            (
                state.history.start,
                state
                    .events
                    .iter()
                    .rev()
                    .filter(|row| !self.hide_crc || !header(row).is_some_and(|h| h & 0xf01f == 1))
                    .filter(|row| {
                        keyword.is_empty()
                            || row.text.to_lowercase().contains(&keyword)
                            || direction(row).contains(&keyword)
                    })
                    .cloned()
                    .collect::<Vec<_>>(),
            )
        };
        ui.horizontal(|ui| {
            ui.add(theme::field(&mut self.filter, "筛选报文", p).desired_width(220.));
            theme::toggle(ui, p, "隐藏 GoodCRC", &mut self.hide_crc);
            ui.label(theme::muted(format!("{} 条", rows.len()), p));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::action(ui, p, "清空", true) {
                    let mut data = lock(live);
                    data.events.clear();
                    data.panel.events = 0;
                    self.selected = None;
                }
            });
        });
        theme::rule(ui, p);
        let height = ui.available_height();
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                vec2((ui.available_width() - 345.).max(380.), height),
                Layout::top_down(Align::Min),
                |ui| {
                    if rows.is_empty() {
                        ui.add_space(24.);
                        ui.label(theme::muted("暂无匹配的报文", p));
                    }
                    ScrollArea::vertical()
                        .id_salt("pd-list")
                        .auto_shrink([false, false])
                        .show_rows(ui, 35., rows.len(), |ui, range| {
                            for i in range {
                                let row = &rows[i];
                                let (rect, hit) = ui.allocate_exact_size(
                                    vec2(ui.available_width(), 35.),
                                    Sense::click(),
                                );
                                let active =
                                    self.selected.as_ref().is_some_and(|s| Arc::ptr_eq(row, s));
                                if active || hit.hovered() {
                                    ui.painter().rect_filled(
                                        rect,
                                        4.,
                                        if active { p.tint } else { p.rail },
                                    );
                                }
                                if hit.clicked() {
                                    self.selected = Some(row.clone());
                                }
                                let pen = ui.painter_at(rect.shrink(2.));
                                let pos = rect.left_center();
                                let t = row.t_ms.saturating_sub(start) as f64 / 1000.;
                                pen.text(
                                    pos + vec2(6., 0.),
                                    Align2::LEFT_CENTER,
                                    format!("{t:.3} s"),
                                    FontId::monospace(12.),
                                    p.muted,
                                );
                                pen.text(
                                    pos + vec2(105., 0.),
                                    Align2::LEFT_CENTER,
                                    direction(row),
                                    FontId::proportional(13.),
                                    p.muted,
                                );
                                pen.text(
                                    pos + vec2(213., 0.),
                                    Align2::LEFT_CENTER,
                                    &row.text,
                                    FontId::proportional(14.),
                                    p.ink,
                                );
                            }
                        });
                },
            );
            ui.separator();
            ui.vertical(|ui| {
                ui.add_space(8.);
                ui.label(theme::heading("报文详情", p));
                if let Some(row) = &self.selected {
                    ui.add_space(6.);
                    if theme::action(ui, p, "在曲线中定位", true) {
                        jump = Some(row.t_ms.saturating_sub(start) as f64 / 1000.);
                    }
                    ScrollArea::vertical().id_salt("details").show(ui, |ui| {
                        ui.label(&row.text);
                        theme::label(
                            ui,
                            p,
                            "路径",
                            match row.sop {
                                0 => "SOP",
                                1 => "SOP'",
                                2 => "SOP''",
                                _ => "其他",
                            },
                        );
                        if let Some(h) = header(row) {
                            theme::label(ui, p, "报文头", format!("0x{h:04X}"));
                            theme::label(ui, p, "Message ID", ((h >> 9) & 7).to_string());
                            theme::label(
                                ui,
                                p,
                                "规范",
                                ["PD 1.0", "PD 2.0", "PD 3.x", "保留"][((h >> 6) & 3) as usize],
                            );
                            theme::label(ui, p, "对象数", ((h >> 12) & 7).to_string());
                            for (i, obj) in row.raw[2..].as_chunks::<4>().0.iter().enumerate() {
                                if let Some(value) = word(obj, 0) {
                                    theme::label(
                                        ui,
                                        p,
                                        &format!("#{}", i + 1),
                                        format!("0x{value:08X}"),
                                    );
                                }
                            }
                        }
                        if let Some(marker) = Identity::decode(row) {
                            if theme::action(ui, p, "线缆详情", true) {
                                crate::gui::cable_view::open(ui.ctx(), marker);
                            }
                            for (k, v) in marker.fields() {
                                theme::label(ui, p, k, v);
                            }
                        }
                        theme::rule(ui, p);
                        ui.monospace(
                            row.raw
                                .iter()
                                .map(|b| format!("{b:02X}"))
                                .collect::<Vec<_>>()
                                .join(" "),
                        );
                    });
                } else {
                    ui.label(theme::muted("点选左侧报文", p));
                }
            });
        });
        jump
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pps_grid_and_limits() {
        let p = TriggerPdoInfo {
            index: 6,
            kind: 1,
            min_mv: 3300,
            max_mv: 11000,
            max_ma: 3000,
        };
        assert_eq!(request(p, 9020, 2950), Some(vec![2, 6, 60, 35, 134, 11]));
        assert_eq!(request(p, 9010, 2950), None);
        assert_eq!(request(p, 11020, 3000), None);
        assert_eq!(request(p, 9020, 3100), None);
        assert_eq!(request(p, 0, 0), None);
    }
}
