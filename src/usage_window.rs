//! The Usage window: a small floating window that shows what the browser is using right
//! now, on top of the resource limiter (see [`crate::limits`]).
//!
//! It shows the browser's total memory and CPU (the same readings as the window title,
//! with a short history), how many frames pages and the window draw, every tab with its
//! state (selected, awake, asleep) and roughly how much memory its page uses, and how
//! close each limit in the Limits panel is to its cap.
//!
//! Open it with the Usage button in the toolbar or Ctrl+Shift+U (Cmd+Shift+U on a Mac).
//! While it is closed nothing is measured or counted, so it costs nothing.
//!
//! Per-tab memory comes from Servo's own memory report, which is asked for every few
//! seconds while the window is open. It covers each page's scripts, page structure, layout
//! and styles. The engine itself, fonts, images and the window are shared by all tabs, so
//! the tabs add up to less than the total.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Button, Color32, RichText, Sense, Stroke, Ui, vec2};
use servo::profile_traits::mem::{MemoryReportResult, ReportKind};
use servo_base::generic_channel::GenericCallback;

use crate::browser::Browser;
use crate::chrome::Action;
use crate::limits::Limits;
use crate::limits::usage::Usage;
use crate::theme::Tokens;

/// How many readings the memory and CPU graphs keep (two minutes at one every 2 seconds).
const HISTORY: usize = 60;
/// How often to ask Servo for a fresh per-page memory report while the window is open.
const REPORT_EVERY: Duration = Duration::from_secs(6);
/// A meter turns the warning colour from this share of its cap.
const HIGH: f32 = 0.85;

/// Memory one page uses, from Servo's memory report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PageBytes {
    /// Everything Servo measured for the page.
    pub total: u64,
    /// The part used by the page's scripts and their objects (what the page script memory
    /// limit caps).
    pub script: u64,
}

/// Memory per page address, from one Servo memory report.
///
/// Servo files each measurement under a path whose first part names the page, like
/// `url(https://example.com/)` / `js` / `gc-heap` / `used`. Pages that share a script
/// thread are named together, `url(a, b)`; their shared part is split evenly between them.
pub fn page_memory(result: &MemoryReportResult) -> HashMap<String, PageBytes> {
    let mut pages: HashMap<String, PageBytes> = HashMap::new();
    let reports = result.results.iter().flat_map(|process| &process.reports);
    for report in reports {
        if matches!(report.kind, ReportKind::NonExplicitSize) {
            continue;
        }
        let Some(urls) = report
            .path
            .first()
            .and_then(|first| first.strip_prefix("url("))
            .and_then(|rest| rest.strip_suffix(')'))
        else {
            continue;
        };
        let urls: Vec<&str> = urls.split(", ").filter(|u| !u.is_empty()).collect();
        if urls.is_empty() {
            continue;
        }
        let share = report.size as u64 / urls.len() as u64;
        let script = report.path.get(1).is_some_and(|part| part == "js");
        for url in urls {
            let page = pages.entry(url.to_owned()).or_default();
            page.total += share;
            if script {
                page.script += share;
            }
        }
    }
    pages
}

pub struct UsageWindow {
    pub open: bool,
    /// The latest memory and CPU reading.
    latest: Option<Usage>,
    /// Recent readings for the graphs: memory in MB, CPU in percent.
    memory: VecDeque<f32>,
    cpu: VecDeque<f32>,
    /// Memory per page address, from the latest Servo report.
    pages: Option<HashMap<String, PageBytes>>,
    /// Where Servo's answer lands; it arrives on another thread.
    incoming: Arc<Mutex<Option<HashMap<String, PageBytes>>>>,
    /// When Servo was last asked for a report.
    asked_at: Option<Instant>,
    /// Frames counted since `counting_since`, and the rates worked out from them.
    window_frames: u32,
    page_frames: u32,
    counting_since: Instant,
    window_fps: f32,
    page_fps: f32,
}

impl Default for UsageWindow {
    fn default() -> Self {
        Self {
            open: false,
            latest: None,
            memory: VecDeque::new(),
            cpu: VecDeque::new(),
            pages: None,
            incoming: Arc::default(),
            asked_at: None,
            window_frames: 0,
            page_frames: 0,
            counting_since: Instant::now(),
            window_fps: 0.0,
            page_fps: 0.0,
        }
    }
}

impl UsageWindow {
    /// Open or close the window. Closing forgets everything it measured.
    pub fn toggle(&mut self) {
        let open = !self.open;
        *self = Self::default();
        self.open = open;
    }

    /// Count one drawn window frame, and whether it had a new page frame in it. Does
    /// nothing while the window is closed.
    pub fn count_frame(&mut self, window: bool, page: bool) {
        if self.open {
            self.window_frames += u32::from(window);
            self.page_frames += u32::from(page);
        }
    }

    /// Take a new reading (called every 2 seconds while the window is open): `usage` is
    /// the browser's memory and CPU from the limiter's meter.
    pub fn tick(&mut self, usage: Option<Usage>, browser: &Browser) {
        if !self.open {
            return;
        }
        let now = Instant::now();
        let seconds = now.duration_since(self.counting_since).as_secs_f32();
        if seconds > 0.0 {
            self.window_fps = self.window_frames as f32 / seconds;
            self.page_fps = self.page_frames as f32 / seconds;
        }
        self.window_frames = 0;
        self.page_frames = 0;
        self.counting_since = now;

        if let Some(usage) = usage {
            self.latest = Some(usage);
            push(&mut self.memory, usage.memory_bytes as f32 / MB);
            push(&mut self.cpu, usage.cpu_percent);
        }

        if let Some(pages) = self.incoming.lock().ok().and_then(|mut slot| slot.take()) {
            self.pages = Some(pages);
        }
        if self
            .asked_at
            .is_none_or(|at| now.duration_since(at) >= REPORT_EVERY)
        {
            let incoming = self.incoming.clone();
            let callback = GenericCallback::new(move |result: Result<MemoryReportResult, _>| {
                if let (Ok(result), Ok(mut slot)) = (result, incoming.lock()) {
                    *slot = Some(page_memory(&result));
                }
            });
            match callback {
                Ok(callback) => browser.create_memory_report(callback),
                Err(err) => eprintln!("usage: cannot ask for a memory report: {err:?}"),
            }
            self.asked_at = Some(now);
        }
    }

    /// Draw the window if it is open, kept inside `area` (the page, so it never covers
    /// the toolbar or a side panel). Returns true when "Style" was clicked, to pick this
    /// window in the theme editor (only offered while the editor is open).
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        area: egui::Rect,
        t: &Tokens,
        browser: Option<&Browser>,
        limits: &mut crate::limits::panel::LimitsPanel,
        editor_open: bool,
    ) -> (bool, bool) {
        if !self.open {
            return (false, false);
        }
        let mut open = true;
        let mut style_clicked = false;
        let mut limits_changed = false;
        let width = t.size.usage_window_width;
        let frame = egui::Frame::window(&ctx.global_style())
            .fill(t.color.panel_background.into())
            .corner_radius(t.rounding.window)
            .inner_margin(t.spacing.window_padding);
        egui::Window::new("Usage")
            .id(egui::Id::unique("usage-window"))
            .open(&mut open)
            .frame(frame)
            .collapsible(false)
            .resizable(false)
            .constrain_to(area)
            .pivot(egui::Align2::RIGHT_TOP)
            .default_pos(area.right_top() + vec2(-12.0, 12.0))
            .show(ctx, |ui| {
                ui.set_width(width - 2.0 * t.spacing.window_padding);
                egui::ScrollArea::vertical()
                    .max_height((area.height() - 60.0).max(200.0))
                    .show(ui, |ui| {
                        style_clicked = self.contents(ui, t, browser, &limits.limits, editor_open);
                        heading(ui, t, "Change limits");
                        limits_changed = limits.compact(ui);
                        ui.label(
                            RichText::new("Changes work at once and are saved.")
                                .color(t.color.text_weak)
                                .size(t.font.small),
                        );
                    });
            });
        if !open {
            self.toggle();
        }
        (style_clicked, limits_changed)
    }

    fn contents(
        &self,
        ui: &mut Ui,
        t: &Tokens,
        browser: Option<&Browser>,
        limits: &Limits,
        editor_open: bool,
    ) -> bool {
        let weak = |text: String| {
            RichText::new(text)
                .color(t.color.text_weak)
                .size(t.font.small)
        };
        ui.label(weak(
            "Updated every 2 seconds. Nothing is measured while this window is closed.".into(),
        ));

        heading(ui, t, "Browser");
        match self.latest {
            Some(usage) => {
                let mb = usage.memory_bytes as f32 / MB;
                graph_row(ui, t, &format!("Memory  {mb:.0} MB"), &self.memory, None);
                graph_row(
                    ui,
                    t,
                    &format!("CPU  {:.0}%", usage.cpu_percent),
                    &self.cpu,
                    Some(100.0),
                );
            }
            None => {
                ui.label(weak("Measuring…".into()));
            }
        }

        let Some(browser) = browser else {
            return false;
        };
        let cap = browser.pacer().fps();

        heading(ui, t, "Limits");
        // Frame rate: page frames drawn against the cap in force right now.
        if cap == 0 {
            limit_row(ui, t, "Frames", "paused".into(), None);
        } else {
            let text = if limits.limit_frame_rate || cap < crate::limits::MAX_FPS {
                format!("{:.0} of {cap} fps", self.page_fps)
            } else {
                format!("{:.0} fps, no cap", self.page_fps)
            };
            limit_row(ui, t, "Frames", text, Some(self.page_fps / cap as f32));
        }
        // Awake tabs against the most allowed.
        let tabs = browser.tabs();
        let awake = tabs.iter().filter(|tab| !tab.is_asleep()).count();
        match limits.awake_tab_limit() {
            Some(max) => limit_row(
                ui,
                t,
                "Tabs",
                format!("{awake} of {max} awake"),
                Some(awake as f32 / max as f32),
            ),
            None => limit_row(ui, t, "Tabs", format!("{awake} awake, no cap"), None),
        }
        // The next tab to fall asleep for being unused.
        let now = Instant::now();
        let sleep_text = match limits.sleep_after() {
            None => "off".to_owned(),
            Some(after) => tabs
                .iter()
                .enumerate()
                .filter(|&(i, tab)| i != browser.active_index() && !tab.is_asleep())
                .map(|(_, tab)| after.saturating_sub(now.duration_since(tab.last_seen())))
                .min()
                .map_or("no tab waiting".to_owned(), |left| {
                    format!("next in {}", minutes(left))
                }),
        };
        limit_row(ui, t, "Sleep", sleep_text, None);
        // The hungriest page's script memory against the per-page cap.
        let biggest_script = self.pages.as_ref().map(|pages| {
            tabs.iter()
                .filter(|tab| !tab.is_asleep())
                .filter_map(|tab| pages.get(tab.url()?.as_str()))
                .map(|page| page.script)
                .max()
                .unwrap_or(0)
        });
        match (biggest_script, limits.limit_page_script_memory) {
            (None, _) => limit_row(ui, t, "Scripts", "measuring…".into(), None),
            (Some(bytes), true) => {
                let cap = limits.page_script_memory_mb as f32;
                let used = bytes as f32 / MB;
                limit_row(
                    ui,
                    t,
                    "Scripts",
                    format!("{used:.0} of {cap:.0} MB (biggest page)"),
                    Some(used / cap),
                );
            }
            (Some(bytes), false) => limit_row(
                ui,
                t,
                "Scripts",
                format!("{:.0} MB biggest page, no cap", bytes as f32 / MB),
                None,
            ),
        }
        let threads = if limits.limit_worker_threads {
            format!("{} per pool", limits.worker_threads)
        } else {
            "Servo's default".to_owned()
        };
        limit_row(ui, t, "Threads", threads, None);
        limit_row(
            ui,
            t,
            "Redraws",
            format!("{:.0} window frames a second", self.window_fps),
            None,
        );

        heading(ui, t, "Tabs");
        let active = browser.active_index();
        for (i, tab) in tabs.iter().enumerate() {
            let state = if tab.is_asleep() {
                "Asleep"
            } else if i == active {
                "Active"
            } else {
                "Awake"
            };
            let memory = if tab.is_asleep() {
                "0 MB".to_owned()
            } else {
                match (&self.pages, tab.url()) {
                    (Some(pages), Some(url)) => pages.get(url.as_str()).map_or_else(
                        || "–".to_owned(),
                        |page| format!("~{:.0} MB", page.total as f32 / MB),
                    ),
                    _ => "…".to_owned(),
                }
            };
            ui.horizontal(|ui| {
                let state_color = match state {
                    "Active" => t.color.accent,
                    "Awake" => t.color.text,
                    _ => t.color.text_weak,
                };
                ui.label(
                    RichText::new(format!("{state:<6}"))
                        .monospace()
                        .color(state_color),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(memory).monospace());
                    ui.add(egui::Label::new(tab.title()).truncate());
                });
            })
            .response
            .on_hover_text(
                "Memory Servo measured for this page's scripts, structure, layout and \
                 styles. The engine, fonts, images and the window are shared by every tab, \
                 so the tabs add up to less than the total.",
            );
        }

        if editor_open {
            ui.add_space(8.0);
            return ui
                .add(Button::new("Style"))
                .on_hover_text("Edit this window's colours and sizes in the theme editor")
                .clicked();
        }
        false
    }
}

const MB: f32 = 1024.0 * 1024.0;

fn push(history: &mut VecDeque<f32>, value: f32) {
    if history.len() == HISTORY {
        history.pop_front();
    }
    history.push_back(value);
}

/// "12 min", or "under a minute".
fn minutes(left: Duration) -> String {
    match left.as_secs() / 60 {
        0 => "under a minute".to_owned(),
        n => format!("{n} min"),
    }
}

fn heading(ui: &mut Ui, t: &Tokens, text: &str) {
    ui.add_space(8.0);
    ui.label(
        RichText::new(text)
            .strong()
            .size(t.font.body)
            .color(t.color.text_strong),
    );
}

/// A label with a small line graph of recent readings under it. `top` is the graph's top
/// value, or the highest reading when None.
fn graph_row(ui: &mut Ui, t: &Tokens, label: &str, history: &VecDeque<f32>, top: Option<f32>) {
    ui.label(label);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(
        rect,
        t.rounding.widget,
        Color32::from(t.color.usage_meter_track),
    );
    if history.len() < 2 {
        return;
    }
    let low = if top.is_some() {
        0.0
    } else {
        history.iter().copied().fold(f32::MAX, f32::min) * 0.9
    };
    let high = top
        .unwrap_or_else(|| history.iter().copied().fold(0.0, f32::max))
        .max(low + 1.0);
    let step = rect.width() / (HISTORY - 1) as f32;
    let start = rect.right() - step * (history.len() - 1) as f32;
    let points: Vec<egui::Pos2> = history
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let y = rect.bottom() - 3.0 - (v - low) / (high - low) * (rect.height() - 6.0);
            egui::pos2(start + step * i as f32, y)
        })
        .collect();
    painter.add(egui::Shape::line(
        points,
        Stroke::new(1.5, Color32::from(t.color.usage_meter)),
    ));
}

/// One limit: its one-word name, how it stands, and a meter when it has a cap.
fn limit_row(ui: &mut Ui, t: &Tokens, name: &str, text: String, fraction: Option<f32>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{name:<8}")).monospace());
        ui.label(text);
    });
    if let Some(fraction) = fraction {
        meter(ui, t, fraction);
    }
}

/// A bar filled to `fraction` of its width, in the warning colour once nearly full.
fn meter(ui: &mut Ui, t: &Tokens, fraction: f32) {
    let fraction = fraction.clamp(0.0, 1.0);
    let size = vec2(ui.available_width(), t.size.usage_meter_height);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let radius = t.size.usage_meter_height / 2.0;
    let painter = ui.painter();
    painter.rect_filled(rect, radius, Color32::from(t.color.usage_meter_track));
    if fraction > 0.0 {
        let fill = if fraction >= HIGH {
            t.color.usage_meter_high
        } else {
            t.color.usage_meter
        };
        let mut filled = rect;
        filled.set_width((rect.width() * fraction).max(rect.height()));
        painter.rect_filled(filled, radius, Color32::from(fill));
    }
}

/// The Usage button for the toolbar.
pub fn toolbar_button(ui: &mut Ui, t: &Tokens, open: bool) -> Option<Action> {
    let cmd = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    let icon = crate::theme::icons::Icon::Usage;
    crate::chrome::icon_button(ui, t, icon, t.size.nav_button, open, true)
        .on_hover_text(format!(
            "Usage: see what the browser is using right now ({cmd}+Shift+U)"
        ))
        .clicked()
        .then_some(Action::ToggleUsage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use servo::profile_traits::mem::{MemoryReport, Report};

    fn report(path: &[&str], kind: ReportKind, size: usize) -> Report {
        Report {
            path: path.iter().map(|p| (*p).to_owned()).collect(),
            kind,
            size,
        }
    }

    #[test]
    fn memory_is_shared_out_per_page() {
        let result = MemoryReportResult {
            results: vec![MemoryReport {
                pid: 1,
                is_main_process: true,
                reports: vec![
                    report(
                        &["url(https://a.test/)", "layout-thread", "stylist"],
                        ReportKind::ExplicitJemallocHeapSize,
                        1000,
                    ),
                    report(
                        &["url(https://a.test/, https://b.test/)", "js", "gc-heap"],
                        ReportKind::ExplicitNonHeapSize,
                        4000,
                    ),
                    report(&["resident"], ReportKind::NonExplicitSize, 9_000_000),
                    report(
                        &["url(https://a.test/)", "js", "resident-ish"],
                        ReportKind::NonExplicitSize,
                        7777,
                    ),
                    report(
                        &["webrender", "display-list"],
                        ReportKind::ExplicitJemallocHeapSize,
                        50,
                    ),
                ],
            }],
        };
        let pages = page_memory(&result);
        assert_eq!(pages.len(), 2);
        assert_eq!(
            pages["https://a.test/"],
            PageBytes {
                total: 3000,
                script: 2000
            }
        );
        assert_eq!(
            pages["https://b.test/"],
            PageBytes {
                total: 2000,
                script: 2000
            }
        );
    }

    #[test]
    fn history_keeps_the_latest_readings() {
        let mut history = VecDeque::new();
        for i in 0..(HISTORY + 5) {
            push(&mut history, i as f32);
        }
        assert_eq!(history.len(), HISTORY);
        assert_eq!(history.front(), Some(&5.0));
        assert_eq!(minutes(Duration::from_secs(30)), "under a minute");
        assert_eq!(minutes(Duration::from_secs(12 * 60 + 5)), "12 min");
    }
}
