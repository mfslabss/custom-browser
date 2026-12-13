//! Optional timing of page drawing, to see what each frame costs.
//!
//! Set `CUSTOM_BROWSER_FRAME_STATS=1` and the browser prints a line like this to the
//! terminal every two seconds while the page is changing:
//!
//! ```text
//! frame stats: 58.5 page frames/s | per page frame: paint 2.1 ms, copy out 0.9 ms, upload 0.4 ms | whole window frame 4.0 ms
//! ```
//!
//! *paint* is Servo drawing the page, *copy out* is reading the finished page out of
//! Servo's GL context, *upload* is handing it to the GPU texture the window draws, and
//! *whole window frame* is one complete window redraw (chrome and page). Nothing is
//! measured or printed when the variable is unset.

use std::time::{Duration, Instant};

const REPORT_EVERY: Duration = Duration::from_secs(2);

/// Running totals since the last printed line.
pub struct FrameStats {
    enabled: bool,
    since: Instant,
    page_frames: u32,
    window_frames: u32,
    paint: Duration,
    read: Duration,
    upload: Duration,
    window: Duration,
}

/// How long the steps of one new page frame took.
#[derive(Clone, Copy, Default)]
pub struct PageFrameTimes {
    pub paint: Duration,
    pub read: Duration,
}

impl FrameStats {
    pub fn from_env() -> Self {
        Self {
            enabled: std::env::var_os("CUSTOM_BROWSER_FRAME_STATS").is_some_and(|v| v != "0"),
            since: Instant::now(),
            page_frames: 0,
            window_frames: 0,
            paint: Duration::ZERO,
            read: Duration::ZERO,
            upload: Duration::ZERO,
            window: Duration::ZERO,
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// A new page frame was painted, read and uploaded.
    pub fn page_frame(&mut self, times: PageFrameTimes, upload: Duration) {
        self.page_frames += 1;
        self.paint += times.paint;
        self.read += times.read;
        self.upload += upload;
    }

    /// A whole window frame finished, taking `took`. Prints a line every two seconds.
    pub fn window_frame(&mut self, took: Duration) {
        if !self.enabled {
            return;
        }
        self.window_frames += 1;
        self.window += took;
        let elapsed = self.since.elapsed();
        if elapsed < REPORT_EVERY {
            return;
        }
        let ms = |d: Duration, n: u32| d.as_secs_f64() * 1000.0 / f64::from(n.max(1));
        println!(
            "frame stats: {:.1} page frames/s | per page frame: paint {:.2} ms, copy out {:.2} ms, upload {:.2} ms | whole window frame {:.2} ms",
            f64::from(self.page_frames) / elapsed.as_secs_f64(),
            ms(self.paint, self.page_frames),
            ms(self.read, self.page_frames),
            ms(self.upload, self.page_frames),
            ms(self.window, self.window_frames),
        );
        *self = Self {
            enabled: true,
            ..Self::from_env()
        };
    }
}
