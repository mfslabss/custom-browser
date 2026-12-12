//! Smoke test: open a single native window with winit and exit cleanly when it is closed.
//!
//! Set `SMOKE_TEST_AUTOCLOSE=1` to close the window automatically after it is
//! first drawn (used to check the window opens in headless/CI environments).

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

#[derive(Default)]
struct App {
    window: Option<Window>,
    auto_close: bool,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("custom-browser")
            .with_inner_size(LogicalSize::new(1024.0, 768.0));
        match event_loop.create_window(attrs) {
            Ok(window) => {
                println!(
                    "window opened: id={:?} size={:?}",
                    window.id(),
                    window.inner_size()
                );
                window.request_redraw();
                self.window = Some(window);
            }
            Err(err) => {
                eprintln!("failed to create window: {err}");
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                println!("close requested, exiting");
                event_loop.exit();
            }
            WindowEvent::RedrawRequested if self.auto_close => {
                println!("first frame reached, auto-closing");
                event_loop.exit();
            }
            _ => {}
        }
    }
}

fn main() -> Result<(), winit::error::EventLoopError> {
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = App {
        auto_close: std::env::var_os("SMOKE_TEST_AUTOCLOSE").is_some(),
        ..App::default()
    };
    event_loop.run_app(&mut app)
}
