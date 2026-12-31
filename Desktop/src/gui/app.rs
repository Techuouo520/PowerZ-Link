use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui::*;
use powerz_link::config::{MeterMode, rate_hz};

use crate::gui::backend::{Backend, Command, Source, Target, lock};
use crate::gui::chart::{self, Chart};
use crate::gui::fleet::{Fleet, Station};
use crate::gui::history::values;
use crate::gui::pd::Inspector;
use crate::gui::record::StopRule;
use crate::gui::theme::{self, Icon, Palette};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Monitor,
    Trends,
    Messages,
    Files,
}

const PAGES: [(Page, &str, Icon); 4] = [
    (Page::Monitor, "测量", Icon::Pulse),
    (Page::Trends, "曲线分析", Icon::Graph),
    (Page::Messages, "PD 报文", Icon::Protocol),
    (Page::Files, "记录", Icon::File),
];

enum Intent {
    Select(usize),
    Connect(usize),
    Disconnect(usize),
    Restart(usize),
    Remove(usize),
    Refresh,
    Add,
    Open,
}

pub struct Desktop {
    fleet: Fleet,
    library: Backend,
    playback: Option<PathBuf>,
    file_chart: Chart,
    file_messages: Inspector,
    files: Vec<PathBuf>,
    stop_rule: StopRule,
    dark: bool,
    page: Page,
    setup: bool,
    add: bool,
    ip: String,
    port: String,
    serial: String,
    error: String,
    confirm: Option<Intent>,
}

fn prefs_path() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    directories::ProjectDirs::from("com", "PowerZ", "PowerZ Link")
        .map(|d| d.config_dir().join("desktop.conf"))
}

impl Desktop {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        recording: Option<PathBuf>,
    ) -> std::io::Result<Self> {
        let ctx = &cc.egui_ctx;
        theme::fonts(ctx);
        let mut fleet = Fleet::new(ctx.clone())?;
        let mut dark = false;
        let mut files = Vec::new();
        let mut stop_rule = StopRule::default();
        if let Some(path) = prefs_path()
            && let Ok(text) = fs::read_to_string(path)
        {
            let mut old = Target::default();
            let mut legacy = false;
            let mut reverse = false;
            for (k, v) in text.lines().filter_map(|line| line.split_once('=')) {
                match k {
                    "dark" => dark = v == "true",
                    "stop" => stop_rule = StopRule::restore(v).unwrap_or_default(),
                    "auto" => fleet.auto = v == "true",
                    "last" => fleet.last = v.to_owned(),
                    "device" => fleet.restore(v),
                    "file" => files.push(PathBuf::from(v)),
                    "source" => {
                        legacy = true;
                        if v == "Remote" {
                            old.source = Source::Remote;
                        }
                    }
                    "serial" => old.serial = v.to_owned(),
                    "reverse" => reverse = v == "true",
                    "port" => old.port = v.parse().unwrap_or(47820),
                    "host" => old.host = v.to_owned(),
                    "rate" => old.rate = v.parse().ok().filter(|n| *n <= 3).unwrap_or(2),
                    "mode" => {
                        old.mode = match v {
                            "Hid" => MeterMode::Hid,
                            "Vendor" => MeterMode::Vendor,
                            _ => MeterMode::Auto,
                        }
                    }
                    _ => {}
                }
            }
            if legacy && (old.source == Source::Remote || !old.serial.is_empty()) {
                fleet.last = old.key();
                let i = fleet.add(old, String::new());
                fleet.devices[i].saved = true;
                fleet.devices[i].reverse = reverse;
            }
        }
        let mut library = fleet.reader();
        if let Some(path) = recording {
            library.open(path);
            fleet.suppress_auto();
        }
        fleet.refresh();
        Palette::new(dark).apply(ctx, dark);
        Ok(Self {
            fleet,
            library,
            playback: None,
            file_chart: Chart::default(),
            file_messages: Inspector::default(),
            files,
            stop_rule,
            dark,
            page: Page::Monitor,
            setup: false,
            add: false,
            ip: String::new(),
            port: "47820".into(),
            serial: String::new(),
            error: String::new(),
            confirm: None,
        })
    }

    fn save_pref(&mut self) {
        let Some(path) = prefs_path() else {
            return;
        };
        let mut text = format!(
            "dark={}\nauto={}\nlast={}\n",
            self.dark, self.fleet.auto, self.fleet.last
        );
        text.push_str(&format!("stop={}\n", self.stop_rule.setting()));
        for s in self.fleet.devices.iter().filter(|s| s.saved) {
            text.push_str(&format!("device={}\n", s.persist()));
        }
        for file in &self.files {
            text.push_str(&format!("file={}\n", file.display()));
        }
        if let Some(parent) = path.parent()
            && let Err(e) = fs::create_dir_all(parent).and_then(|()| fs::write(&path, text))
        {
            self.error = format!("设置未保存：{e}");
        }
    }

    fn go(&mut self, page: Page) {
        if self.setup {
            self.toggle_settings();
        }
        self.page = page;
        self.add = false;
    }

    fn toggle_settings(&mut self) {
        self.setup = !self.setup;
        if !self.setup {
            self.save_pref();
        }
    }

    fn back(&mut self) {
        if self.confirm.take().is_some() {
            return;
        }
        if self.setup {
            self.toggle_settings();
        } else if self.add {
            self.add = false;
        } else {
            self.leave_playback();
        }
    }

    fn remember_file(&mut self, file: PathBuf) {
        if self.files.first() == Some(&file) {
            return;
        }
        self.files.retain(|p| p != &file);
        self.files.insert(0, file);
        self.files.truncate(12);
        self.save_pref();
    }

    fn leave_playback(&mut self) {
        self.library.opened = None;
        self.playback = None;
        self.go(Page::Monitor);
    }

    fn act(&mut self, action: Intent, force: bool) {
        self.error.clear();
        match action {
            Intent::Select(i) | Intent::Connect(i) => {
                let connect = matches!(action, Intent::Connect(_));
                if self.playback.is_some()
                    || self.add
                    || !matches!(self.page, Page::Monitor | Page::Trends | Page::Messages)
                {
                    self.leave_playback();
                }
                self.fleet.focus(i, connect);
                if connect {
                    self.fleet.devices[i].saved = true;
                }
                self.save_pref();
            }
            Intent::Restart(i) | Intent::Disconnect(i) => {
                let station = &mut self.fleet.devices[i];
                let sensitive = {
                    let model = lock(&station.backend.live);
                    model.panel.record.is_some()
                        || model.panel.active()
                        || model.panel.trigger.as_ref().is_some_and(|s| s.state == 1)
                };
                if sensitive && !force {
                    self.confirm = Some(action);
                    return;
                }
                if matches!(action, Intent::Restart(_)) {
                    station.restart();
                } else {
                    station.stop();
                }
            }
            Intent::Remove(i) => {
                self.fleet.remove(i);
                self.save_pref();
            }
            Intent::Add => {
                if self.setup {
                    self.toggle_settings();
                }
                self.add = !self.add;
                self.fleet.suppress_auto();
                if self.add {
                    self.fleet.refresh();
                }
            }
            Intent::Refresh => self.fleet.refresh(),
            Intent::Open => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("PowerZ Link", &["pzl"])
                    .pick_file()
                {
                    self.library.open(path);
                }
            }
        }
    }

    fn header(&mut self, ctx: &Context, p: Palette, rail: f32) {
        TopBottomPanel::top("title")
            .exact_height(58.)
            .frame(Frame::NONE.fill(p.paper))
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                let drag = ui.interact(
                    rect.shrink(7.),
                    ui.id().with("window-drag"),
                    Sense::click_and_drag(),
                );
                if drag.double_clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(
                        !ctx.input(|i| i.viewport().maximized.unwrap_or(false)),
                    ));
                } else if drag.drag_started() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                let mut brand = rect;
                brand.max.x = rail;
                ui.painter().rect_filled(brand, 0., p.rail);
                ui.painter()
                    .vline(rail, rect.y_range(), Stroke::new(1_f32, p.line));
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(rect.shrink2(vec2(18., 0.)))
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        theme::brand(ui, p);
                        ui.add_space((rail - ui.cursor().left() + 20.).max(2.));
                        ui.spacing_mut().item_spacing.x =
                            if rect.width() < 1100. { 6. } else { 16. };
                        let mut indicator = None;
                        for (page, label, icon) in PAGES {
                            let selected = page == self.page
                                && !self.add
                                && (self.fleet.current.is_some()
                                    || self.playback.is_some()
                                    || page == Page::Files);
                            let width = if page == Page::Messages || page == Page::Trends {
                                105.
                            } else {
                                78.
                            };
                            let (r, resp) =
                                ui.allocate_exact_size(vec2(width, 54.), Sense::click());
                            if selected {
                                indicator = Some((r.center().x, width * 0.45));
                            }
                            let fg = if selected && !self.setup {
                                p.accent
                            } else if resp.hovered() {
                                p.ink
                            } else {
                                p.muted
                            };
                            theme::icon(ui.painter(), r.left_center() + vec2(14., 0.), icon, fg);
                            ui.painter().text(
                                r.left_center() + vec2(31., 0.),
                                Align2::LEFT_CENTER,
                                label,
                                theme::display(15.),
                                fg,
                            );
                            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                if page == Page::Monitor {
                                    self.leave_playback();
                                } else {
                                    self.go(page);
                                }
                            }
                        }
                        if let Some((center, half)) = indicator {
                            let x = theme::motion(ctx, "tab-center", center, 0.205);
                            let half = theme::motion(ctx, "tab-half", half, 0.18);
                            let reveal = theme::motion(
                                ctx,
                                "tab-reveal",
                                if self.setup { 0. } else { 1. },
                                0.15,
                            );
                            if reveal > 0. {
                                ui.painter().hline(
                                    x - half * reveal..=x + half * reveal,
                                    rect.bottom() - 1.5,
                                    Stroke::new(2_f32, p.accent.gamma_multiply(reveal)),
                                );
                            }
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            theme::window_buttons(ui, p);
                            ui.add_space(12.);
                            let (text, icon) = if self.setup {
                                ("返回", Icon::Left)
                            } else {
                                ("设置", Icon::Settings)
                            };
                            if theme::button(ui, p, text, Some(icon), true, false) {
                                self.toggle_settings();
                            }
                        });
                    },
                );
                ui.painter().hline(
                    rect.x_range(),
                    rect.bottom() - 0.5,
                    Stroke::new(1_f32, p.line),
                );
            });
    }

    fn instruments(&mut self, ctx: &Context, p: Palette, width: f32) {
        let mut intent = None;
        SidePanel::left("instruments")
            .exact_width(width)
            .resizable(false)
            .frame(Frame::NONE.fill(p.rail))
            .show(ctx, |ui| {
                let bounds = ui.max_rect();
                ui.painter()
                    .vline(bounds.right(), bounds.y_range(), Stroke::new(1_f32, p.line));
                let mut panel =
                    ui.new_child(UiBuilder::new().max_rect(bounds.shrink2(vec2(12., 12.))));
                let ui = &mut panel;
                ui.horizontal(|ui| {
                    ui.add_space(6.);
                    ui.label(theme::heading("仪表", p));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 1.;
                        if theme::button(
                            ui,
                            p,
                            "刷新",
                            Some(Icon::Refresh),
                            !self.fleet.searching,
                            false,
                        ) {
                            self.fleet.refresh();
                        }
                    });
                });
                ui.add_space(6.);
                if theme::button(ui, p, "添加仪表", Some(Icon::Add), true, true) {
                    intent = Some(Intent::Add);
                }
                ui.add_space(8.);
                ScrollArea::vertical().id_salt("targets").show(ui, |ui| {
                    for local in [true, false] {
                        ui.add_space(5.);
                        ui.horizontal(|ui| {
                            ui.add_space(6.);
                            ui.label(theme::muted(if local { "USB" } else { "局域网" }, p));
                        });
                        let mut shown = 0;
                        for (i, station) in self
                            .fleet
                            .devices
                            .iter()
                            .enumerate()
                            .filter(|(_, s)| (s.target.source != Source::Remote) == local)
                        {
                            if !station.present
                                && !station.saved
                                && !station.backend.running()
                                && self.fleet.current != Some(i)
                            {
                                continue;
                            }
                            shown += 1;
                            let current = self.fleet.current == Some(i)
                                && self.playback.is_none()
                                && !self.add;
                            let model = lock(&station.backend.live);
                            let running = station.backend.running() || model.panel.connected;
                            let online = model.panel.online();
                            let record = model.panel.record.is_some();
                            let remaining = model.panel.timer.remaining();
                            let detail = if online {
                                model
                                    .history
                                    .latest()
                                    .map(|s| format!("{:.2} W", values(s)[2]))
                                    .unwrap_or_else(|| "已连接".into())
                            } else if station.restarting {
                                "重连中".into()
                            } else if station.backend.stopping() {
                                "断开中".into()
                            } else if running {
                                "等待连接".into()
                            } else if station.present {
                                if station.saved {
                                    "已断开".into()
                                } else {
                                    "已发现".into()
                                }
                            } else {
                                "已断开".into()
                            };
                            drop(model);
                            let (row, hit) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 80.),
                                Sense::click(),
                            );
                            let pen = ui.painter_at(row);
                            if current || hit.hovered() {
                                pen.rect_filled(row, 7, if current { p.tint } else { p.paper });
                            }
                            if current {
                                pen.vline(
                                    row.left() + 1.5,
                                    (row.top() + 9.)..=(row.bottom() - 9.),
                                    Stroke::new(2.5_f32, p.accent),
                                );
                            }
                            let x = row.left() + 12.;
                            let y = row.top();
                            theme::icon(
                                &pen,
                                pos2(x + 8., y + 18.),
                                if local { Icon::Meter } else { Icon::Network },
                                if current { p.accent } else { p.muted },
                            );
                            let label_area = Rect::from_min_max(
                                pos2(x + 25., y),
                                pos2(row.right() - 9., y + 34.),
                            );
                            pen.with_clip_rect(label_area).text(
                                label_area.left_center(),
                                Align2::LEFT_CENTER,
                                station.title(),
                                theme::display(15.),
                                p.ink,
                            );
                            pen.text(
                                pos2(x, y + 40.),
                                Align2::LEFT_CENTER,
                                station.target.id_label(),
                                FontId::monospace(12.),
                                p.muted,
                            );
                            pen.text(
                                pos2(x, y + 62.),
                                Align2::LEFT_CENTER,
                                detail,
                                theme::display(13.),
                                if online { p.accent } else { p.muted },
                            );
                            if !running && !station.restarting {
                                pen.text(
                                    pos2(row.right() - 10., y + 62.),
                                    Align2::RIGHT_CENTER,
                                    if station.saved { "重连" } else { "连接" },
                                    theme::display(13.),
                                    p.accent,
                                );
                            } else if record {
                                pen.text(
                                    pos2(row.right() - 9., y + 62.),
                                    Align2::RIGHT_CENTER,
                                    remaining.map_or_else(
                                        || "记录中".to_owned(),
                                        |s| format!("{s} s 后停"),
                                    ),
                                    FontId::proportional(12.),
                                    p.warning,
                                );
                            }
                            if hit
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text(format!(
                                    "{}   {}",
                                    station.title(),
                                    station.target.id_label()
                                ))
                                .clicked()
                            {
                                intent = Some(if running && !station.backend.stopping() {
                                    Intent::Select(i)
                                } else {
                                    Intent::Connect(i)
                                });
                            }
                        }
                        if shown == 0 {
                            ui.horizontal(|ui| {
                                ui.add_space(6.);
                                ui.label(theme::muted(
                                    if !local && self.fleet.searching {
                                        "搜索中…"
                                    } else {
                                        "未发现仪表"
                                    },
                                    p,
                                ));
                            });
                        }
                        ui.add_space(10.);
                    }
                    if !self.fleet.error.is_empty() {
                        ui.colored_label(p.warning, &self.fleet.error);
                    }
                });
            });
        if let Some(event) = intent {
            self.act(event, false);
        }
    }
    fn toolbar(&mut self, ctx: &Context, p: Palette) {
        let Some(i) = self.fleet.current else {
            return;
        };
        if self.playback.is_some() || self.add || self.page == Page::Files {
            return;
        }
        let s = &mut self.fleet.devices[i];
        let panel = lock(&s.backend.live).panel.clone();
        let running = s.backend.running() || panel.connected;
        let busy = s.restarting || s.backend.stopping();
        let mut intent = None;
        let mut save = false;
        TopBottomPanel::top("device-strip")
            .exact_height(61.)
            .frame(
                Frame::NONE
                    .fill(p.paper)
                    .inner_margin(Margin::symmetric(22, 0)),
            )
            .show(ctx, |ui| {
                let bounds = ui.max_rect();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.;
                    let compact = bounds.width() < 930.;
                    let text = if compact {
                        s.target.id_label()
                    } else {
                        format!("{}   /   {}", s.title(), s.target.id_label())
                    };
                    let title_width = if compact {
                        138.
                    } else {
                        (bounds.width() * 0.235).min(248.)
                    };
                    ui.allocate_ui_with_layout(
                        vec2(title_width, 32.),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.add(
                                Label::new(RichText::new(&text).font(theme::display(15.)))
                                    .selectable(false)
                                    .truncate(),
                            )
                            .on_hover_text(&text);
                        },
                    );
                    let status = if busy {
                        if s.restarting {
                            "正在重连"
                        } else {
                            "正在断开"
                        }
                    } else if panel.online() {
                        "已连接"
                    } else if running {
                        if panel.connected {
                            "等待仪表"
                        } else {
                            if panel.status.starts_with("正在连接") {
                                "连接中"
                            } else {
                                "重连中"
                            }
                        }
                    } else {
                        "已断开"
                    };
                    ui.add(Label::new(theme::muted(status, p)).selectable(false));
                    ui.separator();
                    if theme::button(
                        ui,
                        p,
                        if running { "断开" } else { "连接" },
                        Some(Icon::Connect),
                        !busy,
                        true,
                    ) {
                        intent = Some(if running {
                            Intent::Disconnect(i)
                        } else {
                            Intent::Connect(i)
                        });
                    }
                    if running && theme::button(ui, p, "重连", Some(Icon::Refresh), !busy, false)
                    {
                        intent = Some(Intent::Restart(i));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let recording = panel.record.is_some();
                        if theme::button(
                            ui,
                            p,
                            if recording {
                                "停止记录"
                            } else {
                                "开始记录"
                            },
                            Some(if recording { Icon::Stop } else { Icon::Record }),
                            !busy && (recording || panel.online()),
                            true,
                        ) {
                            if recording {
                                s.backend.send(Command::Record(None));
                            } else {
                                let stamp = SystemTime::now()
                                    .duration_since(UNIX_EPOCH)
                                    .unwrap_or_default()
                                    .as_secs();
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("PowerZ Link", &["pzl"])
                                    .set_file_name(format!("PowerZ-{stamp}.pzl"))
                                    .save_file()
                                {
                                    s.backend
                                        .send(Command::Record(Some((path, self.stop_rule))));
                                }
                            }
                        }
                        if panel
                            .info
                            .as_ref()
                            .is_some_and(|info| panel.online() && info.mode == 1)
                        {
                            ui.label(theme::muted("HID · 固定", p));
                        } else {
                            let index = panel
                                .info
                                .as_ref()
                                .filter(|_| panel.online())
                                .map_or(s.target.rate, |v| v.rate);
                            let options = ["2", "10", "50", "1000"];
                            if let Some(next) =
                                theme::segments(ui, p, &options, index as usize, 158.)
                            {
                                s.target.rate = next as u8;
                                if panel.online() {
                                    s.backend.send(Command::Rate(next as u8));
                                }
                                save = true;
                            }
                            ui.label(theme::muted("SPS", p));
                        }
                    });
                });
                ui.painter().hline(
                    bounds.x_range(),
                    bounds.bottom() - 1.,
                    Stroke::new(1_f32, p.line),
                );
            });
        if save {
            self.save_pref();
        }
        if let Some(action) = intent {
            self.act(action, false);
        }
    }

    fn footer(&mut self, ctx: &Context, p: Palette) {
        let mut end = false;
        TopBottomPanel::bottom("status")
            .exact_height(40.)
            .frame(
                Frame::NONE
                    .fill(p.rail)
                    .inner_margin(Margin::symmetric(20, 0)),
            )
            .show(ctx, |ui| {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let notice = lock(&self.library.notice).clone();
                    let active = self.fleet.current.map(|i| &self.fleet.devices[i]);
                    let err = if !self.error.is_empty() {
                        self.error.clone()
                    } else if !notice.is_empty() {
                        notice
                    } else if let Some(s) = active {
                        let n = lock(&s.backend.notice).clone();
                        if n.is_empty() {
                            lock(&s.backend.live).panel.error.clone()
                        } else {
                            n
                        }
                    } else {
                        String::new()
                    };
                    if !err.is_empty() {
                        if theme::button(ui, p, "", Some(Icon::Close), true, false) {
                            self.error.clear();
                            lock(&self.library.notice).clear();
                            if let Some(s) = active {
                                lock(&s.backend.notice).clear();
                                lock(&s.backend.live).panel.error.clear();
                            }
                        }
                        ui.add(Label::new(theme::muted(&err, p)).truncate())
                            .on_hover_text(err);
                        return;
                    }
                    if let Some(path) = &self.playback {
                        if theme::action(ui, p, "结束回放", true) {
                            end = true;
                        }
                        ui.label(theme::muted(
                            path.file_name().unwrap_or_default().to_string_lossy(),
                            p,
                        ));
                    } else if let Some(s) = active {
                        let live = lock(&s.backend.live);
                        let panel = &live.panel;
                        if panel.online() {
                            if let Some(info) = &panel.info {
                                if !info.firmware.is_empty() {
                                    ui.label(theme::muted(&info.firmware, p));
                                    ui.separator();
                                }
                                ui.label(theme::muted(
                                    if info.mode == 1 {
                                        "HID".to_owned()
                                    } else {
                                        format!("Vendor   {} SPS", rate_hz(info.rate))
                                    },
                                    p,
                                ));
                            }
                            if let Some(t) = panel.telemetry.filter(|v| v.temp_valid) {
                                ui.separator();
                                ui.label(theme::muted(
                                    format!("表温  {:.1} °C", t.temp_c_x100 as f64 / 100.),
                                    p,
                                ));
                            }
                            if ui.available_width()
                                > if panel.shared_port.is_some() {
                                    585.
                                } else {
                                    455.
                                }
                                && let Some(pd) = panel.pd.filter(|d| d.t_ms != 0)
                            {
                                ui.separator();
                                ui.label(theme::muted(
                                    format!(
                                        "CC1   {:.3} V     CC2   {:.3} V",
                                        pd.cc1_mv as f64 / 1000.,
                                        pd.cc2_mv as f64 / 1000.
                                    ),
                                    p,
                                ));
                            }
                        } else {
                            ui.add(Label::new(theme::muted(&panel.status, p)).truncate());
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(theme::muted(chart::clock(live.history.duration()), p));
                            ui.separator();
                            ui.label(theme::muted(
                                format!("{} 点", live.history.stats.map_or(0, |stats| stats.count)),
                                p,
                            ));
                            if let Some(port) = panel.shared_port {
                                ui.label(theme::muted(format!("共享 TCP {port}"), p));
                            }
                        });
                    } else {
                        ui.label(theme::muted("PowerZ Link", p));
                        ui.label(theme::muted(env!("CARGO_PKG_VERSION"), p));
                    }
                });
            });
        if end {
            self.leave_playback();
        }
    }

    fn add_page(&mut self, ui: &mut Ui, p: Palette) {
        let mut action = None;
        let mut target = None;
        let mut list = Vec::new();
        let mut net_submit = false;
        for (i, s) in self.fleet.devices.iter().enumerate() {
            if s.present || s.saved || s.backend.running() {
                list.push((i, s));
            }
        }
        ui.add_space(12.);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if self.add {
                    "添加仪表"
                } else {
                    "连接仪表"
                })
                .font(theme::display(25.)),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.add
                    && self.fleet.current.is_some()
                    && theme::button(ui, p, "返回", Some(Icon::Left), true, false)
                {
                    action = Some(Intent::Add);
                }
            });
        });
        ui.add_space(20.);
        ui.spacing_mut().item_spacing.x = 36.;
        ui.columns(2, |cols| {
            for col in cols.iter_mut() {
                col.spacing_mut().item_spacing.x = 10.;
            }
            let ui = &mut cols[0];
            ui.horizontal(|ui| {
                ui.label(theme::heading("可用设备", p));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::button(
                        ui,
                        p,
                        if self.fleet.searching {
                            "搜索中"
                        } else {
                            "重新扫描"
                        },
                        Some(Icon::Refresh),
                        !self.fleet.searching,
                        false,
                    ) {
                        action = Some(Intent::Refresh);
                    }
                });
            });
            theme::rule(ui, p);
            if list.is_empty() {
                ui.add_space(17.);
                ui.label(theme::muted(
                    if self.fleet.searching {
                        "正在查找 USB 和局域网仪表…"
                    } else {
                        "未发现仪表"
                    },
                    p,
                ));
                ui.add_space(9.);
                ui.label("用数据线连接 KM003C 的 HID 口");
                ui.label(theme::muted("或输入服务端的 IP 地址和端口", p));
            }
            for &(i, s) in &list {
                ui.horizontal(|ui| {
                    let (icon, _) = ui.allocate_exact_size(vec2(26., 36.), Sense::hover());
                    theme::icon(
                        ui.painter(),
                        icon.center(),
                        if s.target.source == Source::Remote {
                            Icon::Network
                        } else {
                            Icon::Meter
                        },
                        p.muted,
                    );
                    ui.allocate_ui_with_layout(
                        vec2((ui.available_width() - 90.).max(150.), 44.),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.label(RichText::new(s.title()).font(theme::display(15.)));
                            ui.label(theme::muted(s.target.id_label(), p));
                        },
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::action(
                            ui,
                            p,
                            if s.backend.running() || lock(&s.backend.live).panel.online() {
                                "查看"
                            } else {
                                "连接"
                            },
                            true,
                        ) {
                            action = Some(Intent::Connect(i));
                        }
                    });
                });
                theme::rule(ui, p);
            }
            let ui = &mut cols[1];
            ui.add_space(5.);
            ui.label(theme::heading("手动连接", p));
            ui.add_space(14.);
            ui.label(theme::muted("服务端地址", p));
            ui.horizontal(|ui| {
                let w = ui.available_width() - 95.;
                let a = ui.add_sized([w, 34.], theme::field(&mut self.ip, "192.168.1.10", p));
                let b = ui.add_sized(
                    [85., 34.],
                    theme::field(&mut self.port, "47820", p).horizontal_align(Align::Center),
                );
                if (a.lost_focus() || b.lost_focus()) && ui.input(|i| i.key_pressed(Key::Enter)) {
                    net_submit = true;
                }
            });
            ui.horizontal(|ui| {
                if theme::button(
                    ui,
                    p,
                    "连接服务端",
                    Some(Icon::Network),
                    !self.ip.is_empty(),
                    true,
                ) || net_submit
                {
                    target = Target::network(&self.ip, self.port.trim().parse().unwrap_or(0));
                    if target.is_none() {
                        self.error = "请检查 IP 地址和端口".into();
                    }
                }
                if theme::action(ui, p, "本机服务", true) {
                    target = Target::network("127.0.0.1", 47820);
                }
            });
            ui.add_space(22.);
            ui.label(theme::muted("USB 序列号", p));
            ui.add_sized(
                [ui.available_width(), 34.],
                theme::field(&mut self.serial, "例如 123456", p),
            );
            if theme::button(
                ui,
                p,
                "连接 USB",
                Some(Icon::Meter),
                !self.serial.trim().is_empty(),
                true,
            ) {
                target = Some(Target::usb(self.serial.trim()));
            }
            ui.add_space(20.);
            theme::rule(ui, p);
            if theme::button(ui, p, "打开测量记录", Some(Icon::Folder), true, false) {
                action = Some(Intent::Open);
            }
        });
        if let Some(t) = target {
            let i = self.fleet.add(t, String::new());
            self.act(Intent::Connect(i), false);
        } else if matches!(action, Some(Intent::Refresh)) {
            self.fleet.refresh();
        } else if let Some(event) = action {
            self.act(event, false);
        }
    }
    fn settings(&mut self, ui: &mut Ui, p: Palette) {
        let mut action = None;
        let mut save = false;
        let mut theme_changed = false;
        ui.add_space(12.);
        ui.label(RichText::new("设置").font(theme::display(24.)));
        ui.add_space(24.);
        ui.spacing_mut().item_spacing.x = 36.;
        ui.columns(2, |cols| {
            for col in cols.iter_mut() {
                col.spacing_mut().item_spacing.x = 10.;
            }
            let ui = &mut cols[0];
            ui.label(theme::heading("应用", p));
            theme::rule(ui, p);
            ui.add_space(6.);
            ui.horizontal(|ui| {
                ui.label("外观");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(n) =
                        theme::segments(ui, p, &["浅色", "深色"], self.dark as usize, 164.)
                    {
                        self.dark = n == 1;
                        theme_changed = true;
                    }
                });
            });
            save |= theme::toggle(ui, p, "启动时连接上次使用的仪表", &mut self.fleet.auto);
            ui.add_space(24.);
            ui.label(theme::heading("测量记录", p));
            theme::rule(ui, p);
            save |= Self::stop_controls(ui, p, &mut self.stop_rule);
            ui.add_space(18.);
            ui.label(theme::heading("快捷键", p));
            theme::rule(ui, p);
            for (action, key) in [
                ("返回上一页", "Esc  /  Alt + ←"),
                ("切换已连接仪表", "Ctrl + Tab"),
                ("重连当前仪表", "Ctrl + R"),
                ("扫描仪表", "F5"),
            ] {
                theme::label(ui, p, action, key);
            }
            ui.add_space(18.);
            ui.label(theme::muted(
                format!("PowerZ Link   v{}", env!("CARGO_PKG_VERSION")),
                p,
            ));
            let ui = &mut cols[1];
            if let Some(i) = self.fleet.current {
                let s = &mut self.fleet.devices[i];
                let running = s.backend.running() || lock(&s.backend.live).panel.connected;
                ui.label(theme::heading(s.title(), p));
                theme::rule(ui, p);
                theme::label(
                    ui,
                    p,
                    if s.target.source == Source::Remote {
                        "地址"
                    } else {
                        "USB"
                    },
                    s.target.id_label(),
                );
                ui.horizontal(|ui| {
                    ui.label("名称");
                    let response = ui.add_sized(
                        [ui.available_width(), 34.],
                        theme::field(&mut s.alias, "可选别名", p).char_limit(22),
                    );
                    save |= response.lost_focus();
                });
                save |= theme::toggle(ui, p, "反转电流方向", &mut s.reverse);
                if s.target.source != Source::Remote {
                    ui.add_space(14.);
                    ui.label(theme::muted("USB 接口", p));
                    let modes = [MeterMode::Auto, MeterMode::Vendor, MeterMode::Hid];
                    let active = modes.iter().position(|m| *m == s.target.mode).unwrap_or(0);
                    if let Some(index) =
                        theme::segments(ui, p, &["自动", "Vendor", "HID"], active, 260.)
                    {
                        s.target.mode = modes[index];
                        save = true;
                    }
                    ui.add_space(12.);
                    let mut sharing = s.target.source == Source::Shared;
                    if theme::toggle(ui, p, "局域网共享", &mut sharing) {
                        s.target.source = if sharing { Source::Shared } else { Source::Usb };
                        s.target.phone_control = false;
                    }
                    if sharing {
                        ui.horizontal(|ui| {
                            ui.label("TCP 端口");
                            save |= ui
                                .add(DragValue::new(&mut s.target.port).range(1..=65535))
                                .changed();
                        });
                        theme::toggle(
                            ui,
                            p,
                            "允许远端调压和切换采样率",
                            &mut s.target.phone_control,
                        );
                        ui.label(theme::muted("仅在可信网络中开启，默认只读。", p));
                    }
                    if let Some(port) = lock(&s.backend.live).panel.shared_port {
                        ui.label(theme::muted(format!("正在共享  ·  TCP {port}"), p));
                    }
                    if theme::button(
                        ui,
                        p,
                        if running { "应用并重连" } else { "连接" },
                        Some(Icon::Refresh),
                        !s.backend.stopping(),
                        true,
                    ) {
                        action = Some(if running {
                            Intent::Restart(i)
                        } else {
                            Intent::Connect(i)
                        });
                        save = true;
                    }
                }
                if !running && theme::action(ui, p, "移除设备", true) {
                    action = Some(Intent::Remove(i));
                }
            }
        });
        if theme_changed {
            Palette::new(self.dark).apply(ui.ctx(), self.dark);
            save = true;
        }
        if save {
            if let Some(i) = self.fleet.current {
                self.fleet.devices[i].saved = true;
            }
            self.save_pref();
        }
        if let Some(event) = action {
            self.act(event, false);
        }
    }

    fn stop_controls(ui: &mut Ui, p: Palette, rule: &mut StopRule) -> bool {
        let mut changed = theme::toggle(ui, p, "低电流自动停止记录", &mut rule.enabled);
        let mut controls = eframe::egui::collapsing_header::CollapsingState::load_with_default_open(
            ui.ctx(),
            ui.id().with("stop-options"),
            rule.enabled,
        );
        controls.set_open(rule.enabled);
        controls.show_body_unindented(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("低于");
                changed |= ui
                    .add(
                        DragValue::new(&mut rule.milliamps)
                            .range(1..=10000)
                            .suffix(" mA"),
                    )
                    .changed();
                ui.label("持续");
                changed |= ui
                    .add(
                        DragValue::new(&mut rule.seconds)
                            .range(1..=3600)
                            .suffix(" s"),
                    )
                    .changed();
            });
            ui.label(theme::muted("下次记录生效，电流达到阈值后开始判断。", p));
        });
        changed
    }

    fn files_page(&mut self, ui: &mut Ui, p: Palette) {
        ui.horizontal(|ui| {
            ui.label(theme::heading("测量记录", p));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::button(ui, p, "打开记录", Some(Icon::Folder), true, true) {
                    self.act(Intent::Open, false);
                }
            });
        });
        theme::rule(ui, p);
        ui.add_space(4.);
        if Self::stop_controls(ui, p, &mut self.stop_rule) {
            self.save_pref();
        }
        ui.add_space(10.);
        let mut recording = false;
        for s in &self.fleet.devices {
            let panel = lock(&s.backend.live).panel.clone();
            if let Some(path) = panel.record {
                recording = true;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(s.title()).font(theme::display(15.)));
                    let rule = panel.timer.rule;
                    let status = if let Some(sec) = panel.timer.remaining() {
                        format!("{sec} s 后自动停止")
                    } else if rule.enabled {
                        format!("记录中    < {} mA · {} s", rule.milliamps, rule.seconds)
                    } else {
                        "记录中".into()
                    };
                    ui.label(theme::muted(status, p));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::button(
                            ui,
                            p,
                            "停止记录",
                            Some(Icon::Stop),
                            !s.backend.stopping(),
                            true,
                        ) {
                            s.backend.send(Command::Record(None));
                        }
                    });
                });
                ui.add(Label::new(theme::muted(path.display().to_string(), p)).truncate());
                theme::rule(ui, p);
            }
        }
        if self.files.is_empty() && !recording {
            ui.add_space(16.);
            ui.label(theme::muted("暂无测量记录", p));
        }
        for file in &self.files {
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width() - 200., 55.),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.label(
                            RichText::new(file.file_name().unwrap_or_default().to_string_lossy())
                                .font(theme::display(15.)),
                        );
                        ui.add(Label::new(theme::muted(file.display().to_string(), p)).truncate());
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::action(ui, p, "导出 CSV", true)
                        && let Some(out) = rfd::FileDialog::new()
                            .add_filter("CSV", &["csv"])
                            .set_file_name("PowerZ.csv")
                            .save_file()
                    {
                        self.library.export(
                            file.clone(),
                            out,
                            self.fleet
                                .current
                                .is_some_and(|i| self.fleet.devices[i].reverse),
                        );
                    }
                    if theme::action(ui, p, "回放", true) {
                        if self.playback.as_ref() == Some(file) {
                            self.page = Page::Trends;
                        } else {
                            self.library.open(file.clone());
                        }
                    }
                });
            });
            theme::rule(ui, p);
        }
    }

    fn measure(ui: &mut Ui, p: Palette, s: &mut Station, page: Page) -> bool {
        let data = s.backend.live.clone();
        let (panel, duration, has_sample) = {
            let state = lock(&data);
            (
                state.panel.clone(),
                state.history.duration(),
                state.history.latest().is_some(),
            )
        };
        if page == Page::Messages {
            if let Some(time) = s.messages.draw(ui, p, &data) {
                s.chart.seek(time, duration);
                return true;
            }
            return false;
        }
        let rect = ui.max_rect();
        let mut main = rect;
        if page == Page::Monitor {
            let x = rect.right() - (rect.width() * 0.30).clamp(285., 360.);
            main.max.x = x - 22.;
            ui.painter()
                .vline(x, rect.y_range(), Stroke::new(1_f32, p.line));
            let bar = Rect::from_min_max(pos2(x + 18., rect.top()), rect.max);
            ui.scope_builder(UiBuilder::new().id_salt("pd").max_rect(bar), |ui| {
                ui.set_clip_rect(bar);
                ScrollArea::vertical()
                    .id_salt("pd-controls")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if s.pd.draw(ui, p, &s.backend, &panel, &s.target) {
                            s.target.mode = MeterMode::Auto;
                            s.restart();
                        }
                    });
            });
        }
        ui.scope_builder(UiBuilder::new().id_salt("chart").max_rect(main), |ui| {
            ui.set_clip_rect(main);
            ui.spacing_mut().item_spacing.y = 4.;
            if !has_sample {
                if page == Page::Monitor {
                    chart::metrics(ui, p, None, s.reverse);
                    theme::rule(ui, p);
                }
                ui.add_space(60.);
                ui.vertical_centered(|ui| {
                    ui.heading(theme::heading(
                        if s.backend.running() {
                            "等待读数"
                        } else {
                            "仪表已断开"
                        },
                        p,
                    ));
                    ui.label(theme::muted(s.target.id_label(), p));
                    ui.add_space(12.);
                    if theme::button(
                        ui,
                        p,
                        if s.backend.running() {
                            "立即重连"
                        } else {
                            "重新连接"
                        },
                        Some(Icon::Refresh),
                        !s.backend.stopping(),
                        true,
                    ) {
                        s.restart();
                    }
                });
            } else {
                if let Some(window) = s.chart.draw(
                    ui,
                    p,
                    &data,
                    s.reverse,
                    !panel.online(),
                    page == Page::Trends,
                ) {
                    s.backend.export_window(window, s.reverse);
                }
            }
        });
        false
    }

    fn poll(&mut self, ctx: &Context) {
        self.fleet.poll();
        let mut saved = Vec::new();
        for (i, s) in self.fleet.devices.iter_mut().enumerate() {
            let active = self.fleet.current == Some(i)
                && !self.setup
                && !self.add
                && self.playback.is_none();
            s.backend.set_foreground(active && self.page != Page::Files);
            s.poll(ctx, active && self.page == Page::Monitor);
            let (file, auto) = {
                let mut live = lock(&s.backend.live);
                (
                    live.panel.saved.take(),
                    std::mem::take(&mut live.panel.auto_saved),
                )
            };
            if let Some(file) = file {
                if auto {
                    *lock(&self.library.notice) =
                        format!("{} 已自动停止记录，文件已保存", s.title());
                }
                saved.push(file);
            }
        }
        for file in saved {
            self.remember_file(file);
        }
        self.library.poll();
        if let Some((path, _)) = &self.library.opened
            && self.playback.as_ref() != Some(path)
        {
            let file = path.clone();
            self.remember_file(file.clone());
            self.playback = Some(file);
            self.file_chart = Chart::default();
            self.file_chart.range.span = 0.;
            self.file_messages = Inspector::default();
            self.add = false;
            self.page = Page::Trends;
        }
    }

    fn view(&mut self, ctx: &Context) {
        self.poll(ctx);
        let details_open = crate::gui::cable_view::is_open(ctx);
        if !details_open && self.confirm.is_none() && !ctx.wants_keyboard_input() {
            if ctx.input(|i| i.key_pressed(Key::F5)) {
                self.act(Intent::Refresh, false);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::R))
                && let Some(index) = self.fleet.current
                && !self.add
                && self.playback.is_none()
                && self.page != Page::Files
            {
                self.act(Intent::Restart(index), false);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Tab))
                && let Some(next) = self.fleet.next_online()
            {
                self.act(Intent::Select(next), false);
            }
        }
        if !details_open
            && ctx.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::Escape)
                    || i.consume_key(Modifiers::ALT, Key::ArrowLeft)
                    || i.pointer.button_clicked(PointerButton::Extra1)
            })
        {
            self.back();
        }
        let p = Palette::new(self.dark);
        let rail = if ctx.content_rect().width() >= 1180. {
            214.
        } else {
            188.
        };
        self.header(ctx, p, rail);
        self.instruments(ctx, p, rail);
        self.toolbar(ctx, p);
        self.footer(ctx, p);
        CentralPanel::default()
            .frame(
                Frame::NONE
                    .fill(p.paper)
                    .inner_margin(Margin::symmetric(22, 16)),
            )
            .show(ctx, |ui| {
                let layer = if self.setup {
                    5
                } else if self.add {
                    4
                } else {
                    self.page as usize
                };
                let target = layer as f32;
                let distance = target - theme::motion(ctx, "page-offset", target, 0.225);
                let shift = distance.signum() * (1. - (-distance.abs() * 1.35).exp());
                ui.set_opacity(1. - shift.abs() * 0.22);
                let area = ui
                    .available_rect_before_wrap()
                    .translate(vec2(shift * 14., 0.));
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt(("body", self.fleet.current, layer, self.playback.is_some()))
                        .max_rect(area),
                    |ui| {
                        if self.setup {
                            ScrollArea::vertical().show(ui, |ui| self.settings(ui, p));
                        } else if self.add {
                            ScrollArea::vertical().show(ui, |ui| self.add_page(ui, p));
                        } else if self.page == Page::Files {
                            ScrollArea::vertical().show(ui, |ui| self.files_page(ui, p));
                        } else if let Some((_, data)) = &self.library.opened {
                            let reverse = self
                                .fleet
                                .current
                                .is_some_and(|i| self.fleet.devices[i].reverse);
                            if self.page == Page::Messages {
                                if let Some(time) = self.file_messages.draw(ui, p, data) {
                                    self.file_chart.seek(time, lock(data).history.duration());
                                    self.go(Page::Trends);
                                }
                            } else if let Some(window) =
                                self.file_chart.draw(ui, p, data, reverse, true, true)
                            {
                                self.library.export_window(window, reverse);
                            }
                        } else if let Some(index) = self.fleet.current {
                            if Self::measure(ui, p, &mut self.fleet.devices[index], self.page) {
                                self.go(Page::Trends);
                            }
                        } else {
                            ScrollArea::vertical().show(ui, |ui| self.add_page(ui, p));
                        }
                    },
                );
            });
        if let Some(event) = self.confirm.take() {
            let mut answer = None;
            Modal::new(Id::new("confirm")).show(ctx, |ui| {
                ui.set_width(320.);
                ui.label(theme::heading("仪表仍在工作", p));
                if let Intent::Restart(i) | Intent::Disconnect(i) = event {
                    let s = &self.fleet.devices[i];
                    ui.label(format!("{}  ·  {}", s.title(), s.target.id_label()));
                }
                ui.label("断开会结束当前记录或本机调压。");
                ui.horizontal(|ui| {
                    if theme::action(ui, p, "取消", true) {
                        answer = Some(false);
                    }
                    if theme::button(ui, p, "继续", None, true, true) {
                        answer = Some(true);
                    }
                });
            });
            match answer {
                Some(true) => self.act(event, true),
                None => self.confirm = Some(event),
                _ => {}
            }
        }
        crate::gui::cable_view::show(ctx, p);
        theme::resize(ctx, ctx.viewport_rect());
    }
}

impl eframe::App for Desktop {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.view(ctx);
    }
}
