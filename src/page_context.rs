//! The off-screen OpenGL context Servo paints pages into.
//!
//! Servo's own [`servo::SoftwareRenderingContext`] asks for a *software* OpenGL driver.
//! On Linux that means Mesa's llvmpipe, which rasterises every page frame on the CPU. On
//! Windows and macOS it picks the low-power GPU. This context asks for the low-power GPU
//! on every system instead, so page painting runs on the graphics card everywhere while
//! still preferring the integrated GPU on laptops (lighter on the battery).
//!
//! It also lets the browser read a finished frame straight into a buffer it reuses, with
//! no extra allocation and no row flipping on the CPU (the window draws the frame upside
//! down instead, which costs nothing). See [`PageRenderingContext::read_frame_into`].
//!
//! Set `CUSTOM_BROWSER_RENDERER=software` to go back to the software driver, for example
//! to compare speed or to work around a broken graphics driver. If the GPU context cannot
//! be created at all, the browser falls back to software by itself.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use euclid::default::Size2D as UntypedSize2D;
use gleam::gl::{self, Gl};
use servo::RenderingContext;
use surfman::chains::{PreserveBuffer, SwapChain};
use surfman::{
    Connection, Context, ContextAttributeFlags, ContextAttributes, Device, Error, GLApi, GLVersion,
    Surface, SurfaceAccess, SurfaceInfo, SurfaceTexture, SurfaceType,
};
use winit::dpi::PhysicalSize;

/// Which OpenGL driver paints the pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renderer {
    /// The graphics card (preferring the integrated, low-power one).
    Gpu,
    /// A CPU-only driver. Slow, but works without a working GPU driver.
    Software,
}

impl Renderer {
    /// The renderer asked for with `CUSTOM_BROWSER_RENDERER`, GPU by default.
    pub fn from_env() -> Self {
        match std::env::var("CUSTOM_BROWSER_RENDERER") {
            Ok(v) if v.eq_ignore_ascii_case("software") => Renderer::Software,
            _ => Renderer::Gpu,
        }
    }
}

pub struct PageRenderingContext {
    size: Cell<PhysicalSize<u32>>,
    gleam_gl: Rc<dyn Gl>,
    glow_gl: Arc<glow::Context>,
    device: RefCell<Device>,
    context: RefCell<Context>,
    swap_chain: SwapChain<Device>,
}

impl PageRenderingContext {
    /// Create the context, falling back to the software driver if the GPU one fails.
    pub fn new(size: PhysicalSize<u32>, renderer: Renderer) -> Result<Self, String> {
        match Self::with_renderer(size, renderer) {
            Ok(context) => Ok(context),
            Err(e) if renderer == Renderer::Gpu => {
                eprintln!("page rendering: GPU context failed ({e:?}), using software instead");
                Self::with_renderer(size, Renderer::Software)
                    .map_err(|e| format!("create Servo GL context: {e:?}"))
            }
            Err(e) => Err(format!("create Servo GL context: {e:?}")),
        }
    }

    fn with_renderer(size: PhysicalSize<u32>, renderer: Renderer) -> Result<Self, Error> {
        let size = PhysicalSize::new(size.width.max(1), size.height.max(1));
        let connection = Connection::new()?;
        let adapter = match renderer {
            Renderer::Gpu => connection.create_low_power_adapter()?,
            Renderer::Software => connection.create_software_adapter()?,
        };
        let device = connection.create_device(&adapter)?;

        // Same context settings as Servo's own rendering contexts.
        let flags = ContextAttributeFlags::ALPHA
            | ContextAttributeFlags::DEPTH
            | ContextAttributeFlags::STENCIL;
        let gl_api = connection.gl_api();
        let version = match gl_api {
            GLApi::GLES => GLVersion { major: 3, minor: 0 },
            GLApi::GL => GLVersion { major: 3, minor: 2 },
        };
        let descriptor = device.create_context_descriptor(&ContextAttributes { flags, version })?;
        let mut context = device.create_context(&descriptor, None)?;
        if let Err(e) = device.make_context_current(&context) {
            let _ = device.destroy_context(&mut context);
            return Err(e);
        }

        // Loading GL function pointers is unsafe because the loader returns raw pointers;
        // surfman hands back the ones for the context made current just above.
        #[allow(unsafe_code)]
        let gleam_gl: Rc<dyn Gl> = match gl_api {
            GLApi::GL => unsafe { gl::GlFns::load_with(|f| device.get_proc_address(&context, f)) },
            GLApi::GLES => unsafe {
                gl::GlesFns::load_with(|f| device.get_proc_address(&context, f))
            },
        };
        #[allow(unsafe_code)]
        let glow_gl = unsafe {
            glow::Context::from_loader_function(|f| device.get_proc_address(&context, f))
        };

        let surface_size = euclid::Size2D::new(size.width as i32, size.height as i32);
        let built = device
            .create_surface(
                &context,
                SurfaceAccess::GPUOnly,
                SurfaceType::Generic { size: surface_size },
            )
            .and_then(|surface| {
                device
                    .bind_surface_to_context(&mut context, surface)
                    .map_err(|(e, mut surface)| {
                        let _ = device.destroy_surface(&mut context, &mut surface);
                        e
                    })
            })
            .and_then(|()| device.make_context_current(&context))
            .and_then(|()| {
                SwapChain::create_attached(&device, &mut context, SurfaceAccess::GPUOnly)
            });
        let swap_chain = match built {
            Ok(chain) => chain,
            Err(e) => {
                let _ = device.destroy_context(&mut context);
                return Err(e);
            }
        };

        println!("page rendering: {renderer:?} OpenGL ({gl_api:?})");
        Ok(Self {
            size: Cell::new(size),
            gleam_gl,
            glow_gl: Arc::new(glow_gl),
            device: RefCell::new(device),
            context: RefCell::new(context),
            swap_chain,
        })
    }

    fn framebuffer_id(&self) -> u32 {
        let device = self.device.borrow();
        let context = self.context.borrow();
        device
            .context_surface_info(&context)
            .ok()
            .flatten()
            .and_then(|info| info.framebuffer_object)
            .map_or(0, |fb| fb.0.get())
    }

    /// Wait until the GPU has finished drawing. Only used to time painting separately
    /// from reading (see [`crate::frame_stats`]); reading waits for it anyway.
    pub fn finish(&self) {
        self.gleam_gl.finish();
    }

    /// Read the whole frame Servo just painted into `pixels` (RGBA, premultiplied alpha),
    /// reusing its allocation. Rows come out bottom-up, as OpenGL stores them. Returns
    /// the frame size, or `None` if reading failed.
    pub fn read_frame_into(&self, pixels: &mut Vec<u8>) -> Option<PhysicalSize<u32>> {
        let size = self.size.get();
        let len = size.width as usize * size.height as usize * 4;
        // Resizing to the same length keeps the allocation; a smaller frame keeps it too.
        pixels.resize(len, 0);
        let gl = &self.gleam_gl;
        gl.bind_framebuffer(gl::FRAMEBUFFER, self.framebuffer_id());
        // Works around a Mesa bug Servo also guards against (servo/servo#18606).
        gl.bind_vertex_array(0);
        gl.pixel_store_i(gl::PACK_ALIGNMENT, 4);
        gl.read_pixels_into_buffer(
            0,
            0,
            size.width as i32,
            size.height as i32,
            gl::RGBA,
            gl::UNSIGNED_BYTE,
            pixels,
        );
        let error = gl.get_error();
        if error != gl::NO_ERROR {
            eprintln!("page rendering: GL error 0x{error:x} while reading the frame");
            return None;
        }
        Some(size)
    }
}

impl Drop for PageRenderingContext {
    fn drop(&mut self) {
        let device = &mut self.device.borrow_mut();
        let context = &mut self.context.borrow_mut();
        let _ = self.swap_chain.destroy(device, context);
        let _ = device.destroy_context(context);
    }
}

impl RenderingContext for PageRenderingContext {
    fn prepare_for_rendering(&self) {
        self.gleam_gl
            .bind_framebuffer(gl::FRAMEBUFFER, self.framebuffer_id());
    }

    fn read_to_image(&self, rect: servo::DeviceIntRect) -> Option<servo::RgbaImage> {
        // Servo calls this for screenshots. Read the rectangle and flip it upright.
        let gl = &self.gleam_gl;
        gl.bind_framebuffer(gl::FRAMEBUFFER, self.framebuffer_id());
        gl.bind_vertex_array(0);
        let mut pixels = gl.read_pixels(
            rect.min.x,
            rect.min.y,
            rect.width(),
            rect.height(),
            gl::RGBA,
            gl::UNSIGNED_BYTE,
        );
        let (width, height) = (rect.width() as usize, rect.height() as usize);
        let stride = width * 4;
        for y in 0..height / 2 {
            let (top, bottom) = pixels.split_at_mut((height - y - 1) * stride);
            top[y * stride..(y + 1) * stride].swap_with_slice(&mut bottom[..stride]);
        }
        servo::RgbaImage::from_raw(width as u32, height as u32, pixels)
    }

    fn size(&self) -> PhysicalSize<u32> {
        self.size.get()
    }

    fn resize(&self, size: PhysicalSize<u32>) {
        if size.width == 0 || size.height == 0 || self.size.get() == size {
            return;
        }
        self.size.set(size);
        let device = &mut self.device.borrow_mut();
        let context = &mut self.context.borrow_mut();
        let size = euclid::Size2D::new(size.width as i32, size.height as i32);
        let _ = self.swap_chain.resize(device, context, size);
    }

    fn present(&self) {
        let device = &mut self.device.borrow_mut();
        let context = &mut self.context.borrow_mut();
        let _ = self
            .swap_chain
            .swap_buffers(device, context, PreserveBuffer::No);
    }

    fn make_current(&self) -> Result<(), Error> {
        self.device
            .borrow()
            .make_context_current(&self.context.borrow())
    }

    fn gleam_gl_api(&self) -> Rc<dyn Gl> {
        self.gleam_gl.clone()
    }

    fn glow_gl_api(&self) -> Arc<glow::Context> {
        self.glow_gl.clone()
    }

    fn create_texture(
        &self,
        surface: Surface,
    ) -> Option<(SurfaceTexture, u32, UntypedSize2D<i32>)> {
        let device = &self.device.borrow();
        let context = &mut self.context.borrow_mut();
        let SurfaceInfo { size, .. } = device.surface_info(&surface);
        let texture = device.create_surface_texture(context, surface).ok()?;
        let id = device
            .surface_texture_object(&texture)
            .map_or(0, |t| t.0.get());
        Some((texture, id, size))
    }

    fn destroy_texture(&self, texture: SurfaceTexture) -> Option<Surface> {
        let device = &self.device.borrow();
        let context = &mut self.context.borrow_mut();
        device
            .destroy_surface_texture(context, texture)
            .map_err(|(e, _)| e)
            .ok()
    }

    fn connection(&self) -> Option<Connection> {
        Some(self.device.borrow().connection())
    }

    fn adapter(&self) -> Option<surfman::Adapter> {
        Some(self.device.borrow().adapter())
    }
}
