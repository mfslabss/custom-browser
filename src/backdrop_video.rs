//! A looping, muted video as the app background (Wallpaper Engine video wallpapers).
//! Only built with the `media` feature, so the normal build stays light.
//!
//! GStreamer decodes the file and shrinks it to the chosen resolution at a low frame rate
//! (the Resolution setting, [`FPS`]), and the newest frame is handed to egui as a texture. Nothing runs
//! unless a video wallpaper is chosen, and dropping the [`Player`] stops everything.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;

/// Frames per second shown. Every frame redraws the window, so low is light.
const FPS: i32 = 24;

struct Frame {
    size: [usize; 2],
    rgba: Vec<u8>,
}

pub struct Player {
    pipeline: gst::Element,
    frame: Arc<Mutex<Option<Frame>>>,
    stop: Arc<AtomicBool>,
    texture: Option<egui::TextureHandle>,
}

impl Player {
    /// Start playing `file`, muted and looping. `wake` is called for each new frame.
    pub fn start(
        file: &Path,
        blur: f32,
        max_size: u32,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, String> {
        gst::init().map_err(|e| format!("GStreamer did not start: {e}"))?;
        let uri = url::Url::from_file_path(file)
            .map_err(|()| format!("{} is not a usable file path", file.display()))?;
        let top = if max_size == 0 {
            crate::backdrop::VIDEO_ORIGINAL
        } else {
            max_size
        };
        let width = ((top as f32) / (1.0 + blur / 2.0)).max(160.0) as i32;
        let sink_bin = gst::parse::bin_from_description(
            &format!(
                "videoconvert ! videoscale ! videorate ! \
                 video/x-raw,format=RGBA,width={width},framerate={FPS}/1 ! \
                 appsink name=sink max-buffers=1 drop=true"
            ),
            true,
        )
        .map_err(|e| format!("cannot build the video pipeline: {e}"))?;
        let sink = sink_bin
            .by_name("sink")
            .and_then(|e| e.downcast::<gst_app::AppSink>().ok())
            .ok_or("the video pipeline has no sink")?;
        let pipeline = gst::ElementFactory::make("playbin")
            .property("uri", uri.as_str())
            .property("video-sink", &sink_bin)
            .property("mute", true)
            .build()
            .map_err(|e| format!("GStreamer's playbin is missing: {e}"))?;
        // Video only: no audio is decoded at all.
        pipeline.set_property_from_str("flags", "video");

        let frame = Arc::new(Mutex::new(None));
        let slot = frame.clone();
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    let (Some(buffer), Some(caps)) = (sample.buffer(), sample.caps()) else {
                        return Ok(gst::FlowSuccess::Ok);
                    };
                    let info = gstreamer_video::VideoInfo::from_caps(caps)
                        .map_err(|_| gst::FlowError::Error)?;
                    let map = buffer.map_readable().map_err(|_| gst::FlowError::Error)?;
                    let (w, h) = (info.width() as usize, info.height() as usize);
                    let stride = info.stride()[0] as usize;
                    let mut rgba = Vec::with_capacity(w * h * 4);
                    for row in map.as_slice().chunks(stride).take(h) {
                        rgba.extend_from_slice(&row[..(w * 4).min(row.len())]);
                    }
                    if rgba.len() == w * h * 4 {
                        *slot.lock().unwrap_or_else(|e| e.into_inner()) =
                            Some(Frame { size: [w, h], rgba });
                        wake();
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );

        // Looping: when the video ends, jump back to the start. A short-lived thread
        // watches for that; it ends when the player is dropped.
        let stop = Arc::new(AtomicBool::new(false));
        let bus = pipeline.bus().ok_or("the video pipeline has no bus")?;
        let (flag, element) = (stop.clone(), pipeline.clone());
        std::thread::Builder::new()
            .name("backdrop-video".to_owned())
            .spawn(move || {
                while !flag.load(Ordering::Relaxed) {
                    let Some(msg) = bus.timed_pop_filtered(
                        gst::ClockTime::from_mseconds(500),
                        &[gst::MessageType::Eos, gst::MessageType::Error],
                    ) else {
                        continue;
                    };
                    match msg.view() {
                        gst::MessageView::Eos(_) => {
                            let _ = element.seek_simple(
                                gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT,
                                gst::ClockTime::ZERO,
                            );
                        }
                        gst::MessageView::Error(e) => {
                            eprintln!("backdrop video: {}", e.error());
                            break;
                        }
                        _ => {}
                    }
                }
            })
            .map_err(|e| format!("cannot start the video thread: {e}"))?;

        pipeline
            .set_state(gst::State::Playing)
            .map_err(|e| format!("the video would not start: {e}"))?;
        Ok(Self {
            pipeline,
            frame,
            stop,
            texture: None,
        })
    }

    /// Pause (window hidden or minimised) or resume. A paused pipeline decodes nothing and
    /// sends no frames, so the window is not redrawn.
    pub fn set_paused(&self, paused: bool) {
        let state = if paused {
            gst::State::Paused
        } else {
            gst::State::Playing
        };
        let _ = self.pipeline.set_state(state);
    }

    /// A frame has arrived that has not been drawn yet.
    pub fn has_new_frame(&self) -> bool {
        self.frame.lock().is_ok_and(|f| f.is_some())
    }

    /// The newest frame as a texture, or none while the first frame is still coming.
    pub fn texture(&mut self, ctx: &egui::Context) -> Option<&egui::TextureHandle> {
        let new = self.frame.lock().ok().and_then(|mut f| f.take());
        if let Some(frame) = new {
            let image = egui::ColorImage::from_rgba_unmultiplied(frame.size, &frame.rgba);
            match &mut self.texture {
                Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
                None => {
                    self.texture = Some(ctx.load_texture(
                        "backdrop-video",
                        image,
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }
        }
        self.texture.as_ref()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}
