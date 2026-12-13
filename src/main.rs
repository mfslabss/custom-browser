//! custom-browser: a winit window with egui chrome (drawn with wgpu) around Servo web views,
//! one per tab.
//!
//! Usage: `custom-browser [URL or file path]`. With no argument a small built-in page loads.
//!
//! Mouse and keyboard input over the page goes to Servo; the tab strip and toolbar (back,
//! forward, reload, address bar) are drawn by egui. See [`chrome`] and [`input`].
//!
//! The look of the chrome comes from design tokens in `theme/tokens.json` (see [`theme`]),
//! reloaded live when the file changes. The Theme button (or Ctrl+Shift+E) opens a visual
//! editor for them, see [`editor`].
//!
//! Bookmarks and history are kept in small JSON files in `data/` (see [`library`]).
//!
//! Set `SMOKE_TEST_AUTOCLOSE=1` to close the window automatically once the page has loaded
//! and a Servo frame with visible content has been drawn (used by headless CI).

mod address;
mod backdrop;
#[cfg(feature = "media")]
mod backdrop_video;
mod bookmarks;
mod browser;
mod catalog;
mod chrome;
mod downloads;
mod editor;
mod find;
mod fonts;
mod frame_stats;
mod guides;
mod history;
mod input;
mod library;
mod limits;
mod notes;
mod page_context;
mod passwords;
mod plugin_panel;
mod plugins;
mod popups;
mod search;
mod start_page;
mod store;
mod theme;
mod themes;
mod usage_window;
mod zoom;

use std::sync::Arc;
use std::time::{Duration, Instant};

use browser::Browser;
use chrome::{Action, ChromeState};
use editor::Editor;
use library::{Library, Section};
use servo::{
    DevicePoint, InputEvent, MouseLeftViewportEvent, MouseMoveEvent, WheelDelta, WheelEvent,
    WheelMode,
};
use url::Url;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::window::{Window, WindowId};

/// What a new tab shows.
const NEW_TAB_PAGE: &str = "about:blank";

/// Events sent to the winit loop from other threads.
#[derive(Debug)]
enum AppEvent {
    /// Servo has work to do on the main thread.
    WakeServo,
    /// The tokens file changed on disk.
    /// Boxed because a full set of tokens is much bigger than the other events.
    TokensReloaded(Box<theme::watch::Reload>),
    /// A job started from the Plugins panel finished.
    PluginJobDone,
    /// The background picture was found and decoded (or that failed).
    BackdropLoaded,
    /// A file window (for a page's file input) was closed.
    FileWindowClosed,
    /// The Passwords panel has news (a vault was unlocked, a page answered).
    PasswordsWake,
    FindWake,
    /// The page was read, or a note was sent, for the Notes panel.
    NotesDone,
    /// A download has news (it started, finished, or a page load was checked).
    Downloads,
}

/// The tokens in use, and a problem with the tokens file to show in the toolbar, if any.
struct ThemeState {
    tokens: theme::Tokens,
    error: Option<String>,
}

/// GPU state tied to one window.
struct Gfx {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    egui_state: egui_winit::State,
    egui_renderer: egui_wgpu::Renderer,
    /// GPU texture holding the latest Servo frame, drawn by egui.
    page: Option<PageTexture>,
    /// The latest Servo frame read back from Servo's GL context. Reused for every frame,
    /// so drawing an animation does not allocate.
    page_pixels: Vec<u8>,
    /// A Servo frame with more than one colour in it has been seen (for the smoke test).
    page_content_seen: bool,
    /// Where the page is drawn, in physical pixels (for mapping mouse input).
    page_rect: egui::Rect,
    /// A text field in the chrome (the address bar) has the keyboard.
    text_edit_focused: bool,
    clear_color: wgpu::Color,
    stats: frame_stats::FrameStats,
    /// The new-tab page is showing instead of a web page, so the mouse goes to it.
    start_page: bool,
}

/// The texture the page is drawn from. egui shows it by `id`; new frames are written
/// straight into it, and it is only replaced when the page size changes.
struct PageTexture {
    texture: wgpu::Texture,
    id: egui::TextureId,
    size: PhysicalSize<u32>,
}

/// Side panels drawn by [`Gfx::render`] besides the theme editor.
struct SidePanels<'a> {
    plugins: &'a mut plugin_panel::PluginPanel,
    limits: &'a mut limits::panel::LimitsPanel,
    popups: &'a mut popups::Popups,
    /// The app background, drawn behind everything (and edited in the theme editor).
    backdrop: &'a mut backdrop::Backdrop,
    passwords: &'a mut passwords::panel::PasswordPanel,
    notes: &'a mut notes::NotesPanel,
    downloads: &'a mut downloads::Downloads,
    usage: &'a mut usage_window::UsageWindow,
    find: &'a mut find::FindBar,
}

/// What happened during one call to [`Gfx::render`].
#[derive(Default)]
struct FrameReport {
    presented: bool,
    /// A new Servo frame with more than one colour in it was uploaded.
    new_page_content: bool,
    /// A new Servo frame was uploaded (counted by the Usage window).
    new_page_frame: bool,
    /// What the person clicked or typed in the chrome.
    actions: Vec<Action>,
    /// A token was changed in the theme editor.
    tokens_changed: bool,
    /// A limit was changed in the Limits panel.
    limits_changed: bool,
    /// A page switch (dropdowns, pop-ups, experimental features) was changed.
    pages_changed: bool,
    /// egui asked to draw again after this long.
    repaint_in: Option<Duration>,
}

impl Gfx {
    fn new(window: Arc<Window>, tokens: &theme::Tokens) -> Result<Self, String> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| format!("create surface: {e}"))?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(|e| format!("request adapter: {e}"))?;
        println!("adapter: {:?}", adapter.get_info().name);
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .map_err(|e| format!("request device: {e}"))?;

        let size = window.inner_size();
        let config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("surface is not supported by the adapter")?;
        surface.configure(&device, &config);

        let clear_color = theme::egui_style::clear_color(tokens, config.format.is_srgb());
        let egui_ctx = egui::Context::default();
        let font_look = fonts::load_startup();
        fonts::install_startup(&egui_ctx, &font_look);
        theme::egui_style::apply(&egui_ctx, tokens);
        let egui_state = egui_winit::State::new(
            egui_ctx,
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            Some(device.limits().max_texture_dimension_2d as usize),
        );
        let egui_renderer = egui_wgpu::Renderer::new(
            &device,
            config.format,
            egui_wgpu::RendererOptions::default(),
        );

        Ok(Self {
            window,
            surface,
            device,
            queue,
            config,
            egui_state,
            egui_renderer,
            page: None,
            page_pixels: Vec::new(),
            page_content_seen: false,
            page_rect: egui::Rect::NOTHING,
            text_edit_focused: false,
            clear_color,
            stats: frame_stats::FrameStats::from_env(),
            start_page: false,
        })
    }

    /// Switch to new tokens; the next frame is drawn with them.
    fn apply_tokens(&mut self, tokens: &theme::Tokens) {
        theme::egui_style::apply(self.egui_state.egui_ctx(), tokens);
        self.clear_color = theme::egui_style::clear_color(tokens, self.config.format.is_srgb());
        self.window.request_redraw();
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
        }
    }

    /// Draw one frame: egui chrome around the latest Servo frame.
    fn render(
        &mut self,
        browser: Option<&Browser>,
        library: &Library,
        theme: &mut ThemeState,
        editor: &mut Editor,
        panels: SidePanels<'_>,
        tokens_file: &str,
        chrome_state: &mut ChromeState,
    ) -> FrameReport {
        let SidePanels {
            plugins: plugin_panel,
            limits: limits_panel,
            popups,
            backdrop,
            passwords: password_panel,
            notes: notes_panel,
            downloads,
            usage: usage_window,
            find: find_bar,
        } = panels;
        // A tab with nothing loaded shows the new-tab page instead of Servo's blank page.
        let blank = browser.is_some_and(|b| start_page::shows_for(b.active().url().as_ref()));
        let mut report = FrameReport::default();
        let ctx = self.egui_state.egui_ctx().clone();
        let frame_start = Instant::now();

        if let Some(browser) = browser
            && let Some((size, times)) =
                browser.take_frame(&mut self.page_pixels, self.stats.enabled())
        {
            let upload_start = Instant::now();
            if !self.page_content_seen {
                let pixels = &self.page_pixels;
                self.page_content_seen = pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[..] != pixels[..4]);
                report.new_page_content = self.page_content_seen;
            }
            self.upload_page(size);
            report.new_page_frame = true;
            self.stats.page_frame(times, upload_start.elapsed());
        }

        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                self.window.request_redraw();
                return report;
            }
            _ => return report,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let raw_input = self.egui_state.take_egui_input(&self.window);
        let mut page_rect = egui::Rect::NOTHING;
        let page_texture = self.page.as_ref().map(|p| (p.id, p.size));
        let mut actions = Vec::new();
        let mut tokens_changed = false;
        chrome_state.regions.clear();
        chrome_state.editing = editor.open;
        chrome_state.limits_open = limits_panel.open;
        chrome_state.usage_open = usage_window.open;
        let mut limits_changed = false;
        let mut pages_changed = false;
        chrome_state.editor_toggle = None;
        chrome_state.plugins_open = plugin_panel.open;
        chrome_state.passwords_open = password_panel.open;
        chrome_state.notes_open = notes_panel.enabled().then_some(notes_panel.open);
        chrome_state.downloads_open = downloads.panel.open;
        chrome_state.downloads_progress = downloads.progress();
        let mut output = ctx.run_ui(raw_input, |ui| {
            backdrop.paint(ui.ctx(), &theme.tokens);
            if editor.open {
                // The editor keeps egui's own dark look rather than the tokens, so it stays
                // readable whatever colours are picked. Added first, so it runs the full
                // height of the window.
                let style = egui::Style {
                    visuals: egui::Visuals::dark(),
                    ..egui::Style::default()
                };
                egui::Panel::right("theme-editor")
                    .frame(egui::Frame::side_top_panel(&style).inner_margin(10))
                    .default_size(400.0)
                    .min_size(300.0)
                    .show(ui, |ui| {
                        ui.set_style(style);
                        tokens_changed = editor.panel(
                            ui,
                            &mut theme.tokens,
                            tokens_file,
                            theme.error.is_some(),
                            backdrop,
                        );
                    });
            }
            if limits_panel.open {
                // Same look as the theme editor: egui's own dark style.
                let style = egui::Style {
                    visuals: egui::Visuals::dark(),
                    ..egui::Style::default()
                };
                egui::Panel::right("limits")
                    .frame(egui::Frame::side_top_panel(&style).inner_margin(10))
                    .default_size(360.0)
                    .min_size(300.0)
                    .show(ui, |ui| {
                        ui.set_style(style);
                        // Long panel: scrolls when the window is short.
                        egui::ScrollArea::vertical()
                            .auto_shrink(false)
                            .show(ui, |ui| {
                                limits_changed = limits_panel.panel(ui);
                                pages_changed = popups::ui::settings_section(ui, popups);
                            });
                    });
            }
            // Over a background picture, the tab strip and toolbar are see-through.
            let see_through;
            let tokens = if backdrop.has_picture() {
                see_through = theme::egui_style::over_backdrop(&theme.tokens);
                &see_through
            } else {
                &theme.tokens
            };
            plugin_panel.show(ui, tokens);
            password_panel.show(ui, tokens, browser.map(Browser::active));
            actions.extend(notes_panel.show(ui, tokens));
            downloads::panel::show(downloads, ui, tokens);
            let mut chrome_area = egui::Rect::NOTHING;
            if let Some(browser) = browser {
                let tabs = egui::Panel::top("tabs")
                    .frame(theme::egui_style::tab_strip_frame(tokens))
                    .exact_size(tokens.size.tab_strip_height)
                    .resizable(false)
                    .show(ui, |ui| {
                        chrome::tab_strip(ui, tokens, browser, chrome_state, &mut actions)
                    });
                chrome_state.mark_behind(tabs.response.rect, editor::Element::TabStrip);
                chrome_area = chrome_area.union(tabs.response.rect);
            }
            let toolbar = egui::Panel::top("toolbar")
                .frame(theme::egui_style::toolbar_frame(tokens))
                .exact_size(tokens.size.toolbar_height)
                .resizable(false)
                .show(ui, |ui| match browser {
                    Some(browser) => {
                        chrome::toolbar(ui, tokens, browser, library, chrome_state, &mut actions)
                    }
                    None => {
                        ui.horizontal_centered(|ui| ui.label("Starting Servo…"));
                    }
                });
            chrome_state.mark_behind(toolbar.response.rect, editor::Element::Toolbar);
            chrome_area = chrome_area.union(toolbar.response.rect);
            chrome::bottom_border(ui, tokens, toolbar.response.rect, chrome_state);
            if let Some(rect) = find_bar.show(ui, tokens, browser.map(Browser::active)) {
                chrome_area = chrome_area.union(rect);
            }
            if let Some(error) = &theme.error {
                // Say what is wrong with the tokens file until it is fixed.
                let banner = egui::Panel::top("theme-error")
                    .frame(theme::egui_style::banner_frame(tokens))
                    .resizable(false)
                    .show(ui, |ui| {
                        let color = ui.visuals().error_fg_color;
                        ui.colored_label(
                            color,
                            format!(
                                "Problem in the theme file, so the previous look stays: {error}"
                            ),
                        );
                    });
                chrome_state.mark_behind(banner.response.rect, editor::Element::MessageStrip);
                chrome_area = chrome_area.union(banner.response.rect);
            }
            if let Some(section) = chrome_state.library {
                let panel = egui::Panel::left("library")
                    .frame(theme::egui_style::library_panel_frame(tokens))
                    .exact_size(tokens.size.library_panel_width)
                    .resizable(false)
                    .show(ui, |ui| {
                        library::panel(ui, tokens, library, section, chrome_state, &mut actions)
                    });
                chrome_state.mark_behind(panel.response.rect, editor::Element::LibraryPanel);
                chrome_area = chrome_area.union(panel.response.rect);
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    page_rect = ui.max_rect();
                    match page_texture {
                        _ if blank => {
                            chrome_state.mark_behind(page_rect, editor::Element::Backdrop);
                            start_page::show(
                                ui,
                                tokens,
                                library,
                                backdrop.has_picture(),
                                &mut actions,
                            );
                        }
                        Some((id, size)) => {
                            // Show the frame at 1:1 device pixels, anchored top-left, so a
                            // frame from before a resize is never stretched. Painted directly:
                            // an `egui::Image` widget sizes itself from the texture's pixel
                            // count as if pixels were points, which with display scaling
                            // above 100% (common on Windows) blew the page up and centred
                            // it, so clicks landed in the wrong place.
                            let size = egui::vec2(size.width as f32, size.height as f32)
                                / ui.ctx().pixels_per_point();
                            ui.painter().image(
                                id,
                                egui::Rect::from_min_size(page_rect.min, size),
                                // Upside down: the texture holds the rows as OpenGL stores
                                // them, bottom row first, and flipping while drawing is free.
                                egui::Rect::from_min_max(
                                    egui::pos2(0.0, 1.0),
                                    egui::pos2(1.0, 0.0),
                                ),
                                egui::Color32::WHITE,
                            );
                        }
                        None => {
                            ui.centered_and_justified(|ui| ui.label("Loading…"));
                        }
                    }
                });
            // Dropdown lists and dialogs the page is waiting on, over the page.
            if let Some(browser) = browser {
                popups::ui::show(ui, popups, browser, page_rect);
            }
            // Over the page, show the pointer shape the page asks for (a hand over links,
            // a text cursor over text).
            let over_page = !blank
                && ui
                    .ctx()
                    .pointer_hover_pos()
                    .is_some_and(|p| page_rect.contains(p));
            if blank {
                // In edit mode, the new-tab page can be clicked to edit the background.
                chrome_area = chrome_area.union(page_rect);
            }
            if let (true, Some(browser)) = (over_page, browser) {
                ui.ctx()
                    .set_cursor_icon(input::cursor_icon(browser.active().cursor()));
            }
            // The Usage window floats over the page.
            let (style_clicked, usage_limits_changed) = usage_window.show(
                ui.ctx(),
                page_rect,
                &theme.tokens,
                browser,
                limits_panel,
                editor.open,
            );
            limits_changed |= usage_limits_changed;
            if style_clicked {
                editor.selected = Some(editor::Element::UsageWindow);
            }
            // In edit mode, clicks on the tabs and toolbar pick a part to edit.
            if editor.open
                && editor.pick_layer(
                    ui.ctx(),
                    chrome_area,
                    &chrome_state.regions,
                    chrome_state.editor_toggle.unwrap_or(egui::Rect::NOTHING),
                    // Bright and fixed, so the outline shows whatever the theme looks like.
                    egui::Color32::from_rgb(0xff, 0x2d, 0xb4),
                )
            {
                actions.push(Action::ToggleEditor);
            }
        });
        open_links_in_tabs(&mut output.platform_output, &mut actions);
        self.egui_state
            .handle_platform_output(&self.window, output.platform_output);
        // When egui wants to draw again by itself (a spinner turning, the text cursor
        // blinking). Not every frame, or the window redraws forever.
        report.repaint_in = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay)
            .filter(|delay| *delay < Duration::from_secs(3600));
        self.text_edit_focused = ctx.text_edit_focused();
        self.start_page = blank;
        report.actions = actions;
        report.tokens_changed = tokens_changed;
        report.limits_changed = limits_changed;
        report.pages_changed = pages_changed;

        let ppp = output.pixels_per_point;
        self.page_rect = egui::Rect::from_min_max(
            (page_rect.min.to_vec2() * ppp).to_pos2(),
            (page_rect.max.to_vec2() * ppp).to_pos2(),
        );
        if let Some(browser) = browser {
            let width = self.page_rect.width().round() as u32;
            let height = self.page_rect.height().round() as u32;
            browser.resize(PhysicalSize::new(width, height));
        }

        let paint_jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: output.pixels_per_point,
        };
        let mut textures_delta = output.textures_delta;
        for (id, deltas) in textures_delta.set.drain() {
            for delta in deltas {
                self.egui_renderer
                    .update_texture(&self.device, &self.queue, id, &delta);
            }
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        let extra = self.egui_renderer.update_buffers(
            &self.device,
            &self.queue,
            &mut encoder,
            &paint_jobs,
            &screen,
        );
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("egui"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(self.clear_color),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            self.egui_renderer.render(&mut pass, &paint_jobs, &screen);
        }
        self.queue
            .submit(extra.into_iter().chain(std::iter::once(encoder.finish())));
        self.window.pre_present_notify();
        self.queue.present(frame);

        for id in textures_delta.free.drain() {
            self.egui_renderer.free_texture(&id);
        }
        report.presented = true;
        self.stats.window_frame(frame_start.elapsed());
        report
    }

    /// Copy the frame in `page_pixels` into the page texture, making a new texture only
    /// when the page size changed.
    fn upload_page(&mut self, size: PhysicalSize<u32>) {
        let extent = wgpu::Extent3d {
            width: size.width,
            height: size.height,
            depth_or_array_layers: 1,
        };
        if self.page.as_ref().is_none_or(|p| p.size != size) {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("servo-page"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                // The format egui-wgpu expects for images: gamma-space bytes with
                // premultiplied alpha, which is exactly what Servo's framebuffer holds.
                // (An sRGB format would make the GPU decode the colours twice.)
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let id = match self.page.take() {
                // Point the existing egui image at the new texture; the old one is freed
                // once the GPU is done with it.
                Some(old) => {
                    self.egui_renderer.update_egui_texture_from_wgpu_texture(
                        &self.device,
                        &view,
                        wgpu::FilterMode::Nearest,
                        old.id,
                    );
                    old.id
                }
                None => self.egui_renderer.register_native_texture(
                    &self.device,
                    &view,
                    wgpu::FilterMode::Nearest,
                ),
            };
            self.page = Some(PageTexture { texture, id, size });
        }
        let Some(page) = &self.page else { return };
        let len = size.width as usize * size.height as usize * 4;
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &page.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &self.page_pixels[..len],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size.width * 4),
                rows_per_image: Some(size.height),
            },
            extent,
        );
    }

    /// Initial size of the page area, before egui has laid anything out.
    fn initial_page_size(&self, tokens: &theme::Tokens) -> PhysicalSize<u32> {
        let chrome = tokens.size.toolbar_height + tokens.size.tab_strip_height;
        let toolbar = (chrome as f64 * self.window.scale_factor()) as u32;
        PhysicalSize::new(
            self.config.width,
            self.config.height.saturating_sub(toolbar).max(1),
        )
    }
}

/// Links clicked in the browser's own panels (such as the guides in the Theme editor)
/// open in a new tab of this browser, instead of in the system's default browser.
fn open_links_in_tabs(output: &mut egui::PlatformOutput, actions: &mut Vec<Action>) {
    output.commands.retain(|command| match command {
        egui::OutputCommand::OpenUrl(link) => {
            actions.push(Action::Open {
                url: link.url.clone(),
                new_tab: true,
            });
            false
        }
        _ => true,
    });
}

/// Keep long URLs (such as the built-in data: page) readable in the toolbar.
fn shorten(url: &str) -> String {
    const MAX: usize = 80;
    if url.chars().count() <= MAX {
        url.to_owned()
    } else {
        let head: String = url.chars().take(MAX).collect();
        format!("{head}…")
    }
}

/// Turn the command-line argument into a URL: a full URL, or a path to a local file.
fn start_url() -> Result<Url, String> {
    let Some(arg) = std::env::args().nth(1) else {
        return Ok(new_tab_url());
    };
    url_from_arg(&arg)
}

/// The page to open for a command-line argument: a file that exists (checked first, so a
/// Windows path such as `C:\pages\a.html` is not mistaken for an address with the
/// scheme "c"), otherwise a full address. A path that is not there is reported by name
/// instead of opening a broken page.
fn url_from_arg(arg: &str) -> Result<Url, String> {
    let path = std::path::Path::new(arg);
    if path.exists() {
        let path = std::path::absolute(path).map_err(|e| format!("{arg}: {e}"))?;
        return Url::from_file_path(&path)
            .map_err(|()| format!("cannot turn {} into a file address", path.display()));
    }
    if let Ok(url) = Url::parse(arg)
        && url.scheme().len() > 1
    {
        return Ok(url);
    }
    let tried = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    Err(format!(
        "file not found: {}\nGive a web address (https://...) or a path that exists; \
         relative paths count from the folder you ran the command in ({}).",
        tried.display(),
        std::env::current_dir().map_or_else(|_| "?".to_owned(), |d| d.display().to_string())
    ))
}

struct App {
    proxy: EventLoopProxy<AppEvent>,
    /// CPU, memory and frame-rate limits, and the panel that changes them (see [`limits`]).
    limits_panel: limits::panel::LimitsPanel,
    /// Dropdown lists and page dialogs, and their switches (see [`popups`]).
    popups: popups::Popups,
    /// Reads memory and CPU use for the window title and the Usage window.
    meter: limits::usage::Meter,
    /// The floating window that shows live usage (see [`usage_window`]).
    usage_window: usage_window::UsageWindow,
    /// When to next check for tabs to put to sleep and update the usage readout.
    limits_due: Option<Instant>,
    /// After a tab was put to sleep for memory, wait until then before the next one, so the
    /// memory it freed has time to show in the reading.
    memory_sleep_after: Option<Instant>,
    /// The window is minimised or fully covered.
    window_occluded: bool,
    /// When egui wants the chrome drawn again (see `FrameReport::repaint_in`).
    chrome_repaint_at: Option<Instant>,
    /// Where searches go (see [`search`]).
    search: Box<dyn search::SearchProvider>,
    url: Url,
    theme: ThemeState,
    /// Where the tokens file is, for saving edits from the theme editor.
    tokens_path: std::path::PathBuf,
    editor: Editor,
    plugin_panel: plugin_panel::PluginPanel,
    /// Saved logins (see [`passwords`]).
    passwords: passwords::panel::PasswordPanel,
    /// The Ctrl+F find bar (see [`find`]).
    find: find::FindBar,
    /// Export to note apps (see [`notes`]).
    notes: notes::NotesPanel,
    /// Bookmarks and history.
    library: Library,
    /// The app background picture (see [`backdrop`]).
    backdrop: backdrop::Backdrop,
    /// Downloaded files and the Downloads panel.
    downloads: downloads::Downloads,
    gfx: Option<Gfx>,
    browser: Option<Browser>,
    chrome: ChromeState,
    cursor: PhysicalPosition<f64>,
    modifiers: ModifiersState,
    /// The pointer was over the page at the last mouse move.
    pointer_in_page: bool,
    /// A mouse button went down over the page and has not come up yet. Moves and the
    /// release keep going to the page, so dragging to select text works past its edge.
    page_drag: bool,
    window_focused: bool,
    /// An input method (for example for Japanese) is in the middle of composing text, so
    /// Enter confirms that text instead of loading the address.
    ime_composing: bool,
    auto_close: bool,
    page_drawn: bool,
    /// Set when window or GPU setup fails, so the process exits non-zero.
    failed: bool,
}

impl App {
    fn fail(&mut self, event_loop: &ActiveEventLoop, message: String) {
        eprintln!("{message}");
        self.failed = true;
        event_loop.exit();
    }

    /// The pointer position relative to the page's top-left corner, in physical pixels.
    fn page_point(&self) -> Option<DevicePoint> {
        let rect = self.gfx.as_ref()?.page_rect;
        let (x, y) = (self.cursor.x as f32, self.cursor.y as f32);
        Some(DevicePoint::new(x - rect.min.x, y - rect.min.y))
    }

    fn pointer_over_page(&self) -> bool {
        !self.page_covered()
            && self.gfx.as_ref().is_some_and(|gfx| {
                !gfx.start_page
                    && gfx
                        .page_rect
                        .contains(egui::pos2(self.cursor.x as f32, self.cursor.y as f32))
            })
    }

    /// A dropdown list or dialog is open over the selected tab's page, so the page gets no
    /// mouse or keyboard input until it is answered.
    fn page_covered(&self) -> bool {
        self.browser
            .as_ref()
            .is_some_and(|b| self.popups.covers_page(b.active().id()))
    }

    /// Write the tokens changed in the theme editor to the tokens file.
    fn save_tokens(&mut self) {
        let result = theme::save_file(&self.tokens_path, &self.theme.tokens);
        match &result {
            Ok(()) => println!("theme: saved {}", self.tokens_path.display()),
            Err(err) => eprintln!("theme: {err}"),
        }
        self.editor.saved(result);
        if let Some(gfx) = &self.gfx {
            gfx.window.request_redraw();
        }
    }

    /// Feed pages that loaded (or changed title) into history.
    fn record_history(&mut self) {
        let Some(browser) = &self.browser else { return };
        for event in browser.take_page_events() {
            match event {
                browser::PageEvent::Loaded(url, title) => self.library.history.record(&url, &title),
                browser::PageEvent::Title(url, title) => {
                    self.library.history.set_title(&url, &title)
                }
            }
        }
    }

    /// Carry out the actions that change bookmarks, history or the panel. Returns the
    /// action back if it is not one of those.
    fn apply_library(&mut self, action: Action) -> Option<Action> {
        let lib = &mut self.library;
        match action {
            Action::ShowLibrary(section) => {
                self.chrome.library = if self.chrome.library == Some(section) {
                    None
                } else {
                    Some(section)
                };
                self.chrome.confirm_clear_history = false;
            }
            Action::CloseLibrary => self.chrome.library = None,
            Action::RemoveBookmark(url) => lib.bookmarks.remove(&url),
            Action::RemoveHistory(url) => lib.history.remove(&url),
            Action::ClearHistory => {
                lib.history.clear();
                // Write it straight away rather than in a moment.
                lib.save(None);
                println!("history cleared");
            }
            Action::ToggleBookmark => {
                let webview = self.browser.as_ref()?.active();
                let Some(url) = webview.url().filter(history::worth_keeping) else {
                    // Say why nothing happened, under the star.
                    self.chrome.star_notice_until = Some(Instant::now() + library::STAR_NOTICE_FOR);
                    println!("this page can't be bookmarked");
                    if let Some(gfx) = &self.gfx {
                        gfx.window.request_redraw();
                    }
                    return None;
                };
                let title = chrome::tab_title(webview);
                let saved = lib.bookmarks.toggle(url.as_str(), &title);
                let verb = if saved {
                    "bookmarked"
                } else {
                    "removed bookmark"
                };
                println!("{verb} {}", shorten(url.as_str()));
            }
            other => return Some(other),
        }
        if let Some(gfx) = &self.gfx {
            gfx.window.request_redraw();
        }
        None
    }

    /// A copy of the page as it is drawn now, for a screenshot in an exported note.
    fn page_screenshot(&self) -> Option<notes::Screenshot> {
        let gfx = self.gfx.as_ref()?;
        let size = gfx.page.as_ref()?.size;
        let len = size.width as usize * size.height as usize * 4;
        Some(notes::Screenshot {
            width: size.width,
            height: size.height,
            rgba: gfx.page_pixels.get(..len)?.to_vec(),
        })
    }

    /// Carry out something the person asked for in the chrome or with a shortcut.
    fn apply(&mut self, action: Action) {
        if action == Action::Find {
            self.find.show_and_focus();
            if let Some(gfx) = &self.gfx {
                gfx.window.request_redraw();
            }
            return;
        }
        if action == Action::TogglePasswords {
            self.passwords.toggle();
            if let Some(gfx) = &self.gfx {
                gfx.window.request_redraw();
            }
            return;
        }
        if action == Action::ToggleDownloads {
            self.downloads.panel.toggle();
            if let Some(gfx) = &self.gfx {
                gfx.window.request_redraw();
            }
            return;
        }
        if action == Action::TogglePlugins {
            self.plugin_panel.toggle();
            if let Some(gfx) = &self.gfx {
                gfx.window.request_redraw();
            }
            return;
        }
        if matches!(action, Action::ToggleNotes | Action::CaptureNote) {
            let read = match action {
                Action::ToggleNotes => self.notes.toggle(),
                _ => self.notes.open,
            };
            if read && let Some(browser) = &self.browser {
                self.notes.capture(browser.active(), self.page_screenshot());
            }
            if let Some(gfx) = &self.gfx {
                gfx.window.request_redraw();
            }
            return;
        }
        let Some(action) = self.apply_library(action) else {
            return;
        };
        if action == Action::ToggleEditor {
            self.editor.toggle();
            if !self.editor.open && self.editor.has_unsaved_changes() {
                self.save_tokens();
            }
            if let Some(gfx) = &self.gfx {
                gfx.window.request_redraw();
            }
            return;
        }
        if action == Action::ToggleUsage {
            self.usage_window.toggle();
            // Take the first reading straight away rather than in 2 seconds.
            self.limits_due = self
                .limits_interval()
                .map(|every| Instant::now() + every.min(Duration::from_millis(100)));
            if let Some(gfx) = &self.gfx {
                gfx.window.request_redraw();
            }
            return;
        }
        if action == Action::ToggleLimits {
            self.limits_panel.toggle();
            if !self.limits_panel.open && self.limits_panel.save_due().is_some() {
                self.limits_panel.save();
            }
            self.limits_changed();
            if let Some(gfx) = &self.gfx {
                gfx.window.request_redraw();
            }
            return;
        }
        let Some(browser) = self.browser.as_mut() else {
            return;
        };
        match action {
            Action::Back => {
                if browser.active().can_go_back() {
                    browser.active().go_back(1);
                }
            }
            Action::Forward => {
                if browser.active().can_go_forward() {
                    browser.active().go_forward(1);
                }
            }
            Action::Reload => browser.active().reload(),
            Action::Zoom(step) => {
                let webview = browser.active();
                webview.set_page_zoom(step.apply(webview.page_zoom()));
            }
            Action::Navigate(text) => {
                if let Some(url) = address::parse(&text, self.search.as_ref()) {
                    println!("loading {}", shorten(url.as_str()));
                    browser.active().load(url);
                }
            }
            Action::NewTab => {
                browser.open_tab(new_tab_url());
                self.chrome.focus_address = true;
            }
            Action::SelectTab(index) => browser.select(index),
            Action::CloseTab(index) => close_tab(browser, &mut self.chrome, index),
            Action::CloseActiveTab => {
                let index = browser.active_index();
                close_tab(browser, &mut self.chrome, index);
            }
            Action::NextTab => {
                let count = browser.tabs().len();
                browser.select((browser.active_index() + 1) % count);
            }
            Action::PreviousTab => {
                let count = browser.tabs().len();
                browser.select((browser.active_index() + count - 1) % count);
            }
            Action::FocusAddressBar => self.chrome.focus_address = true,
            Action::Open { url, new_tab } => {
                if let Ok(url) = Url::parse(&url) {
                    println!("opening {}", shorten(url.as_str()));
                    if new_tab {
                        browser.open_tab(url);
                    } else {
                        browser.active().load(url);
                    }
                }
            }
            // Handled in `apply_library` and above.
            Action::Find
            | Action::ToggleEditor
            | Action::ToggleLimits
            | Action::ToggleUsage
            | Action::TogglePlugins
            | Action::TogglePasswords
            | Action::ToggleNotes
            | Action::CaptureNote
            | Action::ToggleDownloads
            | Action::ToggleBookmark
            | Action::ShowLibrary(_)
            | Action::CloseLibrary
            | Action::RemoveBookmark(_)
            | Action::RemoveHistory(_)
            | Action::ClearHistory => {}
            Action::FocusPage => {
                if let Some(gfx) = &self.gfx {
                    gfx.egui_state
                        .egui_ctx()
                        .memory_mut(|m| m.stop_text_input());
                }
            }
        }
        // Forget typed-but-not-loaded text of tabs that are gone.
        let open: Vec<_> = browser.tabs().iter().map(browser::Tab::id).collect();
        self.chrome.drafts.retain(|id, _| open.contains(id));
        if let Some(gfx) = &self.gfx {
            gfx.window.request_redraw();
        }
    }

    /// How often to run [`App::limits_tick`]: often enough to keep the usage readout
    /// fresh, otherwise once a minute to put idle tabs to sleep, or never.
    fn limits_interval(&self) -> Option<Duration> {
        let limits = &self.limits_panel.limits;
        if limits.show_usage_in_title || self.limits_panel.open || self.usage_window.open {
            Some(Duration::from_secs(2))
        } else if limits.limit_browser_memory {
            Some(Duration::from_secs(5))
        } else {
            limits.sleep_after().map(|_| Duration::from_secs(60))
        }
    }

    /// Put idle tabs to sleep and show memory and CPU use in the window title.
    fn limits_tick(&mut self) {
        let Some(browser) = &mut self.browser else {
            return;
        };
        browser.sleep_idle_tabs();
        let Some(gfx) = &self.gfx else { return };
        let panel = &mut self.limits_panel;
        let memory_limit = panel.limits.browser_memory_limit();
        if !panel.limits.show_usage_in_title
            && !panel.open
            && !self.usage_window.open
            && memory_limit.is_none()
        {
            return;
        }
        let usage = self.meter.read();
        if let (Some(limit), Some(usage)) = (memory_limit, usage)
            && usage.memory_bytes > limit
            && self.memory_sleep_after.is_none_or(|t| Instant::now() >= t)
            && browser.sleep_one_tab_for_memory()
        {
            self.memory_sleep_after = Some(Instant::now() + Duration::from_secs(10));
            gfx.window.request_redraw();
        }
        if self.usage_window.open {
            self.usage_window.tick(usage, browser);
            gfx.window.request_redraw();
        }
        let Some(usage) = usage else {
            return;
        };
        let fps = match browser.pacer().fps() {
            0 => "animations paused".to_owned(),
            fps => format!("up to {fps} fps"),
        };
        let label = format!("{} · {fps}", usage.label());
        if panel.limits.show_usage_in_title {
            gfx.window.set_title(&format!("custom-browser · {label}"));
        }
        if panel.open {
            panel.usage = Some(label);
            gfx.window.request_redraw();
        }
    }

    /// Use the limits just changed in the Limits panel.
    fn limits_changed(&mut self) {
        let limits = self.limits_panel.limits.clone();
        if let Some(browser) = &mut self.browser {
            browser.set_limits(&limits);
        }
        if !limits.show_usage_in_title
            && let Some(gfx) = &self.gfx
        {
            gfx.window.set_title("custom-browser");
        }
        self.limits_due = self
            .limits_interval()
            .map(|every| Instant::now() + every.min(Duration::from_millis(100)));
    }

    /// Tell the frame clock whether the window is in front and whether it can be seen.
    fn update_pacer(&mut self) {
        // A hidden or minimised window pauses the video wallpaper (nothing to see).
        let minimized = self
            .gfx
            .as_ref()
            .is_some_and(|g| g.window.is_minimized().unwrap_or(false));
        self.backdrop.set_paused(self.window_occluded || minimized);
        if let Some(browser) = &self.browser {
            browser
                .pacer()
                .set_window(self.window_focused, !self.window_occluded);
        }
    }

    /// Tell Servo whether the page has the keyboard, so it shows (or hides) the text caret.
    fn update_page_focus(&self) {
        if let (Some(browser), Some(gfx)) = (&self.browser, &self.gfx) {
            browser
                .active()
                .set_focused(self.window_focused && !gfx.text_edit_focused);
        }
    }

    /// Forward a mouse button to the page, if it happened over the page (or ends a drag
    /// that started there).
    fn mouse_button(&mut self, state: ElementState, button: MouseButton) -> Option<Action> {
        let over_page = self.pointer_over_page();
        if state == ElementState::Pressed {
            // The mouse's own back and forward buttons work anywhere in the window.
            match button {
                MouseButton::Back => return Some(Action::Back),
                MouseButton::Forward => return Some(Action::Forward),
                _ => {}
            }
        }
        let send = match state {
            ElementState::Pressed => over_page,
            ElementState::Released => over_page || self.page_drag,
        };
        if !send {
            return None;
        }
        self.page_drag = state == ElementState::Pressed;
        let point = self.page_point()?;
        let browser = self.browser.as_ref()?;
        browser.send_input(input::mouse_button(state, button, point));
        (state == ElementState::Pressed).then_some(Action::FocusPage)
    }

    fn mouse_moved(&mut self) {
        let over_page = self.pointer_over_page();
        let was_over_page = std::mem::replace(&mut self.pointer_in_page, over_page);
        let (Some(browser), Some(point)) = (&self.browser, self.page_point()) else {
            return;
        };
        if over_page || self.page_drag {
            browser.send_input(InputEvent::MouseMove(MouseMoveEvent::new(point.into())));
        } else if was_over_page {
            browser.send_input(InputEvent::MouseLeftViewport(
                MouseLeftViewportEvent::default(),
            ));
        }
    }
}

/// The page a new tab opens with.
fn new_tab_url() -> Url {
    Url::parse(NEW_TAB_PAGE).expect("NEW_TAB_PAGE is a valid URL")
}

/// Close a tab. Closing the last one leaves a fresh blank tab, so the window stays open.
fn close_tab(browser: &mut Browser, chrome: &mut ChromeState, index: usize) {
    if browser.tabs().len() == 1 {
        browser.open_tab(new_tab_url());
        chrome.focus_address = true;
    }
    browser.close(index);
}

/// The Enter key (main or keypad), whatever the input method made of it.
fn is_enter(key: &KeyEvent) -> bool {
    matches!(key.logical_key, Key::Named(NamedKey::Enter))
        || matches!(
            key.physical_key,
            PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter)
        )
}

/// Browser keyboard shortcuts. These work wherever the keyboard is (page or address bar).
fn shortcut(event: &KeyEvent, mods: ModifiersState) -> Option<Action> {
    if event.state != ElementState::Pressed {
        return None;
    }
    let mac = cfg!(target_os = "macos");
    // Cmd on a Mac, Ctrl elsewhere.
    let command = if mac {
        mods.super_key()
    } else {
        mods.control_key()
    };
    match &event.logical_key {
        Key::Named(NamedKey::F5) => Some(Action::Reload),
        Key::Named(NamedKey::Tab) if mods.control_key() => Some(if mods.shift_key() {
            Action::PreviousTab
        } else {
            Action::NextTab
        }),
        Key::Named(NamedKey::ArrowLeft) if !mac && mods.alt_key() => Some(Action::Back),
        Key::Named(NamedKey::ArrowRight) if !mac && mods.alt_key() => Some(Action::Forward),
        Key::Character(c) if command && !mods.alt_key() => match c.to_lowercase().as_str() {
            "t" => Some(Action::NewTab),
            "w" => Some(Action::CloseActiveTab),
            "l" if mods.shift_key() => Some(Action::ToggleLimits),
            "u" if mods.shift_key() => Some(Action::ToggleUsage),
            "l" => Some(Action::FocusAddressBar),
            "r" => Some(Action::Reload),
            "f" if !mods.shift_key() => Some(Action::Find),
            "e" if mods.shift_key() => Some(Action::ToggleEditor),
            "p" if mods.shift_key() => Some(Action::TogglePlugins),
            "k" if mods.shift_key() => Some(Action::TogglePasswords),
            "s" if mods.shift_key() => Some(Action::ToggleNotes),
            // Ctrl+J, or Cmd+Shift+J on a Mac (Cmd+J is taken there), as in Chrome.
            "j" if mac == mods.shift_key() => Some(Action::ToggleDownloads),
            "d" if !mods.shift_key() => Some(Action::ToggleBookmark),
            "o" if mods.shift_key() => Some(Action::ShowLibrary(Section::Bookmarks)),
            // Cmd+H hides the app on a Mac, so history is Cmd+Y there, as in Safari.
            "h" if !mac && !mods.shift_key() => Some(Action::ShowLibrary(Section::History)),
            "y" if mac && !mods.shift_key() => Some(Action::ShowLibrary(Section::History)),
            // Page zoom, as in other browsers: Ctrl/Cmd with +, - and 0. "=" is the
            // unshifted + key on most keyboards.
            "+" | "=" => Some(Action::Zoom(zoom::ZoomStep::In)),
            "-" => Some(Action::Zoom(zoom::ZoomStep::Out)),
            "0" => Some(Action::Zoom(zoom::ZoomStep::Reset)),
            "[" if mac => Some(Action::Back),
            "]" if mac => Some(Action::Forward),
            _ => None,
        },
        _ => None,
    }
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("custom-browser")
            .with_inner_size(LogicalSize::new(1024.0, 768.0));
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(err) => return self.fail(event_loop, format!("failed to create window: {err}")),
        };
        println!("window opened: size={:?}", window.inner_size());
        let gfx = match Gfx::new(window.clone(), &self.theme.tokens) {
            Ok(gfx) => gfx,
            Err(err) => return self.fail(event_loop, format!("failed to set up GPU: {err}")),
        };
        let proxy = self.proxy.clone();
        // Sending fails only when the event loop has already exited.
        let wake = move || drop(proxy.send_event(AppEvent::WakeServo));
        match Browser::new(
            window.clone(),
            wake,
            self.url.clone(),
            gfx.initial_page_size(&self.theme.tokens),
            self.limits_panel.limits.clone(),
            &self.popups.settings,
        ) {
            Ok(browser) => self.browser = Some(browser),
            Err(err) => return self.fail(event_loop, format!("failed to start Servo: {err}")),
        }
        println!("loading {}", shorten(self.url.as_str()));
        window.request_redraw();
        self.gfx = Some(gfx);
        self.backdrop.reload(self.theme.tokens.backdrop.blur);
        self.limits_due = self.limits_interval().map(|every| Instant::now() + every);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // Save theme edits, bookmarks and history once they have settled, and wake up in
        // time to do it.
        let now = Instant::now();
        if self.editor.save_due().is_some_and(|due| now >= due) {
            self.save_tokens();
        }
        self.library.save(Some(now));
        self.downloads.save(Some(now));
        let mut next = [
            self.editor.save_due(),
            self.library.save_due(),
            self.downloads.save_due(),
        ]
        .into_iter()
        .flatten()
        .min();
        // Redraw the chrome when egui asked to.
        if let Some(due) = self.chrome_repaint_at {
            if Instant::now() >= due {
                self.chrome_repaint_at = None;
                if let Some(gfx) = &self.gfx {
                    gfx.window.request_redraw();
                }
            } else {
                next = Some(next.map_or(due, |n| n.min(due)));
            }
        }
        // Save changes from the Limits panel once they have settled.
        match self.limits_panel.save_due() {
            Some(due) if Instant::now() >= due => self.limits_panel.save(),
            Some(due) => next = Some(next.map_or(due, |n| n.min(due))),
            None => {}
        }
        // Now and then, put idle tabs to sleep and update the usage readout.
        if self.limits_due.is_some_and(|due| Instant::now() >= due) {
            self.limits_tick();
            self.limits_due = self.limits_interval().map(|every| Instant::now() + every);
        }
        if let Some(due) = self.limits_due {
            next = Some(next.map_or(due, |n| n.min(due)));
        }
        // Lock the passwords and empty the clipboard on time.
        if let Some(due) = self.passwords.tick(Instant::now()) {
            next = Some(next.map_or(due, |n| n.min(due)));
        }
        event_loop.set_control_flow(match next {
            Some(due) => ControlFlow::WaitUntil(due),
            None => ControlFlow::Wait,
        });
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::WakeServo => {
                if let Some(browser) = &mut self.browser {
                    browser.spin();
                    if browser.update() {
                        self.chrome.focus_address = false;
                    }
                    let requests = browser.take_download_requests();
                    if !requests.is_empty() {
                        self.downloads.handle(requests);
                        if let Some(gfx) = &self.gfx {
                            gfx.window.request_redraw();
                        }
                    }
                    for (tab, query) in browser.take_searches() {
                        let target = browser
                            .tabs()
                            .iter()
                            .find(|t| t.id() == tab)
                            .and_then(browser::Tab::webview);
                        if let (Some(webview), Some(url)) =
                            (target, self.search.results_url(&query))
                        {
                            println!("searching {} for {query:?}", self.search.name());
                            webview.load(url);
                        }
                    }
                }
                self.record_history();
            }
            AppEvent::FileWindowClosed => {
                if let Some(gfx) = &self.gfx {
                    gfx.window.request_redraw();
                }
            }
            AppEvent::BackdropLoaded => {
                if let Some(gfx) = &self.gfx
                    && self.backdrop.poll(gfx.egui_state.egui_ctx())
                {
                    gfx.window.request_redraw();
                }
            }
            AppEvent::FindWake => {
                if self.find.poll()
                    && let Some(gfx) = &self.gfx
                {
                    gfx.window.request_redraw();
                }
            }
            AppEvent::PasswordsWake => {
                self.passwords.poll();
                if let Some(gfx) = &self.gfx {
                    gfx.window.request_redraw();
                }
            }
            AppEvent::NotesDone => {
                if self.notes.poll()
                    && let Some(gfx) = &self.gfx
                {
                    gfx.window.request_redraw();
                }
            }
            AppEvent::Downloads => {
                if self.downloads.poll()
                    && let Some(gfx) = &self.gfx
                {
                    gfx.window.request_redraw();
                }
            }
            AppEvent::PluginJobDone => {
                // A backdrop pack may have been turned on or off.
                self.backdrop.check_file(self.theme.tokens.backdrop.blur);
                // A notes pack may have been turned on or removed.
                self.notes.reload_pack();
                if self.plugin_panel.poll() {
                    let (search, error) = search::load(&search::settings_path());
                    if let Some(err) = error {
                        eprintln!("search: {err}");
                    }
                    println!("search: {}", search.name());
                    self.search = search;
                }
                if let Some(gfx) = &self.gfx {
                    gfx.window.request_redraw();
                }
            }
            // Edits from the theme editor that are not saved yet win over the file; the
            // save that follows brings the file up to date.
            AppEvent::TokensReloaded(_) if self.editor.has_unsaved_changes() => {}
            AppEvent::TokensReloaded(reload) => match *reload {
                Ok(tokens) => {
                    println!("theme: reloaded");
                    if let Some(gfx) = self.gfx.as_mut() {
                        gfx.apply_tokens(&tokens);
                    }
                    self.backdrop.check_blur(tokens.backdrop.blur);
                    self.theme = ThemeState {
                        tokens,
                        error: None,
                    };
                }
                Err(err) => {
                    eprintln!("theme: {err}");
                    self.theme.error = Some(err);
                    if let Some(gfx) = &self.gfx {
                        gfx.window.request_redraw();
                    }
                }
            },
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let page_covered = self.page_covered();
        let Some(gfx) = self.gfx.as_mut() else { return };
        if let Some(browser) = &self.browser {
            browser.spin();
        }

        // Keyboard: browser shortcuts first, then the address bar if it is being typed
        // in, otherwise the page.
        if let WindowEvent::KeyboardInput { event: key, .. } = &event {
            if let Some(action) = shortcut(key, self.modifiers) {
                self.apply(action);
                return;
            }
            if !gfx.text_edit_focused && !page_covered {
                if let Some(browser) = &self.browser {
                    browser.send_input(input::keyboard(key, self.modifiers));
                }
                return;
            }
            // Enter in the address bar is spotted here as well as by egui. On Windows,
            // when an input method is switched on for the field, Windows hands Enter to
            // the input method and egui never sees it. The physical key is still Enter.
            if key.state == ElementState::Pressed && !self.ime_composing && is_enter(key) {
                self.chrome.submit_address = true;
                gfx.window.request_redraw();
            }
        }
        if let WindowEvent::Ime(ime) = &event {
            self.ime_composing = match ime {
                Ime::Preedit(text, _) => !text.is_empty(),
                Ime::Enabled | Ime::Commit(_) | Ime::Disabled => false,
            };
        }

        let response = gfx.egui_state.on_window_event(&gfx.window, &event);
        // egui says every RedrawRequested needs a repaint, which used to start the next
        // frame straight away, so the window redrew without end (using several CPU cores
        // even on a still page). Frames egui really wants come from `repaint_in` instead.
        if response.repaint && !matches!(event, WindowEvent::RedrawRequested) {
            gfx.window.request_redraw();
        }
        let mut action = None;
        match event {
            WindowEvent::CloseRequested => {
                if self.editor.has_unsaved_changes() {
                    let result = theme::save_file(&self.tokens_path, &self.theme.tokens);
                    if let Err(err) = &result {
                        eprintln!("theme: {err}");
                    }
                    self.editor.saved(result);
                }
                if self.limits_panel.save_due().is_some() {
                    self.limits_panel.save();
                }
                self.library.save(None);
                self.passwords.shutdown();
                self.downloads.shutdown();
                println!("close requested, exiting");
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                gfx.resize(size.width, size.height);
                // Windows reports a minimised window as a resize (to nothing).
                self.update_pacer();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(browser) = &mut self.browser {
                    browser.set_scale_factor(scale_factor);
                }
            }
            WindowEvent::Focused(focused) => {
                self.window_focused = focused;
                self.update_page_focus();
                self.update_pacer();
            }
            WindowEvent::Occluded(occluded) => {
                self.window_occluded = occluded;
                self.update_pacer();
            }
            WindowEvent::ModifiersChanged(mods) => self.modifiers = mods.state(),
            // A picture dropped on the window while the theme editor is open becomes the
            // background.
            WindowEvent::DroppedFile(path) if self.editor.open => {
                editor::dropped_picture(&mut self.backdrop, &path, self.theme.tokens.backdrop.blur);
                gfx.window.request_redraw();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = position;
                self.mouse_moved();
            }
            WindowEvent::CursorLeft { .. } => {
                if std::mem::take(&mut self.pointer_in_page)
                    && let Some(browser) = &self.browser
                {
                    browser.send_input(InputEvent::MouseLeftViewport(
                        MouseLeftViewportEvent::default(),
                    ));
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                action = self.mouse_button(state, button);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (Some(browser), Some(at)) = (&self.browser, self.page_point()) else {
                    return;
                };
                if !self.pointer_in_page {
                    return;
                }
                let (dx, dy, mode) = match delta {
                    // 76 px per line matches Servo's own winit example.
                    MouseScrollDelta::LineDelta(x, y) => {
                        (x as f64 * 76.0, y as f64 * 76.0, WheelMode::DeltaLine)
                    }
                    MouseScrollDelta::PixelDelta(p) => (p.x, p.y, WheelMode::DeltaPixel),
                };
                browser.send_input(InputEvent::Wheel(WheelEvent::new(
                    WheelDelta {
                        x: dx,
                        y: dy,
                        z: 0.0,
                        mode,
                    },
                    at.into(),
                    input::modifiers(self.modifiers),
                )));
            }
            WindowEvent::RedrawRequested => {
                self.record_history();
                let Some(gfx) = self.gfx.as_mut() else { return };
                let tokens_file = self.tokens_path.display().to_string();
                if let Some(browser) = &self.browser {
                    self.popups.receive(browser.take_popups());
                    self.popups.poll_files();
                    if let Some((tab, (x, y))) = self.popups.take_reopen()
                        && tab == browser.active().id()
                    {
                        let at = DevicePoint::new(x, y);
                        for state in [ElementState::Pressed, ElementState::Released] {
                            browser.send_input(input::mouse_button(state, MouseButton::Left, at));
                        }
                    }
                }
                let report = gfx.render(
                    self.browser.as_ref(),
                    &self.library,
                    &mut self.theme,
                    &mut self.editor,
                    SidePanels {
                        plugins: &mut self.plugin_panel,
                        limits: &mut self.limits_panel,
                        popups: &mut self.popups,
                        backdrop: &mut self.backdrop,
                        passwords: &mut self.passwords,
                        find: &mut self.find,
                        notes: &mut self.notes,
                        downloads: &mut self.downloads,
                        usage: &mut self.usage_window,
                    },
                    &tokens_file,
                    &mut self.chrome,
                );
                if report.tokens_changed {
                    gfx.apply_tokens(&self.theme.tokens);
                    self.backdrop.check_blur(self.theme.tokens.backdrop.blur);
                }
                let limits_changed = report.limits_changed;
                // Chrome animations follow the frame-rate limit too.
                self.chrome_repaint_at = report.repaint_in.map(|delay| {
                    let frame = Duration::from_secs(1) / self.limits_panel.limits.front_fps();
                    Instant::now() + delay.max(frame)
                });
                self.usage_window
                    .count_frame(report.presented, report.new_page_frame);
                if report.presented && report.new_page_content && !self.page_drawn {
                    self.page_drawn = true;
                    println!("first Servo frame drawn in the window");
                }
                if limits_changed {
                    self.limits_changed();
                }
                if report.pages_changed {
                    self.popups.save();
                    if let Some(browser) = &self.browser {
                        browser.set_page_settings(&self.popups.settings);
                    }
                }
                for action in report.actions {
                    self.apply(action);
                }
                self.update_page_focus();
                let loaded = self.browser.as_ref().is_some_and(Browser::load_complete);
                if self.auto_close && self.page_drawn && loaded {
                    println!("page loaded and drawn, auto-closing");
                    event_loop.exit();
                }
            }
            _ => {}
        }
        if let Some(action) = action {
            self.apply(action);
        }
    }
}

fn main() -> Result<std::process::ExitCode, winit::error::EventLoopError> {
    // Servo's networking uses rustls; pick its crypto backend once per process.
    // This fails only if a provider is already installed, which is fine.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    // `cargo run -- plugin ...` manages plugin packs and exits without opening a window.
    if let Some(code) = plugins::run_command() {
        return Ok(code);
    }

    let url = match start_url() {
        Ok(url) => url,
        Err(err) => {
            eprintln!("{err}");
            return Ok(std::process::ExitCode::FAILURE);
        }
    };
    let tokens_path = theme::tokens_path();
    let (tokens, error) = theme::load_startup(&tokens_path);

    let (search, search_error) = search::load(&search::settings_path());
    if let Some(err) = search_error {
        eprintln!("search: {err}");
    }
    println!("search: {}", search.name());
    let library = Library::load(&store::data_dir());

    println!("bookmarks and history: {}", library::data_dir_display());

    let limits_path = limits::settings_path();
    let (limits, limits_error) = limits::load(&limits_path);
    if let Some(err) = limits_error {
        eprintln!("limits: {err}");
    }
    println!("limits: {}", limits.summary());

    let pages_path = popups::settings_path();
    let (pages, pages_error) = popups::load(&pages_path);
    if let Some(err) = pages_error {
        eprintln!("pages: {err}");
    }

    let event_loop = EventLoop::<AppEvent>::with_user_event().build()?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = event_loop.create_proxy();
    theme::watch::spawn(tokens_path.clone(), move |reload| {
        let _ = proxy.send_event(AppEvent::TokensReloaded(Box::new(reload)));
    });
    let downloads = downloads::Downloads::load(&store::data_dir(), {
        let proxy = event_loop.create_proxy();
        move || {
            let _ = proxy.send_event(AppEvent::Downloads);
        }
    });
    println!("downloads: {}", downloads.folder().display());
    let mut popups = popups::Popups::new(pages, pages_path);
    popups.file_wake = Some({
        let proxy = event_loop.create_proxy();
        std::sync::Arc::new(move || {
            let _ = proxy.send_event(AppEvent::FileWindowClosed);
        })
    });
    let mut app = App {
        proxy: event_loop.create_proxy(),
        limits_panel: limits::panel::LimitsPanel::new(limits, limits_path),
        popups,
        meter: limits::usage::Meter::default(),
        usage_window: usage_window::UsageWindow::default(),
        limits_due: None,
        memory_sleep_after: None,
        window_occluded: false,
        chrome_repaint_at: None,
        search,
        url,
        theme: ThemeState { tokens, error },
        tokens_path,
        editor: Editor::default(),
        plugin_panel: plugin_panel::PluginPanel::new({
            let proxy = event_loop.create_proxy();
            move || {
                let _ = proxy.send_event(AppEvent::PluginJobDone);
            }
        }),
        find: find::FindBar::new({
            let proxy = event_loop.create_proxy();
            move || {
                let _ = proxy.send_event(AppEvent::FindWake);
            }
        }),
        passwords: passwords::panel::PasswordPanel::new({
            let proxy = event_loop.create_proxy();
            move || {
                let _ = proxy.send_event(AppEvent::PasswordsWake);
            }
        }),
        notes: notes::NotesPanel::new({
            let proxy = event_loop.create_proxy();
            move || {
                let _ = proxy.send_event(AppEvent::NotesDone);
            }
        }),
        library,
        backdrop: backdrop::Backdrop::new({
            let proxy = event_loop.create_proxy();
            move || {
                let _ = proxy.send_event(AppEvent::BackdropLoaded);
            }
        }),
        downloads,
        gfx: None,
        browser: None,
        chrome: ChromeState::default(),
        cursor: PhysicalPosition::new(0.0, 0.0),
        modifiers: ModifiersState::empty(),
        pointer_in_page: false,
        page_drag: false,
        window_focused: true,
        ime_composing: false,
        auto_close: std::env::var_os("SMOKE_TEST_AUTOCLOSE").is_some(),
        page_drawn: false,
        failed: false,
    };
    event_loop.run_app(&mut app)?;
    Ok(if app.failed {
        std::process::ExitCode::FAILURE
    } else {
        std::process::ExitCode::SUCCESS
    })
}

#[cfg(test)]
mod start_url_tests {
    use super::url_from_arg;

    #[test]
    fn addresses_pass_through() {
        assert_eq!(
            url_from_arg("https://servo.org/").unwrap().as_str(),
            "https://servo.org/"
        );
        assert_eq!(
            url_from_arg("data:text/html,hi").unwrap().as_str(),
            "data:text/html,hi"
        );
    }

    #[test]
    fn existing_files_become_file_addresses() {
        // Relative to the package folder, where the tests run.
        let url = url_from_arg("test-pages/popups.html").unwrap();
        assert_eq!(url.scheme(), "file");
        assert!(url.path().ends_with("/test-pages/popups.html"));
        let absolute = std::path::absolute("test-pages/popups.html").unwrap();
        let url = url_from_arg(&absolute.display().to_string()).unwrap();
        assert_eq!(url.scheme(), "file");
    }

    #[test]
    fn missing_files_are_named() {
        let err = url_from_arg("no-such-folder/nope.html").unwrap_err();
        assert!(err.contains("file not found"), "{err}");
        assert!(err.contains("nope.html"), "{err}");
    }
}
