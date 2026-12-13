//! The browser's own resource limiter: keeps CPU, memory and frame rate down.
//!
//! Everything here is set in `settings/limits.json` (see [`Limits`]), or from the Limits
//! button in the toolbar. The parts:
//!
//! - [`pacer`]: the clock that tells Servo when to draw the next frame of an animation or
//!   video. Servo's own clock runs at 120 frames a second; ours runs at `frame_rate`, slows
//!   to `background_frame_rate` when the window is not in front, and stops while it is
//!   minimised. When nothing on the page moves, nothing ticks at all.
//! - [`sleep`]: which tabs to put to sleep. A sleeping tab's page is closed to free its
//!   memory and keeps only its address and title; clicking the tab loads it again. The
//!   tabs themselves are handled in `browser.rs`.
//! - Servo's own thread pools and JavaScript memory, capped through Servo preferences
//!   ([`Limits::apply_to`]).
//! - [`usage`]: how much memory and CPU the browser uses, shown in the window title.
//! - [`panel`]: the Limits panel, where all of the above can be changed while browsing.

pub mod pacer;
pub mod panel;
pub mod sleep;
pub mod usage;

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The settings in `settings/limits.json`, also changed from the Limits panel in the
/// browser. Every limit has an on/off switch, and keeps its number while switched off.
/// Every field may be left out of the file, and then takes the default shown there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// Cap how many frames a second page animations and video may draw.
    pub limit_frame_rate: bool,
    /// That cap, while the window is in front.
    pub frame_rate: u32,
    /// Use a lower cap while another window is in front.
    pub slow_down_in_background: bool,
    /// That lower cap. 0 stops animations until the window is in front again.
    pub background_frame_rate: u32,
    /// Stop animations completely while the window is minimised or covered.
    pub pause_when_minimized: bool,
    /// Keep at most `max_awake_tabs` tabs loaded. One more puts the tab used longest ago
    /// to sleep.
    pub limit_awake_tabs: bool,
    pub max_awake_tabs: usize,
    /// Put a tab to sleep once it has not been looked at for `sleep_after_minutes`.
    pub sleep_unused_tabs: bool,
    pub sleep_after_minutes: u32,
    /// Cap the threads in each of Servo's worker pools (page layout, drawing, networking).
    /// Fewer threads use less memory, more can be faster on big pages. Needs a restart.
    pub limit_worker_threads: bool,
    pub worker_threads: u32,
    /// Cap the memory, in megabytes (1 to 255), each page's JavaScript may use. A page that
    /// needs more stops working, so this is off unless you want it. Applies to pages
    /// opened after the change.
    pub limit_page_script_memory: bool,
    pub page_script_memory_mb: u32,
    /// Keep the whole browser under `browser_memory_mb`: while it is over, the tab seen
    /// longest ago goes to sleep (never the one on screen or one playing sound or video).
    pub limit_browser_memory: bool,
    pub browser_memory_mb: u32,
    /// Show the browser's memory and CPU use in the window title.
    pub show_usage_in_title: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            limit_frame_rate: true,
            frame_rate: 60,
            slow_down_in_background: true,
            background_frame_rate: 15,
            pause_when_minimized: true,
            limit_awake_tabs: true,
            max_awake_tabs: 5,
            sleep_unused_tabs: true,
            sleep_after_minutes: 15,
            limit_worker_threads: true,
            worker_threads: 2,
            limit_page_script_memory: false,
            page_script_memory_mb: 128,
            limit_browser_memory: false,
            browser_memory_mb: 1500,
            show_usage_in_title: true,
        }
    }
}

/// Frame rate used when the frame-rate limit is off: more than any screen shows.
pub const MAX_FPS: u32 = 240;
/// Ranges the numbers must be in. The Limits panel's sliders use them too.
pub const FPS_RANGE: std::ops::RangeInclusive<u32> = 1..=MAX_FPS;
pub const BACKGROUND_FPS_RANGE: std::ops::RangeInclusive<u32> = 0..=MAX_FPS;
pub const AWAKE_TABS_RANGE: std::ops::RangeInclusive<usize> = 1..=50;
pub const SLEEP_MINUTES_RANGE: std::ops::RangeInclusive<u32> = 1..=720;
pub const THREADS_RANGE: std::ops::RangeInclusive<u32> = 1..=32;
pub const SCRIPT_MB_RANGE: std::ops::RangeInclusive<u32> = 16..=255;
pub const BROWSER_MB_RANGE: std::ops::RangeInclusive<u32> = 300..=32768;

impl Limits {
    fn check(&self) -> Result<(), String> {
        let range = |name: &str, ok: bool, lo: String, hi: String| {
            if ok {
                Ok(())
            } else {
                Err(format!("{name} must be {lo} to {hi}"))
            }
        };
        let r = |name: &str, v: u32, range_: &std::ops::RangeInclusive<u32>| {
            range(
                name,
                range_.contains(&v),
                range_.start().to_string(),
                range_.end().to_string(),
            )
        };
        r("frame_rate", self.frame_rate, &FPS_RANGE)?;
        r(
            "background_frame_rate",
            self.background_frame_rate,
            &BACKGROUND_FPS_RANGE,
        )?;
        range(
            "max_awake_tabs",
            AWAKE_TABS_RANGE.contains(&self.max_awake_tabs),
            AWAKE_TABS_RANGE.start().to_string(),
            AWAKE_TABS_RANGE.end().to_string(),
        )?;
        r(
            "sleep_after_minutes",
            self.sleep_after_minutes,
            &SLEEP_MINUTES_RANGE,
        )?;
        r("worker_threads", self.worker_threads, &THREADS_RANGE)?;
        r(
            "page_script_memory_mb",
            self.page_script_memory_mb,
            &SCRIPT_MB_RANGE,
        )?;
        r(
            "browser_memory_mb",
            self.browser_memory_mb,
            &BROWSER_MB_RANGE,
        )?;
        Ok(())
    }

    /// Frame rate while the window is in front.
    pub fn front_fps(&self) -> u32 {
        if self.limit_frame_rate {
            self.frame_rate
        } else {
            MAX_FPS
        }
    }

    /// Frame rate while another window is in front (never more than in front).
    pub fn back_fps(&self) -> u32 {
        if self.slow_down_in_background {
            self.background_frame_rate.min(self.front_fps())
        } else {
            self.front_fps()
        }
    }

    /// Most tabs kept awake, if limited.
    pub fn awake_tab_limit(&self) -> Option<usize> {
        self.limit_awake_tabs.then_some(self.max_awake_tabs)
    }

    /// How long a tab may go unseen before it sleeps, if ever.
    pub fn sleep_after(&self) -> Option<Duration> {
        self.sleep_unused_tabs
            .then(|| Duration::from_secs(u64::from(self.sleep_after_minutes) * 60))
    }

    /// The most memory the whole browser may use, in bytes, if limited.
    pub fn browser_memory_limit(&self) -> Option<u64> {
        self.limit_browser_memory
            .then(|| u64::from(self.browser_memory_mb) * 1024 * 1024)
    }

    /// Put the thread and memory limits into Servo's preferences. The thread pools are
    /// made when Servo starts, so changing them later needs a restart.
    pub fn apply_to(&self, prefs: &mut servo::Preferences) {
        if self.limit_worker_threads {
            let n = u64::from(self.worker_threads);
            prefs.thread_pool_workers_max = n;
            prefs.thread_pool_webrender_workers_max = n;
            prefs.thread_pool_async_runtime_workers_max = n;
            prefs.thread_pool_canvas_workers = n;
        }
        prefs.js_mem_max = if self.limit_page_script_memory {
            i64::from(self.page_script_memory_mb)
        } else {
            -1
        };
    }

    /// Text for the terminal at start-up.
    pub fn summary(&self) -> String {
        let on = |on: bool, text: String| if on { text } else { "off".to_owned() };
        format!(
            "frame rate {}, background {}, awake tabs {}, sleep after {}, worker threads {}",
            on(self.limit_frame_rate, format!("{} fps", self.frame_rate)),
            on(
                self.slow_down_in_background,
                format!("{} fps", self.back_fps())
            ),
            on(self.limit_awake_tabs, self.max_awake_tabs.to_string()),
            on(
                self.sleep_unused_tabs,
                format!("{} min", self.sleep_after_minutes)
            ),
            on(self.limit_worker_threads, self.worker_threads.to_string()),
        )
    }
}

/// Write the limits to `path`, replacing what was there.
pub fn save(path: &Path, limits: &Limits) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("cannot save {}: {e}", path.display());
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    let mut text = serde_json::to_string_pretty(limits).map_err(|e| e.to_string())?;
    text.push('\n');
    std::fs::write(path, text).map_err(fail)
}

/// Environment variable that points at a different limits file.
pub const PATH_ENV: &str = "CUSTOM_BROWSER_LIMITS";
/// Where the limits are looked for when [`PATH_ENV`] is not set.
pub const DEFAULT_PATH: &str = "settings/limits.json";

pub fn settings_path() -> PathBuf {
    std::env::var_os(PATH_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_PATH))
}

/// The limits from the file if it is there and valid, otherwise the defaults. The second
/// value is a problem to tell the user about, if any.
pub fn load(path: &Path) -> (Limits, Option<String>) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return (Limits::default(), None);
    };
    let parsed = serde_json::from_str::<Limits>(&text)
        .map_err(|e| e.to_string())
        .and_then(|limits| limits.check().map(|()| limits));
    match parsed {
        Ok(limits) => (limits, None),
        Err(err) => (
            Limits::default(),
            Some(format!(
                "{}: {err}, so the built-in limits are used",
                path.display()
            )),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT_FILE: &str = include_str!("../../settings/limits.json");

    #[test]
    fn default_file_matches_built_in_limits() {
        let file: Limits = serde_json::from_str(DEFAULT_FILE).unwrap();
        assert_eq!(file, Limits::default());
        assert!(file.check().is_ok());
    }

    #[test]
    fn saved_file_reads_back() {
        let limits = Limits {
            frame_rate: 30,
            limit_awake_tabs: false,
            ..Limits::default()
        };
        let path = std::env::temp_dir().join(format!("limits-test-{}.json", std::process::id()));
        save(&path, &limits).unwrap();
        assert_eq!(load(&path), (limits, None));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn missing_fields_take_defaults() {
        let limits: Limits = serde_json::from_str(r#"{"frame_rate": 30}"#).unwrap();
        assert_eq!(limits.frame_rate, 30);
        assert_eq!(limits.max_awake_tabs, Limits::default().max_awake_tabs);
    }

    #[test]
    fn switches_turn_limits_off() {
        let off = Limits {
            limit_frame_rate: false,
            slow_down_in_background: false,
            limit_awake_tabs: false,
            sleep_unused_tabs: false,
            ..Limits::default()
        };
        assert_eq!(off.front_fps(), MAX_FPS);
        assert_eq!(off.back_fps(), MAX_FPS);
        assert_eq!(off.awake_tab_limit(), None);
        assert_eq!(off.sleep_after(), None);
        let slow = Limits {
            frame_rate: 30,
            background_frame_rate: 50,
            ..Limits::default()
        };
        assert_eq!(slow.back_fps(), 30);
    }

    #[test]
    fn bad_values_are_refused() {
        let bad = |json: &str| {
            serde_json::from_str::<Limits>(json)
                .map_err(|e| e.to_string())
                .and_then(|l| l.check())
                .is_err()
        };
        assert!(bad(r#"{"frame_rate": 0}"#));
        assert!(bad(r#"{"frame_rate": 1000}"#));
        assert!(bad(r#"{"max_awake_tabs": 0}"#));
        assert!(bad(r#"{"page_script_memory_mb": 300}"#));
        assert!(bad(r#"{"browser_memory_mb": 100}"#));
        assert!(bad(r#"{"framerate": 30}"#));
        assert!(!bad(
            r#"{"background_frame_rate": 0, "limit_awake_tabs": false}"#
        ));
    }

    #[test]
    fn prefs_follow_limits() {
        let mut prefs = servo::Preferences::default();
        let limits = Limits {
            worker_threads: 3,
            limit_page_script_memory: true,
            page_script_memory_mb: 128,
            ..Limits::default()
        };
        limits.apply_to(&mut prefs);
        assert_eq!(prefs.thread_pool_workers_max, 3);
        assert_eq!(prefs.js_mem_max, 128);

        let mut untouched = servo::Preferences::default();
        Limits {
            limit_worker_threads: false,
            ..Limits::default()
        }
        .apply_to(&mut untouched);
        assert_eq!(
            untouched.thread_pool_workers_max,
            servo::Preferences::default().thread_pool_workers_max
        );
        assert_eq!(untouched.js_mem_max, -1);
    }
}
