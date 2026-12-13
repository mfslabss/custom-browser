//! The frame clock for page animations and video.
//!
//! Servo asks its [`RefreshDriver`] to call back when the next frame should start, and by
//! default uses a timer at 120 frames a second. [`Pacer`] replaces that timer with one
//! that runs at the rate the limits allow, which also limits how often the browser copies
//! a new page frame to the window. Its rate drops while the window is behind other
//! windows and stops while it is minimised (see [`Pacer::set_window`]).
//!
//! Servo takes the refresh driver from the rendering context, so [`PacedContext`] wraps
//! the real context and passes every other call straight through.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use euclid::default::Size2D as UntypedSize2D;
use servo::{DeviceIntRect, RefreshDriver, RenderingContext, RgbaImage};
use winit::dpi::PhysicalSize;

use super::Limits;

type FrameCallback = Box<dyn Fn() + Send + 'static>;

enum Message {
    /// Servo wants to hear when the next frame starts.
    Frame(FrameCallback),
    /// The frame rate changed.
    RateChanged,
}

/// Frame clock shared by every tab. Cheap to keep around: its thread sleeps until Servo
/// asks for a frame.
pub struct Pacer {
    sender: Sender<Message>,
    /// Frames per second right now; 0 means paused.
    fps: Arc<AtomicU32>,
    limits: RefCell<Limits>,
    /// The window is in front.
    focused: Cell<bool>,
    /// The window can be seen (not minimised or covered).
    visible: Cell<bool>,
}

impl Pacer {
    pub fn new(limits: &Limits) -> Self {
        let fps = Arc::new(AtomicU32::new(limits.front_fps()));
        let (sender, receiver) = mpsc::channel();
        let thread_fps = fps.clone();
        std::thread::Builder::new()
            .name("frame-pacer".to_owned())
            .spawn(move || run(&receiver, &thread_fps))
            .expect("could not start the frame pacer thread");
        Self {
            sender,
            fps,
            limits: RefCell::new(limits.clone()),
            focused: Cell::new(true),
            visible: Cell::new(true),
        }
    }

    /// Tell the pacer whether the window is in front (`focused`) and whether it can be
    /// seen at all (`visible`: not minimised or covered).
    pub fn set_window(&self, focused: bool, visible: bool) {
        self.focused.set(focused);
        self.visible.set(visible);
        self.update();
    }

    /// Use new limits from now on.
    pub fn set_limits(&self, limits: &Limits) {
        *self.limits.borrow_mut() = limits.clone();
        self.update();
    }

    fn update(&self) {
        let fps = frame_rate(
            &self.limits.borrow(),
            self.focused.get(),
            self.visible.get(),
        );
        if self.fps.swap(fps, Ordering::Relaxed) != fps {
            let _ = self.sender.send(Message::RateChanged);
        }
    }

    /// Frames per second right now; 0 means paused.
    pub fn fps(&self) -> u32 {
        self.fps.load(Ordering::Relaxed)
    }
}

impl RefreshDriver for Pacer {
    fn observe_next_frame(&self, start_frame_callback: FrameCallback) {
        let _ = self.sender.send(Message::Frame(start_frame_callback));
    }
}

/// The frame rate for the window's state.
fn frame_rate(limits: &Limits, focused: bool, visible: bool) -> u32 {
    if !visible && limits.pause_when_minimized {
        0
    } else if focused {
        limits.front_fps()
    } else {
        limits.back_fps()
    }
}

/// The pacer thread: collects frame requests and calls them all back at most once per
/// frame interval. Blocks (using no CPU) whenever no frame is wanted or the rate is 0.
fn run(receiver: &Receiver<Message>, fps: &AtomicU32) {
    let mut waiting: Vec<FrameCallback> = Vec::new();
    let now = Instant::now();
    let mut last_frame = now.checked_sub(Duration::from_secs(1)).unwrap_or(now);
    loop {
        let rate = fps.load(Ordering::Relaxed);
        let message = if waiting.is_empty() || rate == 0 {
            receiver.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            let due = last_frame + Duration::from_secs(1) / rate;
            receiver.recv_timeout(due.saturating_duration_since(Instant::now()))
        };
        match message {
            Ok(Message::Frame(callback)) => waiting.push(callback),
            Ok(Message::RateChanged) => {}
            Err(RecvTimeoutError::Timeout) => {
                last_frame = Instant::now();
                for callback in waiting.drain(..) {
                    callback();
                }
            }
            // The browser is shutting down.
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// A rendering context that hands Servo the [`Pacer`] as its frame clock and passes
/// everything else to the real context.
pub struct PacedContext {
    inner: Rc<dyn RenderingContext>,
    pacer: Rc<Pacer>,
}

impl PacedContext {
    pub fn new(inner: Rc<dyn RenderingContext>, pacer: Rc<Pacer>) -> Self {
        Self { inner, pacer }
    }
}

impl RenderingContext for PacedContext {
    fn prepare_for_rendering(&self) {
        self.inner.prepare_for_rendering();
    }

    fn read_to_image(&self, source_rectangle: DeviceIntRect) -> Option<RgbaImage> {
        self.inner.read_to_image(source_rectangle)
    }

    fn size(&self) -> PhysicalSize<u32> {
        self.inner.size()
    }

    fn resize(&self, size: PhysicalSize<u32>) {
        self.inner.resize(size);
    }

    fn present(&self) {
        self.inner.present();
    }

    fn make_current(&self) -> Result<(), surfman::Error> {
        self.inner.make_current()
    }

    fn gleam_gl_api(&self) -> Rc<dyn gleam::gl::Gl> {
        self.inner.gleam_gl_api()
    }

    fn glow_gl_api(&self) -> Arc<glow::Context> {
        self.inner.glow_gl_api()
    }

    fn create_texture(
        &self,
        surface: surfman::Surface,
    ) -> Option<(surfman::SurfaceTexture, u32, UntypedSize2D<i32>)> {
        self.inner.create_texture(surface)
    }

    fn destroy_texture(
        &self,
        surface_texture: surfman::SurfaceTexture,
    ) -> Option<surfman::Surface> {
        self.inner.destroy_texture(surface_texture)
    }

    fn connection(&self) -> Option<surfman::Connection> {
        self.inner.connection()
    }

    fn refresh_driver(&self) -> Option<Rc<dyn RefreshDriver>> {
        Some(self.pacer.clone())
    }

    fn adapter(&self) -> Option<surfman::Adapter> {
        self.inner.adapter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn rate_follows_window_state() {
        let limits = Limits::default();
        assert_eq!(frame_rate(&limits, true, true), 60);
        assert_eq!(frame_rate(&limits, false, true), 15);
        assert_eq!(frame_rate(&limits, true, false), 0);
        let no_pause = Limits {
            pause_when_minimized: false,
            ..Limits::default()
        };
        assert_eq!(frame_rate(&no_pause, false, false), 15);
    }

    #[test]
    fn frames_are_paced_and_paused() {
        let pacer = Pacer::new(&Limits {
            frame_rate: 20,
            ..Limits::default()
        });
        let count = Arc::new(AtomicUsize::new(0));
        let ask = |pacer: &Pacer| {
            let count = count.clone();
            pacer.observe_next_frame(Box::new(move || {
                count.fetch_add(1, Ordering::SeqCst);
            }));
        };

        // Both requests are answered.
        let start = Instant::now();
        ask(&pacer);
        ask(&pacer);
        while count.load(Ordering::SeqCst) < 2 {
            assert!(start.elapsed() < Duration::from_secs(2));
            std::thread::sleep(Duration::from_millis(1));
        }
        // The next frame comes no sooner than 1/20 s after the first.
        let first = Instant::now();
        ask(&pacer);
        while count.load(Ordering::SeqCst) < 3 {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(first.elapsed() >= Duration::from_millis(40));

        // Minimised: no frames until the window is back.
        pacer.set_window(true, false);
        assert_eq!(pacer.fps(), 0);
        ask(&pacer);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(count.load(Ordering::SeqCst), 3);
        pacer.set_window(true, true);
        let back = Instant::now();
        while count.load(Ordering::SeqCst) < 4 {
            assert!(back.elapsed() < Duration::from_secs(2));
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
