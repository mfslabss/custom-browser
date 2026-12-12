//! custom-browser: a winit window with egui chrome (drawn with wgpu) around one Servo web view.
//!
//! Usage: `custom-browser [URL or file path]`. With no argument a small built-in page loads.
//!
//! The look of the chrome comes from design tokens in `theme/tokens.json` (see [`theme`]),
//! reloaded live when the file changes.
//!
//! Set `SMOKE_TEST_AUTOCLOSE=1` to close the window automatically once the page has loaded
//! and a Servo frame with visible content has been drawn (used by headless CI).

mod browser;
mod plugins;
mod theme;

use std::sync::Arc;

use browser::Browser;
use servo::{DevicePoint, WheelMode};
use url::Url;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

/// Page shown when no URL is given. A data: URL needs no network, so CI can check it.
const DEFAULT_PAGE: &str = "data:text/html,<!DOCTYPE html><html><head><title>Hello from Servo</title>\
<style>body{font-family:sans-serif;margin:0;padding:2em;background:linear-gradient(135deg,%23fde68a,%23f472b6);min-height:100vh}\
h1{color:%231e1b4b}</style></head><body><h1>Hello from Servo</h1>\
<p>This page is laid out and painted by Servo, then shown inside the egui window.</p>\
<ul><li>HTML and CSS by Servo</li><li>Chrome by egui</li><li>Window by winit</li></ul></body></html>";

/// Events sent to the winit loop from other threads.
#[derive(Debug)]
enum AppEvent {
    /// Servo has work to do on the main thread.
    WakeServo,
    /// The tokens file changed on disk.
    TokensReloaded(theme::watch::Reload),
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
    /// Latest Servo frame, uploaded as an egui texture.
    page_texture: Option<egui::TextureHandle>,
    /// Where the page is drawn, in physical pixels (for mapping mouse input).
    page_origin: PhysicalPosition<f64>,
    clear_color: wgpu::Color,
}

/// What happened during one call to [`Gfx::render`].
#[derive(Default)]
struct FrameReport {
    presented: bool,
    /// A new Servo frame with more than one colour in it was uploaded.
    new_page_content: bool,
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
            page_texture: None,
            page_origin: PhysicalPosition::new(0.0, 0.0),
            clear_color,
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
    fn render(&mut self, browser: Option<&Browser>, theme: &ThemeState) -> FrameReport {
        let mut report = FrameReport::default();
        let ctx = self.egui_state.egui_ctx().clone();

        if let Some(image) = browser.and_then(Browser::take_frame) {
            let size = [image.width() as usize, image.height() as usize];
            let pixels = image.as_raw();
            report.new_page_content = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[..] != pixels[..4]);
            // Servo's framebuffer holds premultiplied alpha.
            let color_image = egui::ColorImage::from_rgba_premultiplied(size, pixels);
            match &mut self.page_texture {
                Some(tex) => tex.set(color_image, egui::TextureOptions::NEAREST),
                None => {
                    self.page_texture = Some(ctx.load_texture(
                        "servo-page",
                        color_image,
                        egui::TextureOptions::NEAREST,
                    ))
                }
            }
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
        let page_texture = self.page_texture.clone();
        let output = ctx.run_ui(raw_input, |ui| {
            let tokens = &theme.tokens;
            egui::Panel::top("toolbar")
                .frame(theme::egui_style::toolbar_frame(tokens))
                .exact_size(tokens.size.toolbar_height)
                .resizable(false)
                .show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.strong("custom-browser");
                        ui.separator();
                        let title = browser.and_then(Browser::title).unwrap_or_default();
                        let url = browser
                            .and_then(Browser::url)
                            .map(|u| shorten(u.as_str()))
                            .unwrap_or_default();
                        ui.label(title);
                        ui.weak(url);
                    });
                });
            if let Some(error) = &theme.error {
                // Say what is wrong with the tokens file until it is fixed.
                egui::Panel::top("theme-error")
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
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    page_rect = ui.max_rect();
                    match &page_texture {
                        Some(tex) => {
                            // Show the frame at 1:1 device pixels, anchored top-left, so a
                            // frame from before a resize is never stretched.
                            let size = tex.resolution_vec2() / ui.ctx().pixels_per_point();
                            ui.put(
                                egui::Rect::from_min_size(page_rect.min, size),
                                egui::Image::new(tex),
                            );
                        }
                        None => {
                            ui.centered_and_justified(|ui| ui.label("Loading…"));
                        }
                    }
                });
        });
        self.egui_state
            .handle_platform_output(&self.window, output.platform_output);

        let ppp = output.pixels_per_point as f64;
        self.page_origin =
            PhysicalPosition::new(page_rect.min.x as f64 * ppp, page_rect.min.y as f64 * ppp);
        if let Some(browser) = browser {
            let width = (page_rect.width() as f64 * ppp).round() as u32;
            let height = (page_rect.height() as f64 * ppp).round() as u32;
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
        report
    }

    /// Initial size of the page area, before egui has laid anything out.
    fn initial_page_size(&self, tokens: &theme::Tokens) -> PhysicalSize<u32> {
        let toolbar = (tokens.size.toolbar_height as f64 * self.window.scale_factor()) as u32;
        PhysicalSize::new(
            self.config.width,
            self.config.height.saturating_sub(toolbar).max(1),
        )
    }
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
        return Url::parse(DEFAULT_PAGE).map_err(|e| format!("built-in page: {e}"));
    };
    if let Ok(url) = Url::parse(&arg) {
        return Ok(url);
    }
    let path = std::path::absolute(&arg).map_err(|e| format!("{arg}: {e}"))?;
    Url::from_file_path(&path).map_err(|()| format!("not a URL or file path: {arg}"))
}

struct App {
    proxy: EventLoopProxy<AppEvent>,
    url: Url,
    theme: ThemeState,
    gfx: Option<Gfx>,
    browser: Option<Browser>,
    cursor: PhysicalPosition<f64>,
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
        ) {
            Ok(browser) => self.browser = Some(browser),
            Err(err) => return self.fail(event_loop, format!("failed to start Servo: {err}")),
        }
        println!("loading {}", shorten(self.url.as_str()));
        window.request_redraw();
        self.gfx = Some(gfx);
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::WakeServo => {
                if let Some(browser) = &self.browser {
                    browser.spin();
                }
            }
            AppEvent::TokensReloaded(Ok(tokens)) => {
                println!("theme: reloaded");
                if let Some(gfx) = self.gfx.as_mut() {
                    gfx.apply_tokens(&tokens);
                }
                self.theme = ThemeState {
                    tokens,
                    error: None,
                };
            }
            AppEvent::TokensReloaded(Err(err)) => {
                eprintln!("theme: {err}");
                self.theme.error = Some(err);
                if let Some(gfx) = &self.gfx {
                    gfx.window.request_redraw();
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(gfx) = self.gfx.as_mut() else { return };
        if let Some(browser) = &self.browser {
            browser.spin();
        }
        let response = gfx.egui_state.on_window_event(&gfx.window, &event);
        if response.repaint {
            gfx.window.request_redraw();
        }
        match event {
            WindowEvent::CloseRequested => {
                println!("close requested, exiting");
                event_loop.exit();
            }
            WindowEvent::Resized(size) => gfx.resize(size.width, size.height),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(browser) = &self.browser {
                    browser.set_scale_factor(scale_factor);
                }
            }
            WindowEvent::CursorMoved { position, .. } => self.cursor = position,
            WindowEvent::MouseWheel { delta, .. } => {
                let Some(browser) = &self.browser else { return };
                let (dx, dy, mode) = match delta {
                    // 76 px per line matches Servo's own winit example.
                    MouseScrollDelta::LineDelta(x, y) => {
                        (x as f64 * 76.0, y as f64 * 76.0, WheelMode::DeltaLine)
                    }
                    MouseScrollDelta::PixelDelta(p) => (p.x, p.y, WheelMode::DeltaPixel),
                };
                let at = DevicePoint::new(
                    (self.cursor.x - gfx.page_origin.x) as f32,
                    (self.cursor.y - gfx.page_origin.y) as f32,
                );
                browser.scroll(dx, dy, mode, at);
            }
            WindowEvent::RedrawRequested => {
                let report = gfx.render(self.browser.as_ref(), &self.theme);
                if report.presented && report.new_page_content && !self.page_drawn {
                    self.page_drawn = true;
                    println!("first Servo frame drawn in the window");
                }
                let loaded = self.browser.as_ref().is_some_and(Browser::load_complete);
                if self.auto_close && self.page_drawn && loaded {
                    println!("page loaded and drawn, auto-closing");
                    event_loop.exit();
                }
            }
            _ => {}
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

    let event_loop = EventLoop::<AppEvent>::with_user_event().build()?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = event_loop.create_proxy();
    theme::watch::spawn(tokens_path, move |reload| {
        let _ = proxy.send_event(AppEvent::TokensReloaded(reload));
    });
    let mut app = App {
        proxy: event_loop.create_proxy(),
        url,
        theme: ThemeState { tokens, error },
        gfx: None,
        browser: None,
        cursor: PhysicalPosition::new(0.0, 0.0),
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
