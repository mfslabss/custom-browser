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
//!
//! Tabs not looked at for a while are put to sleep to save memory (see [`crate::limits`]):
//! the web view is closed and only the address and title are kept. Selecting the tab
//! loads the page again (its back/forward history starts afresh).

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use euclid::Scale;
use servo::{
    ConsoleLogLevel, CookieSource, CreateNewWebViewRequest, EventLoopWaker, InputEvent, JSValue,
    LoadStatus, MediaSessionEvent, MediaSessionPlaybackState, RenderingContext, Servo,
    ServoBuilder, UserContentManager, UserScript, WebResourceLoad, WebView, WebViewBuilder,
    WebViewDelegate, WebViewId,
};
use url::Url;
use winit::dpi::PhysicalSize;
use winit::window::Window;

use crate::downloads;
use crate::frame_stats::PageFrameTimes;
use crate::limits::{self, Limits, pacer::PacedContext, pacer::Pacer};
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
    /// The context new web views are built with (the shared one, with the frame pacer).
    rendering_context: Rc<dyn RenderingContext>,
    frame_ready: Cell<bool>,
    /// Web views a page opened (a link with `target="_blank"`, or `window.open`).
    opened: RefCell<Vec<WebView>>,
    /// Web views whose page called `window.close()`.
    closed: RefCell<Vec<WebViewId>>,
    /// Words submitted from the start page's search box, for the search layer.
    searches: RefCell<Vec<(WebViewId, String)>>,
    /// Web views playing sound or video, which are never put to sleep.
    playing: RefCell<HashSet<WebViewId>>,
    /// Pages that finished loading or changed their title, for history.
    page_events: RefCell<Vec<PageEvent>>,
    /// Dropdowns and dialogs pages asked for, for [`crate::popups`].
    popups: RefCell<Vec<crate::popups::Incoming>>,
    /// Scripts added to every page (the download-link catcher).
    user_content: Rc<UserContentManager>,
    /// Downloads asked for by the tabs, for [`crate::downloads`].
    downloads: RefCell<Vec<downloads::Request>>,
    page_messages: RefCell<downloads::PageMessages>,
    /// Tabs showing Servo's page for a file it couldn't show: (tab, address).
    unknown_content: Rc<RefCell<Vec<(WebViewId, Url)>>>,
    /// Wakes the event loop so held page loads are answered promptly.
    wake: Arc<dyn Fn() + Send + Sync>,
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
            if webview.page_title().is_none() {
                self.check_unknown_content(&webview, url.clone());
            }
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

    fn notify_media_session_event(&self, webview: WebView, event: MediaSessionEvent) {
        if let MediaSessionEvent::PlaybackStateChange(state) = event {
            let mut playing = self.playing.borrow_mut();
            if matches!(state, MediaSessionPlaybackState::Playing) {
                playing.insert(webview.id());
            } else {
                playing.remove(&webview.id());
            }
        }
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

    fn show_embedder_control(&self, webview: WebView, control: servo::EmbedderControl) {
        let url = webview.url();
        self.popups.borrow_mut().push(crate::popups::Incoming::Show(
            webview.id(),
            url,
            Box::new(control),
        ));
        self.window.request_redraw();
    }

    fn hide_embedder_control(&self, _webview: WebView, id: servo::EmbedderControlId) {
        self.popups
            .borrow_mut()
            .push(crate::popups::Incoming::Hide(id));
        self.window.request_redraw();
    }

    fn request_unload(&self, webview: WebView, request: servo::AllowOrDenyRequest) {
        let url = webview.url();
        self.popups
            .borrow_mut()
            .push(crate::popups::Incoming::Leave(webview.id(), url, request));
        self.window.request_redraw();
    }

    fn load_web_resource(&self, _webview: WebView, load: WebResourceLoad) {
        // A tab is about to load an address that may be a file: hold the load until the
        // downloader has asked the server (see `crate::downloads`). Other loads go on.
        if downloads::should_probe(load.request()) {
            self.downloads.borrow_mut().push(downloads::Request::Probe {
                load,
                cookies: None,
            });
            (self.wake)();
        }
    }

    fn show_console_message(&self, webview: WebView, _level: ConsoleLogLevel, message: String) {
        let mut requests = Vec::new();
        let page = webview.url();
        if !self
            .page_messages
            .borrow_mut()
            .read(&message, page.as_ref(), &mut requests)
        {
            // Pages' own console output, for debugging.
            if std::env::var_os("CUSTOM_BROWSER_CONSOLE").is_some() {
                println!("console: {message}");
            }
        } else if !requests.is_empty() {
            self.downloads.borrow_mut().extend(requests);
            (self.wake)();
        }
    }

    fn request_create_new(&self, parent: WebView, request: CreateNewWebViewRequest) {
        let webview = request
            .builder(self.rendering_context.clone())
            .user_content_manager(self.user_content.clone())
            .hidpi_scale_factor(parent.hidpi_scale_factor())
            .delegate(parent.delegate())
            .build();
        // The new web view must stay alive, or Servo drops it straight away. It becomes a
        // tab in [`Browser::update`].
        self.opened.borrow_mut().push(webview);
        self.window.request_redraw();
    }
}

/// Servo's start-up options. The only one changed is where Servo keeps cookies, saved
/// logins for HTTP sign-in prompts, local storage and the list of HTTPS-only sites:
/// `data/servo` (or `servo` inside `CUSTOM_BROWSER_DATA`). Without it Servo keeps them in
/// memory only, so every site forgets you were signed in when the browser restarts.
/// Servo writes the files when it shuts down, which happens when the window is closed.
fn servo_opts() -> servo::Opts {
    let dir = crate::store::data_dir().join("servo");
    let mut opts = servo::Opts::default();
    match std::fs::create_dir_all(&dir) {
        Ok(()) => opts.config_dir = Some(dir),
        Err(err) => eprintln!(
            "cookies won't be kept: can't create {}: {err}",
            dir.display()
        ),
    }
    opts
}

impl Delegate {
    /// Ask the page whether it is Servo's "Unknown content type" page, and if so remember
    /// it so the file is downloaded instead.
    fn check_unknown_content(&self, webview: &WebView, url: Url) {
        let found = self.unknown_content.clone();
        let wake = self.wake.clone();
        let id = webview.id();
        webview.evaluate_javascript(downloads::UNKNOWN_CONTENT_CHECK, move |result| {
            if let Ok(JSValue::String(mime)) = result {
                if mime == "blob" {
                    // A file the page made: the check handed it over itself and goes back.
                    return;
                }
                println!("{url} is a file ({mime}) the page view can't show; downloading it");
                found.borrow_mut().push((id, url));
                wake();
            }
        });
    }
}

/// One tab: its web view while awake, or what it showed while asleep.
pub struct Tab {
    webview: Option<WebView>,
    /// The web view's id while awake, and the last one it had while asleep.
    id: WebViewId,
    /// What the page was when the tab went to sleep.
    url: Option<Url>,
    title: Option<String>,
    /// When the tab was last on screen.
    last_seen: Instant,
}

impl Tab {
    fn new(webview: WebView) -> Self {
        Self {
            id: webview.id(),
            webview: Some(webview),
            url: None,
            title: None,
            last_seen: Instant::now(),
        }
    }

    pub fn id(&self) -> WebViewId {
        self.id
    }

    /// The tab's web view, unless the tab is asleep.
    pub fn webview(&self) -> Option<&WebView> {
        self.webview.as_ref()
    }

    pub fn is_asleep(&self) -> bool {
        self.webview.is_none()
    }

    /// When the tab was last on screen.
    pub fn last_seen(&self) -> Instant {
        self.last_seen
    }

    /// The page the tab shows, or showed when it went to sleep.
    pub fn url(&self) -> Option<Url> {
        match &self.webview {
            Some(webview) => webview.url(),
            None => self.url.clone(),
        }
    }

    /// Text for the tab strip: the page title, else its address, else "New tab".
    pub fn title(&self) -> String {
        if let Some(webview) = &self.webview {
            return crate::chrome::tab_title(webview);
        }
        let title = self.title.clone().unwrap_or_default();
        if !title.trim().is_empty() {
            return title;
        }
        let url = crate::address::display(self.url.as_ref());
        if url.is_empty() {
            "New tab".to_owned()
        } else {
            url
        }
    }
}

pub struct Browser {
    servo: Servo,
    rendering_context: Rc<PageRenderingContext>,
    /// `rendering_context` with the frame pacer, which every web view is built with.
    paced_context: Rc<dyn RenderingContext>,
    pacer: Rc<Pacer>,
    limits: Limits,
    delegate: Rc<Delegate>,
    /// One tab per entry, in tab-strip order. Never empty, and the selected one is awake.
    tabs: Vec<Tab>,
    active: usize,
    scale: f64,
}

impl Browser {
    pub fn new(
        window: Arc<Window>,
        wake: impl Fn() + Send + Sync + 'static,
        url: Url,
        size: PhysicalSize<u32>,
        limits: Limits,
        pages: &crate::popups::PageSettings,
    ) -> Result<Self, String> {
        let rendering_context = Rc::new(PageRenderingContext::new(size, Renderer::from_env())?);
        rendering_context
            .make_current()
            .map_err(|e| format!("make Servo GL context current: {e:?}"))?;

        let pacer = Rc::new(Pacer::new(&limits));
        let paced_context: Rc<dyn RenderingContext> =
            Rc::new(PacedContext::new(rendering_context.clone(), pacer.clone()));

        let mut prefs = servo::Preferences::default();
        limits.apply_to(&mut prefs);
        pages.apply_to(&mut prefs);
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let servo = ServoBuilder::default()
            .opts(servo_opts())
            .preferences(prefs)
            .event_loop_waker(Box::new(Waker(wake.clone())))
            .build();
        servo.setup_logging();

        let user_content = Rc::new(UserContentManager::new(&servo));
        user_content.add_script(Rc::new(UserScript::new(
            downloads::PAGE_SCRIPT.to_owned(),
            None,
        )));
        let delegate = Rc::new(Delegate {
            window: window.clone(),
            rendering_context: paced_context.clone(),
            frame_ready: Cell::new(false),
            opened: RefCell::new(Vec::new()),
            closed: RefCell::new(Vec::new()),
            searches: RefCell::new(Vec::new()),
            playing: RefCell::new(HashSet::new()),
            page_events: RefCell::new(Vec::new()),
            popups: RefCell::new(Vec::new()),
            user_content,
            downloads: RefCell::new(Vec::new()),
            page_messages: RefCell::new(downloads::PageMessages::default()),
            unknown_content: Rc::new(RefCell::new(Vec::new())),
            wake: wake.clone(),
        });
        let mut browser = Self {
            servo,
            rendering_context,
            paced_context,
            pacer,
            limits,
            delegate,
            tabs: Vec::new(),
            active: 0,
            scale: window.scale_factor(),
        };
        browser.open_tab(url);
        Ok(browser)
    }

    /// Ask Servo how much memory each part of each page uses. The answer comes back on
    /// another thread, through `callback` (used by the Usage window).
    pub fn create_memory_report(
        &self,
        callback: servo_base::generic_channel::GenericCallback<
            servo::profile_traits::mem::MemoryReportResult,
        >,
    ) {
        self.servo.create_memory_report(callback);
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
            self.tabs.insert(at, Tab::new(webview));
            self.select(at);
        }
        for id in closed {
            if let Some(index) = self.tabs.iter().position(|t| t.id() == id) {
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

    /// Dropdowns and dialogs pages asked for since the last call, for [`crate::popups`].
    pub fn take_popups(&self) -> Vec<crate::popups::Incoming> {
        std::mem::take(&mut *self.delegate.popups.borrow_mut())
    }

    /// Use new page settings (the experimental-features switch) for pages loaded from now
    /// on.
    pub fn set_page_settings(&self, pages: &crate::popups::PageSettings) {
        let mut prefs = servo::prefs::get().clone();
        pages.apply_to(&mut prefs);
        servo::prefs::set(prefs);
    }

    /// Downloads the tabs asked for since the last call, with the cookies Servo would send
    /// (so files behind a sign-in download). A tab that showed Servo's "Unknown content
    /// type" page goes back to where it was, and the file is downloaded instead.
    pub fn take_download_requests(&self) -> Vec<downloads::Request> {
        let mut requests = std::mem::take(&mut *self.delegate.downloads.borrow_mut());
        let unknown = std::mem::take(&mut *self.delegate.unknown_content.borrow_mut());
        for (id, url) in unknown {
            if let Some(webview) = self
                .tabs
                .iter()
                .find(|t| t.id() == id)
                .and_then(Tab::webview)
            {
                if webview.can_go_back() {
                    webview.go_back(1);
                } else {
                    webview.load(Url::parse("about:blank").expect("valid"));
                }
            }
            requests.push(downloads::Request::Save {
                url,
                referrer: None,
                name: None,
                cookies: None,
            });
        }
        for request in &mut requests {
            let (url, cookies) = match request {
                downloads::Request::Probe { load, cookies } => {
                    (load.request().url.clone().into_url(), cookies)
                }
                downloads::Request::Save { url, cookies, .. } => (url.clone(), cookies),
                downloads::Request::Bytes { .. } | downloads::Request::Failed { .. } => continue,
            };
            if matches!(url.scheme(), "http" | "https") {
                let list: Vec<String> = self
                    .servo
                    .site_data_manager()
                    .cookies_for_url(url, CookieSource::HTTP)
                    .iter()
                    .map(|c| format!("{}={}", c.name(), c.value()))
                    .collect();
                *cookies = (!list.is_empty()).then(|| list.join("; "));
            }
        }
        requests
    }

    /// Open `url` in a new tab after the current one, and switch to it.
    pub fn open_tab(&mut self, url: Url) {
        let webview = self.new_webview(url);
        let at = if self.tabs.is_empty() {
            0
        } else {
            self.active + 1
        };
        self.tabs.insert(at, Tab::new(webview));
        self.select(at);
    }

    fn new_webview(&self, url: Url) -> WebView {
        WebViewBuilder::new(&self.servo, self.paced_context.clone())
            .url(url)
            .user_content_manager(self.delegate.user_content.clone())
            .hidpi_scale_factor(Scale::new(self.scale as f32))
            .delegate(self.delegate.clone())
            .build()
    }

    /// Wake a sleeping tab: load its page again in a new web view.
    fn wake(&mut self, index: usize) {
        let tab = &self.tabs[index];
        if !tab.is_asleep() {
            return;
        }
        let url = tab
            .url
            .clone()
            .unwrap_or_else(|| Url::parse("about:blank").expect("valid URL"));
        let webview = self.new_webview(url);
        let tab = &mut self.tabs[index];
        tab.id = webview.id();
        tab.webview = Some(webview);
    }

    /// Put the tab at `index` to sleep: remember its page and close the web view, which
    /// frees the page's memory.
    fn put_to_sleep(&mut self, index: usize) {
        let tab = &mut self.tabs[index];
        let Some(webview) = tab.webview.take() else {
            return;
        };
        tab.url = webview.url();
        tab.title = webview.page_title();
        self.delegate.playing.borrow_mut().remove(&webview.id());
        println!("limits: tab {:?} asleep to save memory", tab.title());
        // Dropping the last handle to a web view makes Servo shut it down.
    }

    /// Put tabs to sleep as the limits say: those not seen for a while, and the ones seen
    /// longest ago while more than the allowed number are awake.
    pub fn sleep_idle_tabs(&mut self) {
        let playing = self.delegate.playing.borrow().clone();
        let states: Vec<_> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(i, tab)| limits::sleep::TabState {
                awake: !tab.is_asleep(),
                selected: i == self.active,
                playing: playing.contains(&tab.id),
                last_seen: tab.last_seen,
            })
            .collect();
        let sleepy = limits::sleep::tabs_to_sleep(
            &states,
            Instant::now(),
            self.limits.awake_tab_limit(),
            self.limits.sleep_after(),
        );
        for index in sleepy {
            self.put_to_sleep(index);
        }
    }

    /// The browser is over its memory limit: put the tab seen longest ago to sleep. Never the
    /// tab on screen or one playing sound or video. Returns false when no tab can sleep.
    pub fn sleep_one_tab_for_memory(&mut self) -> bool {
        let playing = self.delegate.playing.borrow().clone();
        let states: Vec<_> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(i, tab)| limits::sleep::TabState {
                awake: !tab.is_asleep(),
                selected: i == self.active,
                playing: playing.contains(&tab.id),
                last_seen: tab.last_seen,
            })
            .collect();
        match limits::sleep::tab_to_sleep_for_memory(&states) {
            Some(index) => {
                self.put_to_sleep(index);
                true
            }
            None => false,
        }
    }

    /// Use new limits from now on. Worker threads keep their number until a restart.
    pub fn set_limits(&mut self, limits: &Limits) {
        self.limits = limits.clone();
        self.pacer.set_limits(limits);
        // Pages opened from now on get the new JavaScript memory limit.
        let mut prefs = servo::prefs::get().clone();
        limits.apply_to(&mut prefs);
        servo::prefs::set(prefs);
        self.sleep_idle_tabs();
    }

    /// The frame clock, to tell it about the window's state.
    pub fn pacer(&self) -> &Pacer {
        &self.pacer
    }

    /// Switch to the tab at `index`.
    pub fn select(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        // The tab being left counts as seen until now.
        if let Some(previous) = self.tabs.get_mut(self.active) {
            previous.last_seen = Instant::now();
        }
        self.active = index;
        self.wake(index);
        self.tabs[index].last_seen = Instant::now();
        for (i, webview) in self.tabs.iter().enumerate() {
            let Some(webview) = &webview.webview else {
                continue;
            };
            if i == index {
                webview.show();
            } else {
                webview.hide();
                webview.set_focused(false);
            }
        }
        self.sleep_idle_tabs();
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
        let tab = self.tabs.remove(index);
        self.delegate.playing.borrow_mut().remove(&tab.id);
        let active = if index < self.active || self.active >= self.tabs.len() {
            self.active.saturating_sub(1)
        } else {
            self.active
        };
        self.active = active;
        self.select(active);
        true
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    /// The selected tab's web view. Use it for back, forward, reload, load and input.
    pub fn active(&self) -> &WebView {
        self.tabs[self.active]
            .webview()
            .expect("the selected tab is always awake")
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
        for webview in self.tabs.iter().filter_map(Tab::webview) {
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
