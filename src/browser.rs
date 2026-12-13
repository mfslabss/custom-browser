//! Servo web views (one per tab), rendered off-screen and handed to the egui chrome as an
//! image.
//!
//! Servo draws with OpenGL, while the chrome draws with wgpu. The simplest path that works
//! on Linux, macOS and Windows alike is to let Servo paint on the GPU into its own
//! off-screen GL context ([`PageRenderingContext`]), read each finished frame into one
//! reused buffer, and copy that into the texture the window draws. Frames are only read
//! when Servo says the page changed. Sharing the GL texture with wgpu directly (no copy at
//! all) needs separate code for each operating system and is a possible later step.
//!
//! All tabs share that one rendering context. Only the selected tab's web view is shown in
//! it; the others are hidden, so Servo stops painting (and throttles) them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use euclid::Scale;
use servo::{
    CreateNewWebViewRequest, EventLoopWaker, InputEvent, LoadStatus, RenderingContext, Servo,
    ServoBuilder, WebView, WebViewBuilder, WebViewDelegate, WebViewId,
};
use url::Url;
use winit::dpi::PhysicalSize;
use winit::window::Window;

use crate::frame_stats::PageFrameTimes;
use crate::page_context::{PageRenderingContext, Renderer};

/// Wakes the app's event loop from Servo's background threads, so it can call
/// [`Browser::spin`] on the main thread.
#[derive(Clone)]
struct Waker(Arc<dyn Fn() + Send + Sync>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        (self.0)();
    }
}

/// Receives page notifications from Servo for every tab. Per-page facts (URL, title, load
/// state, history) are read straight from the [`WebView`]; this only keeps what Servo
/// hands over once and the browser has to act on.
struct Delegate {
    window: Arc<Window>,
    rendering_context: Rc<PageRenderingContext>,
    frame_ready: Cell<bool>,
    /// Web views a page opened (a link with `target="_blank"`, or `window.open`).
    opened: RefCell<Vec<WebView>>,
    /// Web views whose page called `window.close()`.
    closed: RefCell<Vec<WebViewId>>,
    /// Words submitted from the start page's search box, for the search layer.
    searches: RefCell<Vec<(WebViewId, String)>>,
    /// Pages that finished loading or changed their title, for history.
    page_events: RefCell<Vec<PageEvent>>,
}

/// Something history needs to know about a page.
#[derive(Debug, Clone, PartialEq)]
pub enum PageEvent {
    /// A page finished loading: its address and title.
    Loaded(Url, String),
    /// A page changed its title.
    Title(Url, String),
}

impl WebViewDelegate for Delegate {
    fn notify_new_frame_ready(&self, _webview: WebView) {
        self.frame_ready.set(true);
        self.window.request_redraw();
    }

    fn notify_load_status_changed(&self, webview: WebView, status: LoadStatus) {
        if status == LoadStatus::Complete
            && let Some(url) = webview.url()
        {
            let title = webview.page_title().unwrap_or_default();
            self.page_events
                .borrow_mut()
                .push(PageEvent::Loaded(url, title));
        }
        self.window.request_redraw();
    }

    fn notify_page_title_changed(&self, webview: WebView, title: Option<String>) {
        if let (Some(url), Some(title)) = (webview.url(), title) {
            self.page_events
                .borrow_mut()
                .push(PageEvent::Title(url, title));
        }
        self.window.request_redraw();
    }

    fn notify_url_changed(&self, _webview: WebView, _url: Url) {
        self.window.request_redraw();
    }

    fn notify_history_changed(&self, _webview: WebView, _entries: Vec<Url>, _current: usize) {
        self.window.request_redraw();
    }

    fn notify_cursor_changed(&self, _webview: WebView, _cursor: servo::Cursor) {
        self.window.request_redraw();
    }

    fn notify_closed(&self, webview: WebView) {
        self.closed.borrow_mut().push(webview.id());
        self.window.request_redraw();
    }

    fn request_navigation(&self, webview: WebView, request: servo::NavigationRequest) {
        // The start page's search box submits to a reserved address. Catch it and let the
        // browser's own search layer decide where the words go.
        if let Some(query) = crate::search::internal_query(&request.url) {
            request.deny();
            self.searches.borrow_mut().push((webview.id(), query));
            self.window.request_redraw();
        } else {
            request.allow();
        }
    }

    fn request_create_new(&self, parent: WebView, request: CreateNewWebViewRequest) {
        let webview = request
            .builder(self.rendering_context.clone())
            .hidpi_scale_factor(parent.hidpi_scale_factor())
            .delegate(parent.delegate())
            .build();
        // The new web view must stay alive, or Servo drops it straight away. It becomes a
        // tab in [`Browser::update`].
        self.opened.borrow_mut().push(webview);
        self.window.request_redraw();
    }
}

pub struct Browser {
    servo: Servo,
    rendering_context: Rc<PageRenderingContext>,
    delegate: Rc<Delegate>,
    /// One web view per tab, in tab-strip order. Never empty.
    tabs: Vec<WebView>,
    active: usize,
    scale: f64,
}

impl Browser {
    pub fn new(
        window: Arc<Window>,
        wake: impl Fn() + Send + Sync + 'static,
        url: Url,
        size: PhysicalSize<u32>,
    ) -> Result<Self, String> {
        let rendering_context = Rc::new(PageRenderingContext::new(size, Renderer::from_env())?);
        rendering_context
            .make_current()
            .map_err(|e| format!("make Servo GL context current: {e:?}"))?;

        let servo = ServoBuilder::default()
            .event_loop_waker(Box::new(Waker(Arc::new(wake))))
            .build();
        servo.setup_logging();

        let delegate = Rc::new(Delegate {
            window: window.clone(),
            rendering_context: rendering_context.clone(),
            frame_ready: Cell::new(false),
            opened: RefCell::new(Vec::new()),
            closed: RefCell::new(Vec::new()),
            searches: RefCell::new(Vec::new()),
            page_events: RefCell::new(Vec::new()),
        });
        let mut browser = Self {
            servo,
            rendering_context,
            delegate,
            tabs: Vec::new(),
            active: 0,
            scale: window.scale_factor(),
        };
        browser.open_tab(url);
        Ok(browser)
    }

    /// Let Servo process pending messages. Call this whenever the event loop wakes.
    pub fn spin(&self) {
        self.servo.spin_event_loop();
    }

    /// Turn tabs that pages opened or closed into real tab changes. Returns true if the
    /// tab list changed.
    pub fn update(&mut self) -> bool {
        let opened = std::mem::take(&mut *self.delegate.opened.borrow_mut());
        let closed = std::mem::take(&mut *self.delegate.closed.borrow_mut());
        let changed = !opened.is_empty() || !closed.is_empty();
        for webview in opened {
            // Put a page-opened tab right after the tab that opened it, and switch to it.
            let at = (self.active + 1).min(self.tabs.len());
            self.tabs.insert(at, webview);
            self.select(at);
        }
        for id in closed {
            if let Some(index) = self.tabs.iter().position(|w| w.id() == id) {
                self.close(index);
            }
        }
        changed
    }

    /// Searches submitted from pages since the last call: which tab, and the words.
    pub fn take_searches(&self) -> Vec<(WebViewId, String)> {
        std::mem::take(&mut *self.delegate.searches.borrow_mut())
    }

    /// Pages that loaded or changed title since the last call, in order, for history.
    pub fn take_page_events(&self) -> Vec<PageEvent> {
        std::mem::take(&mut *self.delegate.page_events.borrow_mut())
    }

    /// Open `url` in a new tab after the current one, and switch to it.
    pub fn open_tab(&mut self, url: Url) {
        let webview = WebViewBuilder::new(&self.servo, self.rendering_context.clone())
            .url(url)
            .hidpi_scale_factor(Scale::new(self.scale as f32))
            .delegate(self.delegate.clone())
            .build();
        let at = if self.tabs.is_empty() {
            0
        } else {
            self.active + 1
        };
        self.tabs.insert(at, webview);
        self.select(at);
    }

    /// Switch to the tab at `index`.
    pub fn select(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        self.active = index;
        for (i, webview) in self.tabs.iter().enumerate() {
            if i == index {
                webview.show();
            } else {
                webview.hide();
                webview.set_focused(false);
            }
        }
        // Repaint straight away so the old tab's picture does not linger.
        self.delegate.frame_ready.set(true);
        self.delegate.window.request_redraw();
    }

    /// Close the tab at `index`. Returns false (and closes nothing) if it is the last tab,
    /// so there is always a page to show.
    pub fn close(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() || self.tabs.len() == 1 {
            return false;
        }
        // Dropping the last handle to a web view makes Servo shut it down.
        self.tabs.remove(index);
        let active = if index < self.active || self.active >= self.tabs.len() {
            self.active.saturating_sub(1)
        } else {
            self.active
        };
        self.select(active);
        true
    }

    pub fn tabs(&self) -> &[WebView] {
        &self.tabs
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    /// The selected tab's web view. Use it for back, forward, reload, load and input.
    pub fn active(&self) -> &WebView {
        &self.tabs[self.active]
    }

    /// Send a mouse or keyboard event to the selected tab's page.
    pub fn send_input(&self, event: InputEvent) {
        self.active().notify_input_event(event);
    }

    /// Size of the page area in physical pixels.
    pub fn size(&self) -> PhysicalSize<u32> {
        self.rendering_context.size()
    }

    pub fn resize(&self, size: PhysicalSize<u32>) {
        if size.width > 0 && size.height > 0 && size != self.size() {
            // All tabs share the rendering context, so resizing one resizes them all.
            self.active().resize(size);
        }
    }

    pub fn set_scale_factor(&mut self, scale: f64) {
        self.scale = scale;
        for webview in &self.tabs {
            webview.set_hidpi_scale_factor(Scale::new(scale as f32));
        }
    }

    pub fn load_complete(&self) -> bool {
        self.active().load_status() == LoadStatus::Complete
    }

    /// If Servo produced a new frame since the last call, paint it and read its pixels
    /// into `pixels` (bottom row first, see [`PageRenderingContext::read_frame_into`]).
    /// Returns the frame's size. With `timed`, waits for painting to finish before reading,
    /// so the two can be timed apart.
    pub fn take_frame(
        &self,
        pixels: &mut Vec<u8>,
        timed: bool,
    ) -> Option<(PhysicalSize<u32>, PageFrameTimes)> {
        if !self.delegate.frame_ready.replace(false) {
            return None;
        }
        if let Err(e) = self.rendering_context.make_current() {
            eprintln!("Servo GL context lost: {e:?}");
            return None;
        }
        let start = Instant::now();
        self.active().paint();
        if timed {
            self.rendering_context.finish();
        }
        let paint = start.elapsed();
        let start = Instant::now();
        let size = self.rendering_context.read_frame_into(pixels);
        self.rendering_context.present();
        let read = start.elapsed();
        size.map(|size| (size, PageFrameTimes { paint, read }))
    }
}
