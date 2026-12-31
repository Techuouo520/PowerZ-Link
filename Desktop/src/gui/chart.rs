use eframe::egui::*;
use egui_plot::{Line, Plot, PlotBounds, VLine};

use crate::gui::backend::{Shared, lock};
use crate::gui::history::{Bin, History, values};
use crate::gui::theme::{self, Palette};

#[derive(Clone, Copy)]
pub struct Range {
    pub span: f64,
    pub end: Option<f64>,
}

impl Default for Range {
    fn default() -> Self {
        Self {
            span: 30.0,
            end: None,
        }
    }
}

impl Range {
    fn bounds(self, duration: f64) -> (f64, f64) {
        let d = duration.max(0.1);
        let width = if self.span == 0.0 {
            d
        } else {
            self.span.min(d).max(0.1)
        };
        let end = self.end.unwrap_or(d).clamp(width, d);
        (end - width, end)
    }

    fn zoom(&mut self, d: f64, pivot: f64, factor: f64, minimum: f64) {
        let (left, right) = self.bounds(d);
        let rel = ((pivot - left) / (right - left)).clamp(0., 1.);
        let limit = minimum.min(right - left).max(0.1);
        let span = ((right - left) * factor).clamp(limit, d.max(0.1));
        if (span - (right - left)).abs() < 1e-9 {
            return;
        }
        self.span = span;
        self.end = Some((pivot + self.span * (1.0 - rel)).clamp(self.span, d.max(self.span)));
    }

    fn pause(&mut self, duration: f64) {
        let (left, right) = self.bounds(duration);
        self.span = right - left;
        self.end = Some(right);
    }

    fn pan_to(&mut self, history: &History, center: f64) {
        let duration = history.duration();
        let center = center.clamp(0., duration);
        if self.span > 0. {
            self.span = self.span.max(history.minimum_span(center));
        }
        self.move_to(duration, center);
    }

    fn move_to(&mut self, duration: f64, center: f64) {
        let (left, right) = self.bounds(duration);
        let width = right - left;
        self.span = width;
        self.end = Some((center + width / 2.).clamp(width, duration.max(width)));
    }
}

#[derive(Default)]
pub struct Chart {
    pub range: Range,
    pub a: Option<f64>,
    pub b: Option<f64>,
    hover: Option<f64>,
    grab_offset: f64,
    dragging: Option<bool>,
    last_click: Option<Pos2>,
    copied: Option<std::time::Instant>,
}

pub fn clock(sec: f64) -> String {
    let seconds = sec.max(0.) as u64;
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn limits(bins: &[Bin], index: usize, reverse: bool) -> (f64, f64) {
    if bins.is_empty() {
        return (0., 1.);
    }
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    for b in bins {
        min = min.min(b.low[index]);
        max = max.max(b.high[index]);
    }
    if index == 1 && reverse {
        (min, max) = (-max, -min);
    }
    let padding = if max - min < 1e-9 {
        (max.abs() * 0.05).max(0.001)
    } else {
        (max - min) * 0.1
    };
    let min = if min >= 0. {
        (min - padding).max(0.)
    } else {
        min - padding
    };
    (min, max + padding)
}

fn unit(index: usize, lo: f64, hi: f64) -> (f64, &'static str) {
    let scale = lo.abs().max(hi.abs());
    if scale < 0.001 {
        (1e6, ["µV", "µA", "µW"][index])
    } else if scale < 0.1 {
        (1e3, ["mV", "mA", "mW"][index])
    } else {
        (1., ["V", "A", "W"][index])
    }
}

fn fmt_value(v: f64, i: usize, scale: f64) -> String {
    let digits = if i == 2 {
        2
    } else if scale == 1e6 {
        0
    } else {
        3
    };
    let v = if v.abs() < 0.5 * 10f64.powi(-(digits as i32)) {
        0.
    } else {
        v
    };
    format!("{v:.digits$}")
}

pub fn metrics(ui: &mut Ui, p: Palette, reading: Option<[f64; 3]>, reverse: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let font_size = (rect.width() / 19.).clamp(27., 42.);
    for (column, index) in [0, 1, 2].into_iter().enumerate() {
        let x = rect.left() + column as f32 * rect.width() / 3.;
        painter.text(
            pos2(x, rect.top() + 4.),
            Align2::LEFT_TOP,
            ["电压", "电流", "功率"][index],
            FontId::proportional(14.),
            p.muted,
        );
        let (factor, suffix) = reading.map_or((1., ["V", "A", "W"][index]), |r| {
            let value = r[index].abs();
            if value == 0. {
                (1., ["V", "A", "W"][index])
            } else {
                unit(index, value, value)
            }
        });
        let text = reading
            .map(|values| {
                fmt_value(
                    if index == 1 && reverse {
                        -values[index] * factor
                    } else {
                        values[index] * factor
                    },
                    index,
                    factor,
                )
            })
            .unwrap_or_else(|| "—".into());
        let pos = pos2(x, rect.top() + 31.);
        let font_size = font_size.min((rect.width() / 3. - 39.) / (text.len() as f32 * 0.56));
        let number = painter.text(
            pos,
            Align2::LEFT_TOP,
            &text,
            theme::display(font_size),
            p.ink,
        );
        painter.text(
            pos2(number.right() + 7., pos.y + font_size * 0.84),
            Align2::LEFT_CENTER,
            suffix,
            FontId::proportional(17.),
            p.muted,
        );
    }
}

fn draw_grid(ui: &Ui, p: Palette, grid: Rect, lo: f64, hi: f64) {
    let raw = (hi - lo) / (grid.height() as f64 / 30.).clamp(2.5, 5.);
    let unit = 10f64.powf(raw.log10().floor());
    let step = [1., 2., 2.5, 5., 10.]
        .into_iter()
        .map(|x| x * unit)
        .find(|x| *x >= raw)
        .unwrap_or(raw);
    let digits = (0..=7)
        .find(|&n| {
            let scaled = step * 10f64.powi(n);
            (scaled - scaled.round()).abs() < 1e-6
        })
        .unwrap_or(7) as usize;
    let first = (lo / step).ceil();
    let pen = ui.painter();
    for tick in 0..=5 {
        let y = (first + tick as f64) * step;
        if y > hi {
            break;
        }
        let pos = grid.bottom() - ((y - lo) / (hi - lo)) as f32 * grid.height();
        pen.hline(grid.x_range(), pos, Stroke::new(1_f32, p.line));
        pen.text(
            pos2(
                grid.left() - 8.,
                pos.clamp(grid.top() + 6., grid.bottom() - 6.),
            ),
            Align2::RIGHT_CENTER,
            format!("{y:.digits$}"),
            FontId::monospace(11.5),
            p.muted,
        );
    }
}

impl Chart {
    pub fn seek(&mut self, time: f64, duration: f64) {
        self.range.span = 10.;
        self.range.move_to(duration, time);
        self.a = Some(time);
        self.b = None;
    }

    fn controls(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        d: f64,
        playback: bool,
        expanded: bool,
    ) -> bool {
        let mut export = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            for (label, secs) in [
                ("10 秒", 10.),
                ("30 秒", 30.),
                ("1 分", 60.),
                ("5 分", 300.),
                ("全部", 0.),
            ] {
                if theme::tab(ui, p, label, self.range.span == secs) {
                    let (a, b) = self.range.bounds(d);
                    self.range.span = secs;
                    if self.range.end.is_some() && secs != 0.0 {
                        self.range.move_to(d, (a + b) / 2.);
                    }
                    if secs == 0. {
                        self.range.end = None;
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if expanded {
                    let label = if self.a.is_some() && self.b.is_some() {
                        "导出 A–B CSV"
                    } else {
                        "导出视窗 CSV"
                    };
                    export = theme::button(ui, p, label, None, true, true);
                    ui.add_space(6.);
                }
                if self.range.end.is_some() {
                    if theme::action(ui, p, if playback { "全程" } else { "回到实时" }, true)
                    {
                        self.range = if playback {
                            Range {
                                span: 0.,
                                end: None,
                            }
                        } else {
                            Range::default()
                        };
                        self.a = None;
                        self.b = None;
                    }
                } else if !playback && theme::action(ui, p, "暂停视图", d > 0.) {
                    self.range.pause(d);
                }
                if expanded
                    && let Some((a, b)) = self.a.zip(self.b)
                    && theme::action(ui, p, "放大选段", (a - b).abs() > 0.)
                {
                    self.range.span = ((b - a).abs() * 1.1).max(0.1);
                    self.range.move_to(d, (a + b) / 2.);
                }
                if self.a.is_some() && theme::action(ui, p, "清除游标", true) {
                    self.a = None;
                    self.b = None;
                }
            });
        });
        export
    }

    pub fn draw(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        live: &Shared,
        reverse: bool,
        playback: bool,
        expanded: bool,
    ) -> Option<(f64, f64)> {
        let (d, latest) = {
            let state = lock(live);
            (state.history.duration(), state.history.latest().map(values))
        };
        if !expanded {
            metrics(ui, p, latest.filter(|_| !playback), reverse);
            theme::rule(ui, p);
        }
        if latest.is_none() {
            let height = ui.available_height();
            ui.add_space((height * 0.31).max(12.));
            ui.vertical_centered(|ui| {
                ui.heading(theme::heading("等待仪表数据", p));
            });
            return None;
        }
        let export = self.controls(ui, p, d, playback, expanded);
        let (left, right) = self.range.bounds(d);
        let cols = ui.available_width().max(100.) as usize;
        let (bins, overview, probe, stats, total, selection) = {
            let model = lock(live);
            let h = &model.history;
            let selected = self
                .hover
                .or(self.b)
                .or(self.a)
                .filter(|x| (*x >= left) && (*x <= right));
            (
                h.trace(left, right, cols.saturating_sub(57)),
                h.plot(0., d.max(0.1), cols.min(500)),
                selected
                    .and_then(|t| h.nearest(t))
                    .filter(|b| (left..=right).contains(&b.time)),
                h.stats,
                h.totals,
                self.a
                    .zip(self.b)
                    .and_then(|(a, b)| h.nearest(a).zip(h.nearest(b))),
            )
        };
        let readout = probe.map(|bin| bin.avg).or_else(|| {
            if self.range.end.is_none() {
                latest
            } else {
                bins.iter()
                    .rev()
                    .find(|b| (left..=right).contains(&b.time))
                    .map(|b| b.avg)
            }
        });
        let reserve = if expanded { 126. } else { 82. };
        let height = ((ui.available_height() - reserve) / 3.0 - 30.0).max(61.);
        let mut hovered = None;
        for (i, name) in ["电压", "电流", "功率"].iter().enumerate() {
            let (lo, hi) = limits(&bins, i, reverse);
            let (scale, suffix) = unit(i, lo, hi);
            let sign = if i == 1 && reverse { -1. } else { 1. };
            let color = if i == 2 { p.accent } else { p.ink };
            let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.), Sense::hover());
            ui.painter().text(
                head.left_center(),
                Align2::LEFT_CENTER,
                name,
                theme::display(14.),
                color,
            );
            let caption = readout
                .map(|v| {
                    let value = v[i] * sign * scale;
                    if right - left < 6. && probe.is_some() && scale == 1. {
                        format!("{value:.6} {suffix}")
                    } else {
                        format!("{} {suffix}", fmt_value(value, i, scale))
                    }
                })
                .unwrap_or_else(|| "—".into());
            ui.painter().text(
                head.right_center(),
                Align2::RIGHT_CENTER,
                caption,
                theme::display(15.),
                color,
            );
            let line: Vec<[f64; 2]> = bins
                .iter()
                .map(|b| [b.time, b.avg[i] * sign * scale])
                .collect();
            let (area, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            let grid = Rect::from_min_max(area.min + vec2(57., 0.), area.max);
            let screen_x =
                |time: f64| grid.left() + ((time - left) / (right - left)) as f32 * grid.width();
            if let Some((a, b)) = self.a.zip(self.b) {
                let start = screen_x(a.min(b).clamp(left, right));
                let end = screen_x(a.max(b).clamp(left, right));
                if end > start {
                    let selected = Rect::from_x_y_ranges(start..=end, grid.y_range());
                    ui.painter()
                        .rect_filled(selected, 0., p.accent.gamma_multiply(0.055));
                }
            }
            if i == 0 {
                for (name, marker) in [("A", self.a), ("B", self.b)] {
                    if let Some(t) = marker.filter(|t| *t >= left && *t <= right) {
                        let x = screen_x(t);
                        if x < grid.right() - 96. {
                            ui.painter().text(
                                pos2(x, head.center().y),
                                Align2::CENTER_CENTER,
                                name,
                                theme::display(12.),
                                p.accent,
                            );
                        }
                    }
                }
            }
            draw_grid(ui, p, grid, lo * scale, hi * scale);
            let mut graph = ui.new_child(
                UiBuilder::new()
                    .id_salt(("plot", i))
                    .max_rect(grid)
                    .layout(Layout::top_down(Align::Min)),
            );
            let response = Plot::new(("powerz", expanded, i))
                .height(height)
                .width(grid.width())
                .allow_scroll(false)
                .allow_zoom(false)
                .allow_drag(false)
                .allow_boxed_zoom(false)
                .allow_double_click_reset(false)
                .show_x(false)
                .show_y(false)
                .show_axes(false)
                .show_background(false)
                .show_grid(false)
                .show(&mut graph, |plot| {
                    plot.set_plot_bounds(PlotBounds::from_min_max(
                        [left, lo * scale],
                        [right, hi * scale],
                    ));
                    if line.len() > 1 {
                        plot.line(Line::new(*name, line).color(color).width(1.55_f32));
                    }
                    for (key, x) in [("A", self.a), ("B", self.b), ("", self.hover)] {
                        if let Some(x) = x.filter(|x| *x >= left && *x <= right) {
                            plot.vline(
                                VLine::new(key, x)
                                    .color(if key.is_empty() { p.faint } else { p.accent })
                                    .width(1.0_f32),
                            );
                        }
                    }
                });
            let rect = *response.transform.frame();
            let plot_painter = ui.painter_at(rect);
            let transform = |x, y| {
                response
                    .transform
                    .position_from_point(&egui_plot::PlotPoint::new(x, y))
            };
            for bin in &bins {
                if bin.high[i] != bin.low[i] {
                    plot_painter.line_segment(
                        [
                            transform(bin.time, bin.low[i] * sign * scale),
                            transform(bin.time, bin.high[i] * sign * scale),
                        ],
                        Stroke::new(1.0_f32, color.gamma_multiply(0.38)),
                    );
                }
            }
            if let Some(bin) = probe {
                plot_painter.circle_filled(
                    transform(bin.time, bin.avg[i] * sign * scale),
                    3.0,
                    p.accent,
                );
            }
            let hit = &response.response;
            if hit.hovered()
                && let Some(pos) = ui
                    .ctx()
                    .pointer_hover_pos()
                    .filter(|pos| rect.contains(*pos))
            {
                let t = response
                    .transform
                    .value_from_position(pos)
                    .x
                    .clamp(left, right);
                let snap = lock(live)
                    .history
                    .nearest(t)
                    .map(|b| b.time)
                    .filter(|x| (left..=right).contains(x))
                    .or_else(|| {
                        bins.iter()
                            .filter(|b| (left..=right).contains(&b.time))
                            .min_by(|a, b| (a.time - t).abs().total_cmp(&(b.time - t).abs()))
                            .map(|b| b.time)
                    });
                hovered = snap;
                let near = [self.a, self.b]
                    .into_iter()
                    .flatten()
                    .any(|x| (screen_x(x) - pos.x).abs() < 9.);
                ui.ctx().set_cursor_icon(if near {
                    CursorIcon::ResizeHorizontal
                } else {
                    CursorIcon::Crosshair
                });
                let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                if scroll.abs() > 0.01 {
                    let minimum = lock(live).history.minimum_span(t);
                    self.range
                        .zoom(d, t, (-scroll as f64 * 0.006).exp(), minimum);
                }
                if hit.double_clicked()
                    && self
                        .last_click
                        .is_some_and(|previous| previous.distance(pos) < 6.)
                {
                    self.last_click = None;
                    self.range = Range {
                        span: if playback { 0. } else { 30. },
                        end: None,
                    };
                    self.a = None;
                    self.b = None;
                } else if hit.clicked()
                    && let Some(t) = snap
                {
                    self.last_click = Some(pos);
                    self.range.pause(d);
                    if self.a.is_some() && self.b.is_none() {
                        self.b = Some(t);
                    } else {
                        self.a = Some(t);
                        self.b = None;
                    }
                }
            }
            if hit.drag_started() {
                self.dragging = ui
                    .input(|input| input.pointer.press_origin())
                    .and_then(|pos| {
                        [(true, self.a), (false, self.b)]
                            .into_iter()
                            .filter_map(|(key, t)| {
                                t.map(|time| (key, (screen_x(time) - pos.x).abs()))
                            })
                            .filter(|(_, dist)| *dist < 9.)
                            .min_by(|a, b| a.1.total_cmp(&b.1))
                            .map(|p| p.0)
                    });
            }
            if hit.drag_stopped() {
                self.dragging = None;
            }
            if hit.dragged()
                && let Some(is_a) = self.dragging
            {
                if let Some(pos) = hit.interact_pointer_pos() {
                    let t = response
                        .transform
                        .value_from_position(pos)
                        .x
                        .clamp(left, right);
                    if let Some(sample) = lock(live).history.nearest(t) {
                        let marker = if is_a { &mut self.a } else { &mut self.b };
                        *marker = Some(sample.time);
                        hovered = *marker;
                    }
                }
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            } else if hit.dragged() {
                let dx = hit.drag_delta().x as f64;
                self.range.pan_to(
                    &lock(live).history,
                    (left + right) * 0.5 - dx * (right - left) / rect.width().max(1.) as f64,
                );
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            }
        }
        if self.hover != hovered {
            self.hover = hovered;
            ui.ctx().request_repaint();
        }
        let (axis, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.), Sense::hover());
        for (frac, align) in [
            (0., Align2::LEFT_CENTER),
            (0.5, Align2::CENTER_CENTER),
            (1., Align2::RIGHT_CENTER),
        ] {
            let t = left + (right - left) * frac;
            let x = axis.left() + 57. + (axis.width() - 57.) * frac as f32;
            ui.painter().text(
                pos2(x, axis.center().y),
                align,
                if right - left < 6. {
                    format!("{t:.3} s")
                } else {
                    clock(t)
                },
                FontId::monospace(11.),
                p.muted,
            );
        }
        let (strip, hot) =
            ui.allocate_exact_size(vec2(ui.available_width(), 29.), Sense::click_and_drag());
        ui.painter().rect_filled(strip, 2., p.rail);
        if !overview.is_empty() && d > 0. {
            let (min, max) = limits(&overview, 2, false);
            let map = |t: f64| strip.left() + strip.width() * (t / d).clamp(0., 1.) as f32;
            let points: Vec<_> = overview
                .iter()
                .map(|b| {
                    pos2(
                        map(b.time),
                        strip.bottom() - strip.height() * ((b.avg[2] - min) / (max - min)) as f32,
                    )
                })
                .collect();
            if points.len() > 1 {
                ui.painter()
                    .add(Shape::line(points, Stroke::new(1.0_f32, p.faint)));
            }
            let view = Rect::from_x_y_ranges(map(left)..=map(right), strip.y_range());
            let grip = view
                .expand2(vec2(((8. - view.width()) / 2.).max(0.), 0.))
                .intersect(strip);
            ui.painter().rect(
                view,
                2.,
                p.accent.gamma_multiply(0.09),
                Stroke::new(1.0_f32, p.accent),
                StrokeKind::Inside,
            );
            if (hot.clicked() || hot.dragged())
                && let Some(pos) = hot.interact_pointer_pos()
            {
                let seconds = |x: f32| ((x - strip.left()) / strip.width()) as f64 * d;
                if hot.drag_started() || hot.clicked() {
                    let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
                    self.grab_offset = if hot.drag_started() && grip.contains(start) {
                        (left + right) * 0.5 - seconds(start.x)
                    } else {
                        0.
                    };
                }
                self.range
                    .pan_to(&lock(live).history, seconds(pos.x) + self.grab_offset);
            }
        }
        let cursor = if hot.dragged() {
            CursorIcon::Grabbing
        } else {
            CursorIcon::Grab
        };
        hot.on_hover_cursor(cursor);
        let summary = match (self.a, self.b) {
            (Some(a), Some(b)) => {
                let model = lock(live);
                match (model.history.nearest(a), model.history.nearest(b)) {
                    (Some(a), Some(b)) => format!(
                        "A  {:.3} s     B  {:.3} s      Δt  {:.3} s      ΔV  {:+.3} V      ΔI  {:+.3} A      ΔP  {:+.2} W",
                        a.time,
                        b.time,
                        b.time - a.time,
                        b.avg[0] - a.avg[0],
                        (b.avg[1] - a.avg[1]) * if reverse { -1. } else { 1. },
                        b.avg[2] - a.avg[2]
                    ),
                    _ => String::new(),
                }
            }
            (Some(a), _) => match self.hover {
                Some(t) if (t - a).abs() > 0.0005 => {
                    format!("A  {a:.3} s     当前  {t:.3} s     Δt  {:+.3} s", t - a)
                }
                _ => format!("A  {a:.3} s     点击第二点测量差值"),
            },
            _ if probe.is_some() => probe
                .map(|b| {
                    format!(
                        "{:.3} s    {}",
                        b.time,
                        if b.count > 1 {
                            "区间均值"
                        } else {
                            "采样点"
                        }
                    )
                })
                .unwrap_or_default(),
            _ => {
                if d > 0. {
                    "滚轮缩放    拖动回看    点击设置 A / B 游标".into()
                } else {
                    "等待读数".into()
                }
            }
        };
        ui.label(theme::muted(&summary, p));
        let mut window = (left, right.min(d));
        if expanded && let Some(stats) = stats {
            let (scope, energy, elapsed, extra) = if let Some((a, b)) = selection {
                let start = a.time.min(b.time);
                let end = a.time.max(b.time);
                window = (start, end);
                let label = if a.count > 1 || b.count > 1 {
                    "A–B 约值"
                } else {
                    "A–B"
                };
                (
                    label,
                    a.totals.between(b.totals),
                    end - start,
                    format!("有效  {:.3} s", a.totals.between(b.totals).seconds),
                )
            } else {
                (
                    "全程",
                    total,
                    d,
                    format!(
                        "峰值  {:.2} W     最低  {:.2} W",
                        stats.high[2], stats.low[2]
                    ),
                )
            };
            let average = if energy.seconds > 0. {
                format!("{:.3} W", energy.wh * 3600. / energy.seconds)
            } else {
                "—".to_owned()
            };
            let gap = if elapsed - energy.seconds > 0.001 {
                " · 含缺口"
            } else {
                ""
            };
            let line = format!(
                "{scope}{gap}      {:.4} Wh      {:.2} mAh      均功率  {average}      {extra}",
                energy.wh, energy.mah
            );
            ui.horizontal(|ui| {
                ui.label(RichText::new(&line).font(theme::display(13.)).color(p.ink))
                    .on_hover_text("按采样时间累计电流和功率的绝对值。断连及超过 2 秒的间隔不计。");
                ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                    if self.copied.is_some_and(|at|at.elapsed().as_secs_f32()<1.0) {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                        ui.label(theme::muted("已复制",p));
                    } else if theme::action(ui,p,"复制统计",true) {
                        let mut report=format!("{scope}\t{:.3}–{:.3} s\n电量\t{:.6} mAh\n能量\t{:.8} Wh\n有效时长\t{:.3} s\n平均功率\t{average}",if selection.is_some(){window.0}else{0.}, if selection.is_some(){window.1}else{d},energy.mah,energy.wh,energy.seconds);
                        if selection.is_some(){report.push_str(&format!("\n{summary}"));}else{report.push_str(&format!("\n{extra}"));}
                        ui.ctx().copy_text(report);
                        self.copied=Some(std::time::Instant::now());
                    }
                });
            });
        }
        export.then_some(window)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_freezes_even_before_the_first_window_fills() {
        for span in [0., 30.] {
            let mut range = Range { span, end: None };
            range.pause(3.);
            assert_eq!(range.bounds(33.), (0., 3.));
        }
    }

    #[test]
    fn pan_from_high_speed_to_sparse_data_keeps_samples_in_view() {
        let mut h = History::default();
        for n in 0..200 {
            let t_ms = if n < 100 { n * 500 } else { 50000 + n - 100 };
            h.push(powerz_link::protocol::Sample {
                t_ms,
                vbus_uv: 5_000_000,
                ibus_ua: 1000,
                flags: 0,
            });
        }
        let mut range = Range {
            span: 0.1,
            end: None,
        };
        range.pan_to(&h, 12.75);
        let (l, r) = range.bounds(h.duration());
        assert_eq!((l, r), (7.75, 17.75));
        assert_eq!(h.plot(l, r, 1024).len(), 20);
    }

    #[test]
    fn zoom_limit_preserves_anchor_and_allows_zooming_back_out() {
        let mut range = Range::default();
        range.zoom(180., 165., 0.0001, 0.4);
        assert_eq!(range.span, 0.4);
        let start = range.bounds(180.);
        assert!((start.0 - 164.8).abs() < 1e-9 && (start.1 - 165.2).abs() < 1e-9);
        range.zoom(180., 165., 0.2, 0.4);
        assert_eq!(range.bounds(180.), start);
        range.zoom(180., 165., 2., 0.4);
        assert!((range.span - 0.8).abs() < 1e-9);
    }

    #[test]
    fn zoom_keeps_pointer_time() {
        let mut range = Range::default();
        range.zoom(60.0, 40.0, 0.5, 0.4);
        assert_eq!(range.bounds(60.), (35., 50.));
        range.move_to(60., 0.);
        assert_eq!(range.bounds(60.), (0., 15.));
    }
}
