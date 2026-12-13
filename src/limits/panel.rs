//! The Limits panel: every limit with an on/off switch and a slider. Changes take effect at
//! once and are saved to the limits file shortly after the last one.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{RichText, Slider, Ui};

use super::{
    AWAKE_TABS_RANGE, BACKGROUND_FPS_RANGE, BROWSER_MB_RANGE, FPS_RANGE, Limits, SCRIPT_MB_RANGE,
    SLEEP_MINUTES_RANGE, THREADS_RANGE,
};

/// How long after the last change the file is saved.
const SAVE_DELAY: Duration = Duration::from_millis(600);

pub struct LimitsPanel {
    pub open: bool,
    /// The limits in use. The panel changes them; the app applies and saves them.
    pub limits: Limits,
    /// The limits the browser started with (worker threads only change on restart).
    started_with: Limits,
    /// The limits file, for saving.
    pub path: PathBuf,
    /// The latest memory and CPU readout.
    pub usage: Option<String>,
    save_due: Option<Instant>,
    /// What happened at the last save, to show under the controls.
    last_save: Option<Result<(), String>>,
}

impl LimitsPanel {
    pub fn new(limits: Limits, path: PathBuf) -> Self {
        Self {
            open: false,
            started_with: limits.clone(),
            limits,
            path,
            usage: None,
            save_due: None,
            last_save: None,
        }
    }

    /// Save the limits to the file now.
    pub fn save(&mut self) {
        let result = super::save(&self.path, &self.limits);
        match &result {
            Ok(()) => println!("limits: saved {}", self.path.display()),
            Err(err) => eprintln!("limits: {err}"),
        }
        self.save_due = None;
        self.last_save = Some(result);
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    /// When the changes should be saved, if there are unsaved ones.
    pub fn save_due(&self) -> Option<Instant> {
        self.save_due
    }

    /// The limits as one compact list of switches and sliders, for the Usage window, so
    /// they can be changed right next to the live readout. Returns true if one changed.
    pub fn compact(&mut self, ui: &mut Ui) -> bool {
        let before = self.limits.clone();
        let l = &mut self.limits;
        let row = |ui: &mut Ui, on: &mut bool, label: &str, add: &mut dyn FnMut(&mut Ui)| {
            ui.horizontal(|ui| {
                ui.checkbox(on, label);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(*on, |ui| {
                        ui.style_mut().spacing.slider_width = 90.0;
                        add(ui)
                    });
                });
            });
        };
        row(ui, &mut l.limit_frame_rate, "Frame rate", &mut |ui| {
            ui.add(Slider::new(&mut l.frame_rate, FPS_RANGE).suffix(" fps"));
        });
        row(ui, &mut l.limit_awake_tabs, "Awake tabs", &mut |ui| {
            ui.add(Slider::new(&mut l.max_awake_tabs, AWAKE_TABS_RANGE));
        });
        row(ui, &mut l.sleep_unused_tabs, "Sleep unused", &mut |ui| {
            ui.add(
                Slider::new(&mut l.sleep_after_minutes, SLEEP_MINUTES_RANGE)
                    .logarithmic(true)
                    .suffix(" min"),
            );
        });
        row(
            ui,
            &mut l.limit_page_script_memory,
            "Script memory",
            &mut |ui| {
                ui.add(Slider::new(&mut l.page_script_memory_mb, SCRIPT_MB_RANGE).suffix(" MB"));
            },
        );
        row(
            ui,
            &mut l.slow_down_in_background,
            "In background",
            &mut |ui| {
                ui.add(
                    Slider::new(&mut l.background_frame_rate, BACKGROUND_FPS_RANGE).suffix(" fps"),
                );
            },
        );
        ui.checkbox(&mut l.pause_when_minimized, "Pause when minimised");
        let changed = self.limits != before;
        if changed {
            self.save_due = Some(Instant::now() + SAVE_DELAY);
        }
        changed
    }

    /// Draw the panel. Returns true if a limit changed.
    pub fn panel(&mut self, ui: &mut Ui) -> bool {
        let before = self.limits.clone();
        let file_name = self.path.display().to_string();
        let started_with = &self.started_with;
        let limits = &mut self.limits;
        let mut close = false;
        ui.horizontal(|ui| {
            ui.heading("Limits");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Done").clicked() {
                    close = true;
                }
            });
        });
        ui.label("Keep the browser light. Changes work straight away and are saved for next time.");
        if let Some(usage) = &self.usage {
            ui.label(RichText::new(format!("Using now: {usage}")).strong());
        }

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                section(ui, "Animation and video");
                switch(
                    ui,
                    &mut limits.limit_frame_rate,
                    "Limit the frame rate",
                    "Pages draw at most this many frames a second. 60 looks smooth; 30 saves more.",
                );
                slider(ui, limits.limit_frame_rate, |ui| {
                    ui.add(Slider::new(&mut limits.frame_rate, FPS_RANGE).suffix(" fps"))
                });
                switch(
                    ui,
                    &mut limits.slow_down_in_background,
                    "Slow down when another window is in front",
                    "0 stops animations until you come back to the browser.",
                );
                slider(ui, limits.slow_down_in_background, |ui| {
                    ui.add(
                        Slider::new(&mut limits.background_frame_rate, BACKGROUND_FPS_RANGE)
                            .suffix(" fps"),
                    )
                });
                switch(
                    ui,
                    &mut limits.pause_when_minimized,
                    "Pause when the window is minimised",
                    "Animations stop while you can't see them.",
                );

                section(ui, "Tabs");
                switch(
                    ui,
                    &mut limits.limit_awake_tabs,
                    "Keep only a few tabs loaded",
                    "Opening one more puts the tab you used longest ago to sleep. A sleeping \
                     tab frees its memory and loads again when you click it.",
                );
                slider(ui, limits.limit_awake_tabs, |ui| {
                    ui.add(
                        Slider::new(&mut limits.max_awake_tabs, AWAKE_TABS_RANGE).suffix(" tabs"),
                    )
                });
                switch(
                    ui,
                    &mut limits.sleep_unused_tabs,
                    "Put unused tabs to sleep",
                    "After this many minutes without looking at them. Tabs playing sound \
                     or video stay awake.",
                );
                slider(ui, limits.sleep_unused_tabs, |ui| {
                    ui.add(
                        Slider::new(&mut limits.sleep_after_minutes, SLEEP_MINUTES_RANGE)
                            .logarithmic(true)
                            .suffix(" min"),
                    )
                });

                section(ui, "Engine");
                switch(
                    ui,
                    &mut limits.limit_worker_threads,
                    "Limit helper threads",
                    "Fewer threads use less memory; more can be faster on big pages.",
                );
                slider(ui, limits.limit_worker_threads, |ui| {
                    ui.add(
                        Slider::new(&mut limits.worker_threads, THREADS_RANGE).suffix(" threads"),
                    )
                });
                let threads_changed = limits.limit_worker_threads
                    != started_with.limit_worker_threads
                    || (limits.limit_worker_threads
                        && limits.worker_threads != started_with.worker_threads);
                if threads_changed {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "Restart the browser for this one to take effect.",
                    );
                }
                switch(
                    ui,
                    &mut limits.limit_page_script_memory,
                    "Limit each page's script memory",
                    "A page that needs more stops working, so leave this off unless you want \
                     it. Applies to pages opened after the change.",
                );
                slider(ui, limits.limit_page_script_memory, |ui| {
                    ui.add(
                        Slider::new(&mut limits.page_script_memory_mb, SCRIPT_MB_RANGE)
                            .suffix(" MB"),
                    )
                });

                switch(
                    ui,
                    &mut limits.limit_browser_memory,
                    "Limit the whole browser's memory",
                    "While the browser uses more than this, the tab you looked at longest ago \
                     goes to sleep (never the one on screen or one playing sound or video). \
                     Checked every few seconds.",
                );
                slider(ui, limits.limit_browser_memory, |ui| {
                    ui.add(
                        Slider::new(&mut limits.browser_memory_mb, BROWSER_MB_RANGE)
                            .logarithmic(true)
                            .suffix(" MB"),
                    )
                });

                section(ui, "Readout");
                switch(
                    ui,
                    &mut limits.show_usage_in_title,
                    "Show memory and CPU in the window title",
                    "Updated every 2 seconds.",
                );

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.button("Back to defaults").clicked() {
                        *limits = Limits::default();
                    }
                    match &self.last_save {
                        _ if self.save_due.is_some() => {
                            ui.weak("Saving…");
                        }
                        Some(Ok(())) => {
                            ui.weak(format!("Saved to {file_name}"));
                        }
                        Some(Err(err)) => {
                            ui.colored_label(ui.visuals().error_fg_color, err);
                        }
                        None => {
                            ui.weak(format!("Saved in {file_name}"));
                        }
                    }
                });
            });

        if close {
            self.toggle();
        }
        let changed = self.limits != before;
        if changed {
            self.save_due = Some(Instant::now() + SAVE_DELAY);
        }
        changed
    }
}

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(10.0);
    ui.separator();
    ui.label(RichText::new(title).strong().size(16.0));
}

/// An on/off switch with a plain explanation under it.
fn switch(ui: &mut Ui, on: &mut bool, label: &str, help: &str) {
    ui.add_space(6.0);
    ui.checkbox(on, label);
    ui.indent(label, |ui| {
        ui.weak(help);
    });
}

/// The number for a switch, greyed out while the switch is off.
fn slider(ui: &mut Ui, enabled: bool, add: impl FnOnce(&mut Ui) -> egui::Response) {
    ui.indent(("slider", ui.next_auto_id()), |ui| {
        ui.add_enabled_ui(enabled, |ui| {
            ui.style_mut().spacing.slider_width = 200.0;
            add(ui);
        });
    });
}
