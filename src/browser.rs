//! One Servo web view, rendered off-screen and handed to the egui chrome as an image.
//!
//! Servo draws with OpenGL, while the chrome draws with wgpu. The simplest path that works
//! on Linux, macOS and Windows alike is to let Servo render into its own off-screen GL
//! context ([`SoftwareRenderingContext`]), read the finished frame back to the CPU, and
//! upload it as an egui texture. That costs a GPU -> CPU -> GPU copy per new page frame,
//! which is fine for a first page but not for smooth video or animation. A later step can
//! replace it with zero-copy texture sharing per platform.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use euclid::Scale;
use servo::{
    DeviceIntRect, DevicePoint, EventLoopWaker, InputEvent, LoadStatus, Modifiers,
    RenderingContext, RgbaImage, Servo, ServoBuilder, SoftwareRenderingContext, WebView,
    WebViewBuilder, WebViewDelegate, WheelDelta, WheelEvent, WheelMode,
};
use url::Url;
use winit::dpi::PhysicalSize;
use winit::event_loop::EventLoopProxy;
use winit::window::Window;

/// Event sent to the winit loop when Servo has work to do on the main thread.
#[derive(Debug, Clone, Copy)]
pub struct WakeServo;

/// Wakes the winit event loop from Servo's background threads.
#[derive(Clone)]
struct Waker(EventLoopProxy<WakeServo>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        // Fails only when the event loop has already exited.
        let _ = self.0.send_event(WakeServo);
    }
}

/// Receives page notifications from Servo.
struct PageDelegate {
    window: Arc<Window>,
    frame_ready: Cell<bool>,
    load_complete: Cell<bool>,
    title: RefCell<Option<String>>,
    url: RefCell<Option<Url>>,
}

impl WebViewDelegate for PageDelegate {
    fn notify_new_frame_ready(&self, _webview: WebView) {
        self.frame_ready.set(true);
        self.window.request_redraw();
    }

    fn notify_load_status_changed(&self, _webview: WebView, status: LoadStatus) {
        if matches!(status, LoadStatus::Complete) {
            self.load_complete.set(true);
            self.window.request_redraw();
        }
    }

    fn notify_page_title_changed(&self, _webview: WebView, title: Option<String>) {
        *self.title.borrow_mut() = title;
        self.window.request_redraw();
    }

    fn notify_url_changed(&self, _webview: WebView, url: Url) {
        *self.url.borrow_mut() = Some(url);
        self.window.request_redraw();
    }
}

pub struct Browser {
    servo: Servo,
    rendering_context: Rc<SoftwareRenderingContext>,
    webview: WebView,
    delegate: Rc<PageDelegate>,
}

impl Browser {
    pub fn new(
        window: Arc<Window>,
        proxy: EventLoopProxy<WakeServo>,
        url: Url,
        size: PhysicalSize<u32>,
    ) -> Result<Self, String> {
        let size = PhysicalSize::new(size.width.max(1), size.height.max(1));
        let rendering_context = Rc::new(
            SoftwareRenderingContext::new(size)
                .map_err(|e| format!("create Servo GL context: {e:?}"))?,
        );
        rendering_context
            .make_current()
            .map_err(|e| format!("make Servo GL context current: {e:?}"))?;

        let servo = ServoBuilder::default()
            .event_loop_waker(Box::new(Waker(proxy)))
            .build();
        servo.setup_logging();

        let delegate = Rc::new(PageDelegate {
            window: window.clone(),
            frame_ready: Cell::new(false),
            load_complete: Cell::new(false),
            title: RefCell::new(None),
            url: RefCell::new(None),
        });
        let webview = WebViewBuilder::new(&servo, rendering_context.clone())
            .url(url)
            .hidpi_scale_factor(Scale::new(window.scale_factor() as f32))
            .delegate(delegate.clone())
            .build();

        Ok(Self {
            servo,
            rendering_context,
            webview,
            delegate,
        })
    }

    /// Let Servo process pending messages. Call this whenever the event loop wakes.
    pub fn spin(&self) {
        self.servo.spin_event_loop();
    }

    /// Size of the page area in physical pixels.
    pub fn size(&self) -> PhysicalSize<u32> {
        self.rendering_context.size()
    }

    pub fn resize(&self, size: PhysicalSize<u32>) {
        if size.width > 0 && size.height > 0 && size != self.size() {
            self.webview.resize(size);
        }
    }

    pub fn set_scale_factor(&self, scale: f64) {
        self.webview
            .set_hidpi_scale_factor(Scale::new(scale as f32));
    }

    pub fn load_complete(&self) -> bool {
        self.delegate.load_complete.get()
    }

    pub fn title(&self) -> Option<String> {
        self.delegate.title.borrow().clone()
    }

    pub fn url(&self) -> Option<Url> {
        self.delegate.url.borrow().clone()
    }

    /// If Servo produced a new frame since the last call, paint it and return its pixels.
    pub fn take_frame(&self) -> Option<RgbaImage> {
        if !self.delegate.frame_ready.replace(false) {
            return None;
        }
        if let Err(e) = self.rendering_context.make_current() {
            eprintln!("Servo GL context lost: {e:?}");
            return None;
        }
        self.webview.paint();
        let size = self.size();
        let rect = DeviceIntRect::from_size(euclid::size2(size.width as i32, size.height as i32));
        let image = self.rendering_context.read_to_image(rect);
        self.rendering_context.present();
        image
    }

    /// Scroll the page. `delta` is in pixels (positive y scrolls up, like winit).
    pub fn scroll(&self, dx: f64, dy: f64, mode: WheelMode, at: DevicePoint) {
        self.webview
            .notify_input_event(InputEvent::Wheel(WheelEvent::new(
                WheelDelta {
                    x: dx,
                    y: dy,
                    z: 0.0,
                    mode,
                },
                at.into(),
                Modifiers::default(),
            )));
    }
}
