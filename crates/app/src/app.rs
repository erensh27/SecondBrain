//! Application state and the main window.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use egui::{Align2, Color32, FontId, Pos2, Rect, Rounding, Sense, Stroke, Vec2};
use crate::due as reminder;
use crate::files::{self as attachment, Kind};
use crate::library::{Category, Classification, Filter, Item, NewItem, Store};
use crate::settings::Settings;

use crate::ui;

pub struct CaptureState {
    pub open: bool,
    pub body: String,
    pub reminder: String,
    pub attach: String,
    pub preview: Option<Classification>,
    pub note: String,
    pub want_focus: bool,
}

impl Default for CaptureState {
    fn default() -> Self {
        CaptureState {
            open: false,
            body: String::new(),
            reminder: String::new(),
            attach: String::new(),
            preview: None,
            note: String::new(),
            want_focus: false,
        }
    }
}

pub struct PaletteState {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    pub want_focus: bool,
}

impl Default for PaletteState {
    fn default() -> Self {
        PaletteState {
            open: false,
            query: String::new(),
            selected: 0,
            want_focus: false,
        }
    }
}

pub struct App {
    pub store: Store,
    pub filter: Filter,
    pub query: String,
    pub selected: Option<String>,
    pub items: Vec<Item>,
    pub hits: HashMap<String, String>,
    pub search_ms: f32,
    pub capture: CaptureState,
    pub palette: PaletteState,
    pub settings_open: bool,
    pub settings_draft: Settings,
    pub probe_result: Option<String>,
    pub toast: Option<(String, Instant)>,
    pub due_now: Vec<Item>,
    pub confirm_delete: bool,
    pub remind_input: String,
    pub textures: HashMap<String, (egui::TextureHandle, Vec2)>,
    pub last_tick: Instant,
    pub last_geom_save: Instant,
    pub startup_ms: f32,
    pub error: Option<String>,
    pub focus_search: bool,
    /// Timings and endpoint detail live behind this toggle, not in the status bar.
    pub debug: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, store: Store) -> App {
        let t0 = Instant::now();
        let settings = Settings::load(&store.data_dir);
        let mut app = App {
            store,
            filter: Filter::All,
            query: String::new(),
            selected: None,
            items: Vec::new(),
            hits: HashMap::new(),
            search_ms: 0.0,
            capture: CaptureState::default(),
            palette: PaletteState::default(),
            settings_open: false,
            settings_draft: settings.clone(),
            probe_result: None,
            toast: None,
            due_now: Vec::new(),
            confirm_delete: false,
            remind_input: String::new(),
            textures: HashMap::new(),
            last_tick: Instant::now(),
            last_geom_save: Instant::now(),
            startup_ms: 0.0,
            error: None,
            focus_search: false,
            debug: false,
        };
        app.refresh();
        if app.selected.is_none() {
            app.selected = app.items.first().map(|i| i.id.clone());
        }
        app.startup_ms = t0.elapsed().as_secs_f32() * 1000.0;
        if let Some(rect) = settings.window_rect() {
            cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(Pos2::new(
                rect[0], rect[1],
            )));
            cc.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(rect[2], rect[3])));
        }
        app
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    pub fn refresh(&mut self) {
        let t0 = Instant::now();
        self.hits.clear();
        let mut items = if self.query.trim().is_empty() {
            self.store
                .list_items(&self.filter, "", 400)
                .unwrap_or_default()
        } else {
            match self.store.search(&self.query, 200) {
                Ok(hits) => {
                    let mut out = Vec::new();
                    for h in hits {
                        if let Ok(Some(item)) = self.store.get_item(&h.item_id) {
                            let snip = h.snippet.trim().to_string();
                            if !snip.is_empty() {
                                self.hits.insert(item.id.clone(), snip);
                            }
                            out.push(item);
                        }
                    }
                    out
                }
                Err(e) => {
                    self.error = Some(format!("search failed: {e}"));
                    Vec::new()
                }
            }
        };
        if matches!(self.filter, Filter::Due) {
            items.retain(|i| i.due_at.is_some());
        }
        self.search_ms = t0.elapsed().as_secs_f32() * 1000.0;
        self.items = items;
        if let Some(sel) = &self.selected {
            if !self.items.iter().any(|i| &i.id == sel) {
                self.selected = self.items.first().map(|i| i.id.clone());
            }
        }
        self.due_now = self.store.upcoming(24).unwrap_or_default();
    }

    pub fn selected_item(&self) -> Option<Item> {
        let id = self.selected.clone()?;
        self.store.get_item(&id).ok().flatten()
    }

    fn counts(&self) -> (i64, i64, i64, HashMap<String, i64>) {
        let total = self.store.total_items().unwrap_or(0);
        let due = self.store.due_count().unwrap_or(0);
        let inbox = self
            .store
            .list_items(&Filter::Inbox, "", 1000)
            .map(|v| v.len() as i64)
            .unwrap_or(0);
        let mut map = HashMap::new();
        for (name, n) in self.store.counts_by_category().unwrap_or_default() {
            map.insert(name, n);
        }
        (total, inbox, due, map)
    }

    fn open_capture(&mut self) {
        self.capture.open = true;
        self.capture.body.clear();
        self.capture.reminder.clear();
        self.capture.attach.clear();
        self.capture.preview = None;
        self.capture.note.clear();
        self.capture.want_focus = true;
        self.palette.open = false;
        self.settings_open = false;
    }

    fn save_capture(&mut self) {
        let body = self.capture.body.trim_end().to_string();
        eprintln!(
            "sb-debug save_capture body_len={} attach={:?}",
            body.len(),
            self.capture.attach
        );
        if body.is_empty() && self.capture.attach.trim().is_empty() {
            return;
        }
        let due = if self.capture.reminder.trim().is_empty() {
            None
        } else {
            match reminder::parse_user_input(&self.capture.reminder, chrono::Local::now()) {
                Some(dt) => Some(dt.to_rfc3339()),
                None => {
                    self.capture.note =
                        "Reminder not understood. Try +2h, +30m, +3d, or 2026-01-04 09:30."
                            .to_string();
                    return;
                }
            }
        };
        let mut paths = Vec::new();
        let attach = self.capture.attach.trim();
        if !attach.is_empty() {
            let p = std::path::PathBuf::from(attach);
            if !p.exists() {
                self.capture.note = format!("No file at {attach}");
                return;
            }
            paths.push(p);
        }
        let input = NewItem {
            body: body.clone(),
            title: None,
            category: None,
            due_at: due,
            attachment_paths: paths,
            source: "capture".to_string(),
        };
        match self.store.create_item(input) {
            Ok(item) => {
                let msg = format!(
                    "Saved to {} · {:.2} · {}",
                    item.category,
                    item.confidence,
                    item.classified_by.label()
                );
                self.capture.open = false;
                self.selected = Some(item.id);
                self.query.clear();
                if matches!(self.filter, Filter::Due) {
                    self.filter = Filter::All;
                }
                self.refresh();
                self.toast(msg);
            }
            Err(e) => {
                self.capture.note = format!("Could not save: {e}");
            }
        }
    }

    fn toast_overlay(&mut self, ctx: &egui::Context) {
        let Some((msg, at)) = self.toast.clone() else {
            return;
        };
        let age = at.elapsed();
        if age > Duration::from_millis(2600) {
            self.toast = None;
            return;
        }
        let alpha = if age > Duration::from_millis(2100) {
            1.0 - (age.as_secs_f32() - 2.1) / 0.5
        } else {
            1.0
        };
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("toast"),
        ));
        let screen = ctx.screen_rect();
        let galley = ctx.fonts(|f| {
            f.layout_no_wrap(msg.clone(), ui::mono(11.5), ui::TEXT)
        });
        let size = Vec2::new(galley.size().x + 28.0, galley.size().y + 18.0);
        let rect = Rect::from_min_size(
            Pos2::new(
                screen.center().x - size.x / 2.0,
                screen.max.y - size.y - 28.0,
            ),
            size,
        );
        painter.rect_filled(
            rect,
            Rounding::same(8.0),
            ui::PANEL_HI.gamma_multiply(alpha),
        );
        painter.rect_stroke(rect, Rounding::same(8.0), Stroke::new(1.0, ui::ACCENT.gamma_multiply(alpha)));
        painter.galley(
            Pos2::new(rect.min.x + 14.0, rect.center().y - galley.size().y / 2.0),
            galley,
            ui::TEXT.gamma_multiply(alpha),
        );
        ctx.request_repaint();
    }
}

impl App {
    fn hotkeys(&mut self, ctx: &egui::Context) {
        let (ctrl_n, ctrl_k, ctrl_f, ctrl_comma, esc, down, up) = ctx.input(|i| {
            (
                (i.modifiers.command || i.modifiers.ctrl) && i.key_pressed(egui::Key::N),
                (i.modifiers.command || i.modifiers.ctrl) && i.key_pressed(egui::Key::K),
                (i.modifiers.command || i.modifiers.ctrl) && i.key_pressed(egui::Key::F),
                (i.modifiers.command || i.modifiers.ctrl) && i.key_pressed(egui::Key::Comma),
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::ArrowUp),
            )
        });
        if ctrl_n {
            self.open_capture();
        }
        if ctrl_k {
            self.palette.open = true;
            self.palette.query.clear();
            self.palette.selected = 0;
            self.palette.want_focus = true;
        }
        if ctrl_f {
            self.focus_search = true;
        }
        if ctrl_comma {
            self.settings_open = true;
            self.settings_draft = self.store.settings.clone();
            self.probe_result = None;
        }
        if esc {
            if self.palette.open {
                self.palette.open = false;
            } else if self.settings_open {
                self.settings_open = false;
            } else if self.capture.open {
                self.capture.open = false;
            } else {
                self.confirm_delete = false;
            }
        }
        let text_focused = ctx.memory(|m| m.focused().is_some());
        if !text_focused && !self.capture.open && !self.palette.open && !self.settings_open {
            if down || up {
                let ids: Vec<String> = self.items.iter().map(|i| i.id.clone()).collect();
                if !ids.is_empty() {
                    let cur = self
                        .selected
                        .as_ref()
                        .and_then(|s| ids.iter().position(|i| i == s))
                        .unwrap_or(0);
                    let next = if down {
                        (cur + 1).min(ids.len() - 1)
                    } else {
                        cur.saturating_sub(1)
                    };
                    self.selected = Some(ids[next].clone());
                    self.confirm_delete = false;
                }
            }
        }
    }

    fn tick(&mut self, ctx: &egui::Context) {
        if self.last_tick.elapsed() < Duration::from_millis(900) {
            return;
        }
        self.last_tick = Instant::now();
        let before: Vec<String> = self.due_now.iter().map(|i| i.id.clone()).collect();
        let upcoming = self.store.upcoming(24).unwrap_or_default();
        let now = chrono::Local::now();
        for item in &upcoming {
            if let Some(due) = item.due_at.as_deref().and_then(reminder::parse) {
                if due <= now && !before.contains(&item.id) {
                    self.toast(format!(
                        "Due now: {} · {}",
                        item.title,
                        reminder::format_for_ui(item.due_at.as_deref().unwrap_or(""))
                    ));
                }
            }
        }
        self.due_now = upcoming;
        if self.due_now.iter().any(|i| {
            i.due_at
                .as_deref()
                .and_then(reminder::parse)
                .map(|d| d <= now)
                .unwrap_or(false)
        }) {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }

    fn persist_geometry(&mut self, ctx: &egui::Context) {
        if self.last_geom_save.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_geom_save = Instant::now();
        let rect = ctx.input(|i| i.viewport().outer_rect);
        if let Some(r) = rect {
            let cur = [r.min.x, r.min.y, r.width(), r.height()];
            if self.store.settings.window != Some(cur) {
                self.store.settings.window = Some(cur);
                let _ = self.store.settings.save(&self.store.data_dir);
            }
        }
    }

    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("topbar")
            .exact_height(58.0)
            .frame(
                egui::Frame::none()
                    .fill(ui::PANEL)
                    .inner_margin(egui::Margin::symmetric(16.0, 0.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new("SecondBrain")
                            .font(ui::body(18.0))
                            .color(ui::TEXT),
                    );
                    ui.add_space(2.0);
                    let _ = ui::pill(ui, "v0.0.1", ui::FAINT, ui::BG);
                    ui.add_space(20.0);
                    let search_w = (ui.available_width() - 250.0).max(220.0);
                    let resp = ui.add_sized(
                        [search_w, 30.0],
                        egui::TextEdit::singleline(&mut self.query)
                            .hint_text("Search titles, notes and attachments"),
                    );
                    if self.focus_search {
                        resp.request_focus();
                        self.focus_search = false;
                    }
                    if resp.changed() {
                        self.refresh();
                    }
                    ui.add_space(8.0);
                    if !self.query.is_empty() {
                        if ui.button("Clear").clicked() {
                            self.query.clear();
                            self.refresh();
                        }
                        ui.add_space(8.0);
                    }
                    let btn = egui::Button::new(
                        egui::RichText::new("Capture").font(ui::body(14.0)).color(ui::BG),
                    )
                    .fill(ui::ACCENT)
                    .rounding(Rounding::same(6.0))
                    .min_size(Vec2::new(86.0, 28.0));
                    if ui.add(btn).clicked() {
                        self.open_capture();
                    }
                    ui.add_space(6.0);
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Commands").font(ui::body(14.0)).color(ui::DIM),
                            )
                            .fill(ui::PANEL_HI)
                            .rounding(Rounding::same(6.0))
                            .min_size(Vec2::new(96.0, 28.0)),
                        )
                        .on_hover_text("Ctrl+K")
                        .clicked()
                    {
                        self.palette.open = true;
                        self.palette.query.clear();
                        self.palette.selected = 0;
                        self.palette.want_focus = true;
                    }
                });
            });
        egui::TopBottomPanel::bottom("statusbar")
            .exact_height(28.0)
            .frame(
                egui::Frame::none()
                    .fill(ui::BG)
                    .inner_margin(egui::Margin::symmetric(16.0, 0.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let state = match self.store.endpoint() {
                        Some(ep) => format!(
                            "Endpoint configured, not verified: {} ({}) · rules classifier until a connection test succeeds",
                            ep.base, ep.model
                        ),
                        None => "Local only · rules classifier (no model endpoint set)".to_string(),
                    };
                    ui.label(
                        egui::RichText::new(state)
                            .font(ui::mono(12.0))
                            .color(ui::FAINT),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = if self.debug { "Hide debug" } else { "Debug" };
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(label)
                                        .font(ui::mono(12.0))
                                        .color(ui::FAINT),
                                )
                                .fill(ui::BG)
                                .rounding(Rounding::same(4.0)),
                            )
                            .clicked()
                        {
                            self.debug = !self.debug;
                        }
                        if self.debug {
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} items · search {:.1} ms · start {:.0} ms · db {}",
                                    self.store.total_items().unwrap_or(0),
                                    self.search_ms,
                                    self.startup_ms,
                                    self.store.db.path.display()
                                ))
                                .font(ui::mono(12.0))
                                .color(ui::FAINT),
                            );
                        }
                    });
                });
            });
    }

    fn due_bar(&mut self, ctx: &egui::Context) {
        let now = chrono::Local::now();
        let due: Vec<Item> = self
            .due_now
            .iter()
            .filter(|i| {
                i.due_at
                    .as_deref()
                    .and_then(reminder::parse)
                    .map(|d| d <= now)
                    .unwrap_or(false)
            })
            .cloned()
            .collect();
        if due.is_empty() {
            return;
        }
        let mut action: Option<(String, i64)> = None;
        egui::TopBottomPanel::top("duebar")
            .exact_height(42.0)
            .frame(
                egui::Frame::none()
                    .fill(ui::ACCENT.gamma_multiply(0.14))
                    .inner_margin(egui::Margin::symmetric(16.0, 0.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{} due now", due.len()))
                            .font(ui::mono(12.0))
                            .color(ui::ACCENT),
                    );
                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new(&due[0].title)
                            .font(ui::body(14.0))
                            .color(ui::TEXT),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(reminder::format_for_ui(
                            due[0].due_at.as_deref().unwrap_or(""),
                        ))
                        .font(ui::mono(12.0))
                        .color(ui::DIM),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Snooze 10m").clicked() {
                            action = Some((due[0].id.clone(), 10));
                        }
                        if ui.button("Done").clicked() {
                            action = Some((due[0].id.clone(), -1));
                        }
                    });
                });
            });
        if let Some((id, minutes)) = action {
            if minutes < 0 {
                let _ = self.store.clear_due(&id);
            } else {
                let _ = self.store.snooze(&id, minutes);
            }
            self.refresh();
        }
    }

    fn sidebar(&mut self, ctx: &egui::Context) {
        let (total, inbox, due, counts) = self.counts();
        let cats: Vec<Category> = self.store.categories.clone();
        let mut pick: Option<Filter> = None;
        egui::SidePanel::left("sidebar")
            .exact_width(236.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(ui::PANEL)
                    .inner_margin(egui::Margin::symmetric(10.0, 6.0)),
            )
            .show(ctx, |ui| {
                ui::section_label(ui, "Library");
                if ui::nav_row(ui, "All items", Some(total), self.filter == Filter::All, 38.0).clicked() {
                    pick = Some(Filter::All);
                }
                if ui::nav_row(ui, "Inbox", Some(inbox), self.filter == Filter::Inbox, 38.0).clicked() {
                    pick = Some(Filter::Inbox);
                }
                if ui::nav_row(ui, "Due", Some(due), self.filter == Filter::Due, 38.0).clicked() {
                    pick = Some(Filter::Due);
                }
                ui::section_label(ui, "Categories");
                for c in &cats {
                    // Inbox has its row under Library; one place per concept.
                    if c.name.eq_ignore_ascii_case("Inbox") {
                        continue;
                    }
                    let n = counts.get(&c.name).copied().unwrap_or(0);
                    let selected = matches!(&self.filter, Filter::Category(name) if name == &c.name);
                    let resp = ui::nav_row(ui, &c.name, Some(n), selected, 38.0);
                    let dot_center = Pos2::new(resp.rect.min.x + 7.0, resp.rect.center().y);
                    ui.painter().circle_filled(
                        dot_center,
                        2.5,
                        if selected { ui::ACCENT } else { ui::LINE },
                    );
                    if resp.clicked() {
                        pick = Some(Filter::Category(c.name.clone()));
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.add_space(8.0);
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Settings").font(ui::body(12.0)).color(ui::DIM),
                            )
                            .fill(ui::PANEL_HI)
                            .rounding(Rounding::same(6.0)),
                        )
                        .clicked()
                    {
                        self.settings_open = true;
                        self.settings_draft = self.store.settings.clone();
                        self.probe_result = None;
                    }
                    ui.add_space(6.0);
                });
            });
        if let Some(f) = pick {
            self.filter = f;
            self.query.clear();
            self.refresh();
            self.selected = self.items.first().map(|i| i.id.clone());
        }
    }
}

impl App {
    fn list_panel(&mut self, ctx: &egui::Context) {
        let title = match &self.filter {
            Filter::All => "All items".to_string(),
            Filter::Inbox => "Inbox".to_string(),
            Filter::Due => "Due".to_string(),
            Filter::Category(c) => c.clone(),
        };
        let mut pick: Option<String> = None;
        egui::SidePanel::left("list")
            .resizable(true)
            .default_width(408.0)
            .width_range(320.0..=620.0)
            .frame(egui::Frame::none().fill(ui::BG))
            .show(ctx, |ui| {
                egui::Frame::none()
                    .inner_margin(egui::Margin::symmetric(16.0, 10.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(&title)
                                    .font(ui::body(14.0))
                                    .color(ui::TEXT),
                            );
                            let sub = if self.query.trim().is_empty() {
                                format!("{} items", self.items.len())
                            } else {
                                if self.items.len() == 1 {
                                    format!("1 match for “{}”", self.query.trim())
                                } else {
                                    format!("{} matches for “{}”", self.items.len(), self.query.trim())
                                }
                            };
                            ui.label(
                                egui::RichText::new(sub).font(ui::mono(12.0)).color(ui::FAINT),
                            );
                        });
                    });
                ui::hline(ui);
                egui::ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        ui.add_space(6.0);
                        if self.items.is_empty() {
                            ui.add_space(24.0);
                            egui::Frame::none()
                                .inner_margin(egui::Margin::symmetric(16.0, 0.0))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(if self.query.trim().is_empty() {
                                            "Nothing here yet."
                                        } else {
                                            "No item matches those words."
                                        })
                                        .font(ui::body(14.0))
                                        .color(ui::DIM),
                                    );
                                    ui.add_space(4.0);
                                    ui.label(
                                        egui::RichText::new("Ctrl+N captures a thought · Ctrl+K runs a command")
                                            .font(ui::mono(12.0))
                                            .color(ui::FAINT),
                                    );
                                });
                        }
                        let items = self.items.clone();
                        for item in &items {
                            let selected = self.selected.as_deref() == Some(item.id.as_str());
                            let snippet = self.hits.get(&item.id).cloned();
                            let resp = list_row(ui, item, selected, snippet.as_deref());
                            if resp.clicked() {
                                pick = Some(item.id.clone());
                            }
                        }
                        ui.add_space(12.0);
                    });
            });
        if let Some(id) = pick {
            self.selected = Some(id);
            self.confirm_delete = false;
            self.remind_input.clear();
        }
    }

    fn detail_panel(&mut self, ctx: &egui::Context) {
        let item = self.selected_item();
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(ui::PANEL)
                    .inner_margin(egui::Margin::symmetric(24.0, 18.0)),
            )
            .show(ctx, |ui| {
                let Some(item) = item else {
                    ui.add_space(40.0);
                    ui.label(
                        egui::RichText::new("Select an item, or press Ctrl+N to capture one.")
                            .font(ui::body(14.0))
                            .color(ui::DIM),
                    );
                    return;
                };
                egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(&item.title)
                            .font(ui::body(18.0))
                            .color(ui::TEXT),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let _ = ui::pill(
                            ui,
                            &item.category.to_uppercase(),
                            ui::ACCENT,
                            ui::ACCENT.gamma_multiply(0.16),
                        );
                        ui.add_space(2.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "{:.2} confidence · {}",
                                item.confidence,
                                item.classified_by.label()
                            ))
                            .font(ui::mono(12.0))
                            .color(ui::DIM),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "· created {}",
                                ui::relative_time(&item.created_at)
                            ))
                            .font(ui::mono(12.0))
                            .color(ui::FAINT),
                        );
                    });
                    ui.add_space(14.0);
                    if !item.body.trim().is_empty() && item.body.trim() != item.title.trim() {
                        ui.label(
                            egui::RichText::new(&item.body)
                                .font(ui::body(14.0))
                                .color(ui::TEXT),
                        );
                        ui.add_space(16.0);
                    }
                    for att in &item.attachments {
                        self.attachment_block(ui, att);
                    }
                    ui.add_space(10.0);
                    ui::hline(ui);
                    ui.add_space(10.0);
                    self.item_actions(ui, &item);
                });
            });
    }

    fn attachment_block(&mut self, ui: &mut egui::Ui, att: &crate::library::AttachmentMeta) {
        let kind = attachment::kind_of(&att.filename, &att.mime);
        let path = self.store.attachment_abs(&att.rel_path);
        egui::Frame::none()
            .fill(ui::BG)
            .stroke(Stroke::new(1.0, ui::LINE))
            .rounding(Rounding::same(8.0))
            .inner_margin(egui::Margin::symmetric(12.0, 10.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(&att.filename)
                            .font(ui::body(14.0))
                            .color(ui::TEXT),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "{} · {} · {}",
                            kind.label(),
                            attachment::human_size(att.byte_size),
                            if att.text_chars > 0 {
                                format!("{} chars indexed", att.text_chars)
                            } else {
                                "not indexed".to_string()
                            }
                        ))
                        .font(ui::mono(12.0))
                        .color(ui::FAINT),
                    );
                });
                ui.add_space(8.0);
                match kind {
                    Kind::Image => {
                        let entry = self
                            .textures
                            .get(&att.rel_path)
                            .map(|(h, s)| (h.clone(), *s));
                        let loaded = match entry {
                            Some(e) => Some(e),
                            // The blob has no file extension, so the format has
                            // to come from the bytes rather than the name.
                            None => match std::fs::read(&path)
                                .map_err(|e| e.to_string())
                                .and_then(|bytes| {
                                    image::load_from_memory(&bytes).map_err(|e| e.to_string())
                                })
                            {
                                Ok(img) => {
                                    let rgba = img.to_rgba8();
                                    let size = [rgba.width() as usize, rgba.height() as usize];
                                    let pixels = rgba.into_raw();
                                    let color = egui::ColorImage::from_rgba_unmultiplied(
                                        size, &pixels,
                                    );
                                    let handle = ui.ctx().load_texture(
                                        &att.rel_path,
                                        color,
                                        egui::TextureOptions::LINEAR,
                                    );
                                    let max_w = 460.0f32;
                                    let max_h = 280.0f32;
                                    let scale = (max_w / size[0] as f32)
                                        .min(max_h / size[1] as f32)
                                        .min(1.0);
                                    let disp = Vec2::new(
                                        size[0] as f32 * scale,
                                        size[1] as f32 * scale,
                                    );
                                    self.textures
                                        .insert(att.rel_path.clone(), (handle.clone(), disp));
                                    Some((handle, disp))
                                }
                                Err(_) => None,
                            },
                        };
                        if let Some((handle, size)) = loaded {
                            ui.add(egui::Image::new(egui::load::SizedTexture::new(
                                handle.id(),
                                size,
                            )));
                        } else {
                            ui.label(
                                egui::RichText::new("Image could not be decoded.")
                                    .font(ui::body(12.0))
                                    .color(ui::DIM),
                            );
                        }
                    }
                    Kind::Text => {
                        let text = attachment::read_text_preview(&path, 2400).unwrap_or_default();
                        ui.label(
                            egui::RichText::new(text)
                                .font(ui::mono(12.0))
                                .color(ui::DIM),
                        );
                    }
                    Kind::Pdf => {
                        let text = self.store.attachment_text(&att.rel_path).unwrap_or_default();
                        if text.is_empty() {
                            ui.label(
                                egui::RichText::new(
                                    "No text layer in this PDF, so there is nothing to preview or index. OCR is not part of v0.0.1.",
                                )
                                .font(ui::body(12.0))
                                .color(ui::DIM),
                            );
                        } else {
                            let preview: String = text.chars().take(900).collect();
                            ui.label(
                                egui::RichText::new(preview)
                                    .font(ui::mono(12.0))
                                    .color(ui::DIM),
                            );
                        }
                    }
                    Kind::Other => {
                        ui.label(
                            egui::RichText::new("No inline preview for this file type.")
                                .font(ui::body(12.0))
                                .color(ui::DIM),
                        );
                    }
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Open in system viewer")
                                    .font(ui::body(12.0))
                                    .color(ui::DIM),
                            )
                            .fill(ui::PANEL_HI)
                            .rounding(Rounding::same(6.0)),
                        )
                        .clicked()
                    {
                        match std::process::Command::new("xdg-open").arg(&path).spawn() {
                            Ok(_) => self.toast("Opened with the system handler"),
                            Err(_) => self.toast("No system handler for this file type"),
                        }
                    }
                    ui.label(
                        egui::RichText::new(format!("stored at {}", att.rel_path))
                            .font(ui::mono(12.0))
                            .color(ui::FAINT),
                    );
                });
            });
        ui.add_space(10.0);
    }

    fn item_actions(&mut self, ui: &mut egui::Ui, item: &Item) {
        let cats: Vec<String> = self.store.categories.iter().map(|c| c.name.clone()).collect();
        let mut new_cat: Option<String> = None;
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Category")
                    .font(ui::mono(12.0))
                    .color(ui::FAINT),
            );
            egui::ComboBox::from_id_source("cat-pick")
                .selected_text(egui::RichText::new(&item.category).font(ui::body(12.0)))
                .width(150.0)
                .show_ui(ui, |ui| {
                    for c in &cats {
                        if ui
                            .selectable_label(c == &item.category, c.as_str())
                            .clicked()
                        {
                            new_cat = Some(c.clone());
                        }
                    }
                });
            if !matches!(
                item.classified_by,
                crate::library::ClassifiedBy::User
            ) {
                ui.label(
                    egui::RichText::new("picking one teaches the classifier")
                        .font(ui::mono(12.0))
                        .color(ui::FAINT),
                );
            }
        });
        if let Some(c) = new_cat {
            let _ = self.store.set_category(&item.id, &c);
            self.refresh();
            self.toast(format!("Moved to {c} and remembered"));
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Reminder")
                    .font(ui::mono(12.0))
                    .color(ui::FAINT),
            );
            let due_label = match &item.due_at {
                Some(d) => reminder::format_for_ui(d),
                None => "none".to_string(),
            };
            ui.label(
                egui::RichText::new(due_label)
                    .font(ui::mono(12.0))
                    .color(if item.due_at.is_some() { ui::ACCENT } else { ui::DIM }),
            );
            ui.add_space(6.0);
            let resp = ui.add_sized(
                [210.0, 26.0],
                egui::TextEdit::singleline(&mut self.remind_input)
                    .hint_text("+2h, or 2026-01-04 09:30"),
            );
            let submitted = resp.lost_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                && !self.remind_input.trim().is_empty();
            let mut set = submitted;
            if ui.button("Set").clicked() {
                set = true;
            }
            if set {
                let text = self.remind_input.clone();
                match self.store.set_due_from_text(&item.id, &text) {
                    Ok(Some(ts)) => {
                        self.remind_input.clear();
                        self.refresh();
                        self.toast(format!("Reminder set for {}", reminder::format_for_ui(&ts)));
                    }
                    Ok(None) => {}
                    Err(e) => self.toast(format!("{e}")),
                }
            }
            if item.due_at.is_some() && ui.button("Clear").clicked() {
                let _ = self.store.clear_due(&item.id);
                self.refresh();
                self.toast("Reminder cleared");
            }
        });
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let label = if self.confirm_delete {
                "Confirm delete"
            } else {
                "Delete item"
            };
            let fill = if self.confirm_delete {
                ui::ACCENT.gamma_multiply(0.25)
            } else {
                ui::PANEL_HI
            };
            if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new(label).font(ui::body(12.0)).color(ui::DIM),
                    )
                    .fill(fill)
                    .rounding(Rounding::same(6.0)),
                )
                .clicked()
            {
                if self.confirm_delete {
                    let _ = self.store.delete_item(&item.id);
                    self.confirm_delete = false;
                    self.selected = None;
                    self.refresh();
                    self.toast("Item deleted · stored files are kept on disk");
                } else {
                    self.confirm_delete = true;
                }
            }
            ui.label(
                egui::RichText::new("Files already stored are never deleted")
                    .font(ui::mono(12.0))
                    .color(ui::FAINT),
            );
        });
    }
}

fn list_row(ui: &mut egui::Ui, item: &Item, selected: bool, snippet: Option<&str>) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 64.0), Sense::click());
    let row = Rect::from_min_size(
        Pos2::new(rect.min.x + 6.0, rect.min.y + 2.0),
        Vec2::new(rect.width() - 12.0, rect.height() - 4.0),
    );
    if selected {
        ui.painter().rect_filled(row, Rounding::same(7.0), ui::PANEL_HI);
        ui.painter().rect_filled(
            Rect::from_min_size(row.min + Vec2::new(0.0, 8.0), Vec2::new(2.0, row.height() - 16.0)),
            Rounding::same(1.0),
            ui::ACCENT,
        );
        ui::focus_ring(ui, row);
    } else if resp.hovered() {
        ui.painter().rect_filled(row, Rounding::same(7.0), ui::ROW_HOVER);
    }
    let text_left = row.min.x + 14.0;
    let right_w = 96.0;
    let text_w = row.width() - 28.0 - right_w;
    ui::text_at(
        ui,
        Pos2::new(text_left, row.min.y + 12.0),
        &item.title,
        ui::body(14.0),
        if selected { ui::TEXT } else { ui::TEXT.gamma_multiply(0.88) },
        text_w,
    );
    let second = match snippet {
        Some(s) => s.to_string(),
        None => {
            let p = item.preview(64);
            if p == item.title {
                format!("in {}", item.category)
            } else {
                p
            }
        }
    };
    ui::text_at(
        ui,
        Pos2::new(text_left, row.min.y + 33.0),
        &second,
        ui::body(12.0),
        ui::FAINT,
        text_w,
    );
    ui::text_at(
        ui,
        Pos2::new(row.max.x - right_w, row.min.y + 13.0),
        &ui::relative_time(&item.created_at),
        ui::mono(12.0),
        ui::FAINT,
        right_w - 8.0,
    );
    let due = item.due_at.as_deref().map(reminder::format_for_ui);
    if let Some(d) = due {
        ui::text_at(
            ui,
            Pos2::new(row.max.x - right_w, row.min.y + 33.0),
            &d,
            ui::mono(12.0),
            ui::ACCENT,
            right_w - 8.0,
        );
    }
    resp
}

impl App {
    fn dim(&self, ctx: &egui::Context) {
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("dim"),
        ));
        painter.rect_filled(
            ctx.screen_rect(),
            Rounding::ZERO,
            Color32::from_black_alpha(150),
        );
    }

    fn capture_modal(&mut self, ctx: &egui::Context) {
        self.dim(ctx);
        // Take the Enter key before the text edit can swallow it as a newline.
        let enter = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let mut close = false;
        let mut save = false;
        egui::Window::new("capture-window")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .fixed_size(Vec2::new(720.0, 0.0))
            .anchor(Align2::CENTER_CENTER, Vec2::new(0.0, -40.0))
            .frame(
                egui::Frame::none()
                    .fill(ui::PANEL_HI)
                    .stroke(Stroke::new(1.0, ui::LINE))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::same(20.0)),
            )
            .show(ctx, |ui| {
                ui.set_width(680.0);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Capture")
                            .font(ui::body(18.0))
                            .color(ui::TEXT),
                    );
                    ui.label(
                        egui::RichText::new("Enter saves · Shift+Enter new line · Esc closes")
                            .font(ui::mono(12.0))
                            .color(ui::FAINT),
                    );
                });
                ui.add_space(10.0);
                let resp = ui.add_sized(
                    [680.0, 132.0],
                    egui::TextEdit::multiline(&mut self.capture.body)
                        .hint_text("What is on your mind? Paste a link, a ticket number, anything.")
                        .desired_rows(5)
                        .font(ui::body(14.0)),
                );
                if self.capture.want_focus {
                    resp.request_focus();
                    self.capture.want_focus = false;
                }
                if resp.changed() {
                    let text = self.capture.body.clone();
                    if text.trim().is_empty() {
                        self.capture.preview = None;
                    } else {
                        self.capture.preview = Some(self.store.preview_classification(&text));
                    }
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    match &self.capture.preview {
                        Some(c) => {
                            let _ = ui::pill(
                                ui,
                                &format!("{} · {:.2}", c.category.to_uppercase(), c.confidence),
                                ui::ACCENT,
                                ui::ACCENT.gamma_multiply(0.16),
                            );
                            ui.label(
                                egui::RichText::new(format!("filed by {}", c.method.label()))
                                    .font(ui::mono(12.0))
                                    .color(ui::FAINT),
                            );
                        }
                        None => {
                            ui.label(
                                egui::RichText::new("category appears as you type")
                                    .font(ui::mono(12.0))
                                    .color(ui::FAINT),
                            );
                        }
                    }
                });
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new("Remind")
                        .font(ui::mono(12.0))
                        .color(ui::FAINT),
                );
                ui.add_sized(
                    [680.0, 26.0],
                    egui::TextEdit::singleline(&mut self.capture.reminder)
                        .hint_text("+2h, +30m, +3d, or 2026-01-04 09:30"),
                );
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new("Attach")
                        .font(ui::mono(12.0))
                        .color(ui::FAINT),
                );
                ui.add_sized(
                    [680.0, 26.0],
                    egui::TextEdit::singleline(&mut self.capture.attach)
                        .hint_text("path to a file, or drop one on this window"),
                );
                let dropped: Vec<std::path::PathBuf> = ctx.input(|i| {
                    i.raw
                        .dropped_files
                        .iter()
                        .filter_map(|f| f.path.clone())
                        .collect()
                });
                if let Some(p) = dropped.first() {
                    self.capture.attach = p.display().to_string();
                    self.capture.note = format!("Attached {}", p.display());
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let save_btn = egui::Button::new(
                        egui::RichText::new("Save").font(ui::body(14.0)).color(ui::BG),
                    )
                    .fill(ui::ACCENT)
                    .rounding(Rounding::same(6.0))
                    .min_size(Vec2::new(92.0, 30.0));
                    if ui.add(save_btn).clicked() {
                        save = true;
                    }
                    ui.add_space(6.0);
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Cancel")
                                    .font(ui::body(14.0))
                                    .color(ui::DIM),
                            )
                            .fill(ui::PANEL)
                            .rounding(Rounding::same(6.0))
                            .min_size(Vec2::new(84.0, 30.0)),
                        )
                        .clicked()
                    {
                        close = true;
                    }
                    ui.label(
                        egui::RichText::new(&self.capture.note)
                            .font(ui::mono(12.0))
                            .color(ui::DIM),
                    );
                });
            });
        if !self.capture.open {
            return;
        }
        // TODO(diagnosis): remove once the Enter-to-save path is confirmed.
        eprintln!("sb-debug frame enter={enter} save={save}");
        if enter || save {
            self.save_capture();
        }
        if close {
            self.capture.open = false;
        }
    }

    fn palette_actions(&self) -> Vec<(String, String)> {
        vec![
            ("Capture a new item".into(), "Ctrl+N".into()),
            ("Go to all items".into(), "".into()),
            ("Go to inbox".into(), "".into()),
            ("Go to due".into(), "".into()),
            ("Reclassify every item".into(), "".into()),
            ("Model settings".into(), "Ctrl+,".into()),
            ("Clear search".into(), "".into()),
        ]
    }

    fn palette_modal(&mut self, ctx: &egui::Context) {
        self.dim(ctx);
        let down = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown));
        let up = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp));
        let enter = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));

        let q = self.palette.query.clone();
        let actions: Vec<(String, String)> = self
            .palette_actions()
            .into_iter()
            .filter(|(label, _)| {
                q.trim().is_empty() || ui::fuzzy(label, q.trim())
            })
            .collect();
        let results = if q.trim().is_empty() {
            Vec::new()
        } else {
            self.store.search(&q, 8).unwrap_or_default()
        };
        let total = actions.len() + results.len();
        if down && total > 0 {
            self.palette.selected = (self.palette.selected + 1).min(total - 1);
        }
        if up {
            self.palette.selected = self.palette.selected.saturating_sub(1);
        }
        let mut run: Option<usize> = None;
        let mut run_item: Option<String> = None;
        let mut close = false;
        egui::Window::new("palette-window")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .fixed_size(Vec2::new(560.0, 0.0))
            .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 90.0))
            .frame(
                egui::Frame::none()
                    .fill(ui::PANEL_HI)
                    .stroke(Stroke::new(1.0, ui::LINE))
                    .rounding(Rounding::same(10.0))
                    .inner_margin(egui::Margin::same(14.0)),
            )
            .show(ctx, |ui| {
                ui.set_width(532.0);
                let resp = ui.add_sized(
                    [532.0, 30.0],
                    egui::TextEdit::singleline(&mut self.palette.query)
                        .hint_text("Search items, or type a command")
                        .font(ui::body(14.0)),
                );
                if self.palette.want_focus {
                    resp.request_focus();
                    self.palette.want_focus = false;
                }
                if resp.changed() {
                    self.palette.selected = 0;
                }
                ui.add_space(8.0);
                ui::hline(ui);
                ui.add_space(6.0);
                let mut idx = 0usize;
                for (label, hint) in &actions {
                    let selected = idx == self.palette.selected;
                    if palette_row(ui, label, hint, selected).clicked() {
                        run = Some(idx);
                    }
                    idx += 1;
                }
                if !results.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new("ITEMS")
                            .font(ui::mono(12.0))
                            .color(ui::FAINT),
                    );
                }
                for hit in &results {
                    let selected = idx == self.palette.selected;
                    if palette_row(ui, &hit.title, "open", selected).clicked() {
                        run_item = Some(hit.item_id.clone());
                    }
                    idx += 1;
                }
                if total == 0 {
                    ui.label(
                        egui::RichText::new("Nothing matches.")
                            .font(ui::body(12.0))
                            .color(ui::DIM),
                    );
                }
            });
        if enter {
            if self.palette.selected < actions.len() {
                run = Some(self.palette.selected);
            } else {
                let i = self.palette.selected - actions.len();
                if let Some(hit) = results.get(i) {
                    run_item = Some(hit.item_id.clone());
                }
            }
        }
        if let Some(i) = run {
            let label = actions[i].0.clone();
            self.palette.open = false;
            match label.as_str() {
                "Capture a new item" => self.open_capture(),
                "Go to all items" => {
                    self.filter = Filter::All;
                    self.query.clear();
                    self.refresh();
                }
                "Go to inbox" => {
                    self.filter = Filter::Inbox;
                    self.query.clear();
                    self.refresh();
                }
                "Go to due" => {
                    self.filter = Filter::Due;
                    self.query.clear();
                    self.refresh();
                }
                "Reclassify every item" => match self.store.reclassify_all() {
                    Ok(n) => {
                        self.refresh();
                        self.toast(format!("Reclassified {n} items with the current categories"));
                    }
                    Err(e) => self.toast(format!("{e}")),
                },
                "Model settings" => {
                    self.settings_open = true;
                    self.settings_draft = self.store.settings.clone();
                }
                "Clear search" => {
                    self.query.clear();
                    self.refresh();
                }
                _ => {}
            }
        }
        if let Some(id) = run_item {
            self.palette.open = false;
            self.query.clear();
            self.refresh();
            self.selected = Some(id);
        }
        if close {
            self.palette.open = false;
        }
    }

    fn settings_modal(&mut self, ctx: &egui::Context) {
        self.dim(ctx);
        let mut close = false;
        let mut save = false;
        let mut probe = false;
        egui::Window::new("settings-window")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .fixed_size(Vec2::new(560.0, 0.0))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(
                egui::Frame::none()
                    .fill(ui::PANEL_HI)
                    .stroke(Stroke::new(1.0, ui::LINE))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::same(20.0)),
            )
            .show(ctx, |ui| {
                ui.set_width(520.0);
                ui.label(
                    egui::RichText::new("Model endpoint")
                        .font(ui::body(18.0))
                        .color(ui::TEXT),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "An OpenAI-compatible server on this machine classifies and embeds. \
                         Leave the field empty to use the built-in rules only. Nothing is ever \
                         sent anywhere else.",
                    )
                    .font(ui::body(12.0))
                    .color(ui::DIM),
                );
                ui.add_space(12.0);
                ui.label(egui::RichText::new("Base URL").font(ui::mono(12.0)).color(ui::FAINT));
                ui.add_sized(
                    [520.0, 28.0],
                    egui::TextEdit::singleline(&mut self.settings_draft.endpoint)
                        .hint_text("http://127.0.0.1:11434/v1"),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new("Model")
                                .font(ui::mono(12.0))
                                .color(ui::FAINT),
                        );
                        ui.add_sized(
                            [320.0, 28.0],
                            egui::TextEdit::singleline(&mut self.settings_draft.model),
                        );
                    });
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new("Timeout ms")
                                .font(ui::mono(12.0))
                                .color(ui::FAINT),
                        );
                        let mut timeout_text = self.settings_draft.timeout_ms.to_string();
                        if ui
                            .add_sized(
                                [100.0, 28.0],
                                egui::TextEdit::singleline(&mut timeout_text),
                            )
                            .changed()
                        {
                            if let Ok(v) = timeout_text.parse::<u64>() {
                                self.settings_draft.timeout_ms = v.clamp(200, 30_000);
                            }
                        }
                    });
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Test connection").clicked() {
                        probe = true;
                    }
                    if let Some(msg) = &self.probe_result {
                        ui.label(
                            egui::RichText::new(msg).font(ui::mono(12.0)).color(ui::DIM),
                        );
                    }
                });
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    let b = egui::Button::new(
                        egui::RichText::new("Save").font(ui::body(14.0)).color(ui::BG),
                    )
                    .fill(ui::ACCENT)
                    .rounding(Rounding::same(6.0))
                    .min_size(Vec2::new(88.0, 30.0));
                    if ui.add(b).clicked() {
                        save = true;
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Close")
                                    .font(ui::body(14.0))
                                    .color(ui::DIM),
                            )
                            .fill(ui::PANEL)
                            .rounding(Rounding::same(6.0))
                            .min_size(Vec2::new(80.0, 30.0)),
                        )
                        .clicked()
                    {
                        close = true;
                    }
                });
            });
        if probe {
            match self.settings_draft.endpoint() {
                Some(ep) => match crate::library::probe_endpoint(&ep) {
                    Ok(models) => {
                        self.probe_result =
                            Some(format!("reachable · {} model(s)", models.len()));
                    }
                    Err(e) => self.probe_result = Some(e),
                },
                None => self.probe_result = Some("no endpoint set: rules only".to_string()),
            }
        }
        if save {
            self.store.settings = self.settings_draft.clone();
            match self.store.settings.save(&self.store.data_dir) {
                Ok(_) => {
                    self.store.reload_settings();
                    self.toast("Settings saved");
                    self.settings_open = false;
                }
                Err(e) => self.toast(format!("could not save settings: {e}")),
            }
        }
        if close {
            self.settings_open = false;
        }
    }
}

fn palette_row(ui: &mut egui::Ui, label: &str, hint: &str, selected: bool) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click());
    if selected {
        ui.painter().rect_filled(rect, Rounding::same(6.0), ui::PANEL);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, Rounding::same(6.0), ui::ROW_HOVER);
    }
    ui::text_at(
        ui,
        rect.min + Vec2::new(10.0, 7.0),
        label,
        ui::body(14.0),
        if selected { ui::TEXT } else { ui::DIM },
        width - 120.0,
    );
    if !hint.is_empty() {
        ui::text_at(
            ui,
            Pos2::new(rect.max.x - 80.0, rect.min.y + 8.0),
            hint,
            ui::mono(12.0),
            ui::FAINT,
            72.0,
        );
    }
    resp
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.hotkeys(ctx);
        self.tick(ctx);
        self.top_bar(ctx);
        self.due_bar(ctx);
        self.sidebar(ctx);
        self.list_panel(ctx);
        self.detail_panel(ctx);
        if self.capture.open {
            self.capture_modal(ctx);
        }
        if self.palette.open {
            self.palette_modal(ctx);
        }
        if self.settings_open {
            self.settings_modal(ctx);
        }
        self.toast_overlay(ctx);
        self.persist_geometry(ctx);
        ctx.request_repaint_after(Duration::from_millis(1000));
    }
}
