//! Browser entry point. The player supplies their own ROM (and optionally a
//! BIOS dump) through the file picker; both are validated and kept in memory.
//! No game data is compiled into this binary.

#[cfg(target_arch = "wasm32")]
mod web {
    use std::cell::{Cell, RefCell};

    use emerald_common::{
        fit_viewport, keyinput, validate_bios, validate_emerald_rom, AspectMode, EMERALD_SHA256,
    };
    use emerald_gpu::Renderer;
    use gba_core::machine::Machine;
    use wasm_bindgen::prelude::*;
    use wasm_bindgen_futures::spawn_local;
    use web_sys::HtmlCanvasElement;

    thread_local! {
        static ROM: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
        static BIOS: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
        static GAME: RefCell<Option<Game>> = const { RefCell::new(None) };
        static ASPECT: RefCell<AspectMode> = const { RefCell::new(AspectMode::SixteenNine) };
        static INTEGER: Cell<bool> = const { Cell::new(false) };
        static KEYS: Cell<u16> = const { Cell::new(0) };
        static STATUS: RefCell<String> = const { RefCell::new(String::new()) };
        static AUDIO: RefCell<AudioState> = const { RefCell::new(AudioState::new()) };
        static AUDIO_CALLS: Cell<u32> = const { Cell::new(0) };
        static AUDIO_SAMPLES: Cell<u32> = const { Cell::new(0) };
        static AUDIO_PEAK: Cell<i16> = const { Cell::new(0) };
    }

    /// Diagnostic: [calls, pcm_samples_seen, peak_pcm].
    #[wasm_bindgen]
    pub fn audio_debug() -> Vec<u32> {
        vec![
            AUDIO_CALLS.with(|c| c.get()),
            AUDIO_SAMPLES.with(|c| c.get()),
            AUDIO_PEAK.with(|c| c.get() as u32),
        ]
    }

    /// The core generates interleaved stereo i16 at 65,536 Hz. Keep the tail
    /// of that stream and linearly resample it to the browser's audio rate.
    const AUDIO_RATE: f64 = 65_536.0;

    struct AudioState {
        frames: Vec<i16>,
        pos: f64,
    }

    impl AudioState {
        const fn new() -> Self {
            Self { frames: Vec::new(), pos: 0.0 }
        }

        fn append(&mut self, samples: &[i16]) {
            self.frames.extend_from_slice(samples);
        }

        fn render(&mut self, out: &mut [f32], out_rate: u32) {
            let total = self.frames.len() / 2;
            let ratio = AUDIO_RATE / out_rate.max(1) as f64;
            let wanted = out.len() / 2;
            let mut written = 0;
            while written < wanted {
                let index = self.pos as usize;
                let frac = self.pos - index as f64;
                if index + 1 >= total {
                    break; // underrun: silence the rest of this buffer
                }
                let l = lerp(self.frames[2 * index], self.frames[2 * (index + 1)], frac);
                let r = lerp(self.frames[2 * index + 1], self.frames[2 * (index + 1) + 1], frac);
                out[2 * written] = l;
                out[2 * written + 1] = r;
                written += 1;
                self.pos += ratio;
            }
            for sample in out[written * 2..].iter_mut() {
                *sample = 0.0;
            }
            // Keep one frame behind the cursor so interpolation can continue.
            let consumed = (self.pos as usize).saturating_sub(1);
            if consumed > 0 {
                self.frames.drain(0..(consumed * 2).min(self.frames.len()));
                self.pos -= consumed as f64;
            }
        }
    }

    #[inline]
    fn lerp(a: i16, b: i16, t: f64) -> f32 {
        (a as f64 + (b as f64 - a as f64) * t) as f32 / 32768.0
    }

    /// Pull this frame's generated audio into `out` as interleaved stereo
    /// floats at `out_rate` Hz. Called by the Web Audio callback.
    #[wasm_bindgen]
    pub fn audio_samples(out: &mut [f32], out_rate: u32) {
        AUDIO_CALLS.with(|c| c.set(c.get() + 1));
        let pcm = GAME.with(|slot| {
            let mut borrow = slot.borrow_mut();
            match borrow.as_mut() {
                Some(game) => std::mem::take(&mut game.machine.bus.audio_buf),
                None => Vec::new(),
            }
        });
        AUDIO_SAMPLES.with(|c| c.set(c.get() + pcm.len() as u32));
        for &s in &pcm {
            let a = s.abs();
            if a > AUDIO_PEAK.with(|c| c.get()).abs() {
                AUDIO_PEAK.with(|c| c.set(a));
            }
        }
        AUDIO.with(|slot| {
            let mut state = slot.borrow_mut();
            state.append(&pcm);
            state.render(out, out_rate);
        });
    }

    struct Game {
        machine: Machine,
        renderer: Renderer,
        surface: wgpu::Surface<'static>,
        device: wgpu::Device,
        queue: wgpu::Queue,
        config: wgpu::SurfaceConfiguration,
        canvas: HtmlCanvasElement,
    }

    /// Human-readable boot/status message for the page.
    #[wasm_bindgen]
    pub fn status() -> String {
        STATUS.with(|s| s.borrow().clone())
    }

    fn set_status(message: &str) {
        STATUS.with(|s| *s.borrow_mut() = message.to_string());
    }

    /// Hand the port the ROM the player owns. Returns its identity on success.
    #[wasm_bindgen]
    pub fn load_rom(data: &[u8]) -> Result<String, JsValue> {
        let info = validate_emerald_rom(data)
            .map_err(|e| JsValue::from_str(&format!("ROM check failed: {e}")))?;
        ROM.with(|slot| *slot.borrow_mut() = Some(data.to_vec()));
        Ok(format!(
            "{} [{}] sha256={}",
            info.title, info.game_code, info.sha256
        ))
    }

    /// Optional real BIOS dump. Without one the emulator uses its BIOS HLE.
    #[wasm_bindgen]
    pub fn load_bios(data: &[u8]) -> Result<(), JsValue> {
        validate_bios(data).map_err(|e| JsValue::from_str(&format!("BIOS check failed: {e}")))?;
        BIOS.with(|slot| *slot.borrow_mut() = Some(data.to_vec()));
        Ok(())
    }

    #[wasm_bindgen]
    pub fn set_aspect(name: &str) -> Result<(), JsValue> {
        let mode = AspectMode::from_str(name)
            .ok_or_else(|| JsValue::from_str(&format!("unknown aspect ratio: {name}")))?;
        ASPECT.with(|slot| *slot.borrow_mut() = mode);
        Ok(())
    }

    #[wasm_bindgen]
    pub fn set_integer_scale(value: bool) {
        INTEGER.with(|slot| slot.set(value));
    }

    #[wasm_bindgen]
    pub fn key_down(name: &str) {
        if let Some(bit) = emerald_common::keys::bit(name) {
            KEYS.with(|slot| slot.set(slot.get() | bit));
        }
    }

    #[wasm_bindgen]
    pub fn key_up(name: &str) {
        if let Some(bit) = emerald_common::keys::bit(name) {
            KEYS.with(|slot| slot.set(slot.get() & !bit));
        }
    }

    /// Fingerprint of the game the player must supply.
    #[wasm_bindgen]
    pub fn required_sha256() -> String {
        EMERALD_SHA256.to_string()
    }

    /// Boot the emulator. GPU setup is async, so `step_frame` returns false
    /// until it is ready; JS drives frames with requestAnimationFrame.
    #[wasm_bindgen]
    pub fn start(canvas: HtmlCanvasElement, aspect: &str, integer_scale: bool) -> Result<(), JsValue> {
        set_aspect(aspect)?;
        INTEGER.with(|slot| slot.set(integer_scale));

        let rom = ROM.with(|slot| slot.borrow().clone())
            .ok_or_else(|| JsValue::from_str("load the Emerald ROM before starting"))?;
        let bios = BIOS.with(|slot| slot.borrow().clone());
        // Re-check here so the page UI cannot bypass validation.
        validate_emerald_rom(&rom)
            .map_err(|e| JsValue::from_str(&format!("ROM check failed: {e}")))?;
        let machine = match bios {
            Some(b) => Machine::new_with_bios(rom, &b),
            None => Machine::new(rom),
        };

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
            .map_err(|e| JsValue::from_str(&format!("could not create a canvas surface: {e}")))?;

        spawn_local(async move {
            let adapter = match instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: Some(&surface),
                    force_fallback_adapter: false,
                    apply_limit_buckets: false,
                })
                .await
            {
                Ok(a) => a,
                Err(e) => {
                    set_status(&format!("No WebGPU adapter is available in this browser: {e}"));
                    return;
                }
            };
            let w = canvas.width().max(1);
            let h = canvas.height().max(1);
            let Some(config) = surface.get_default_config(&adapter, w, h) else {
                set_status("This GPU cannot present to the canvas.");
                return;
            };
            let format = config.format;
            let (device, queue) = match adapter.request_device(&wgpu::DeviceDescriptor::default()).await {
                Ok(pair) => pair,
                Err(e) => {
                    set_status(&format!("No WebGPU device: {e}"));
                    return;
                }
            };
            surface.configure(&device, &config);
            let renderer = Renderer::new(device.clone(), queue.clone(), format);
            GAME.with(|slot| {
                *slot.borrow_mut() = Some(Game {
                    machine,
                    renderer,
                    surface,
                    device,
                    queue,
                    config,
                    canvas,
                });
            });
            set_status("GPU ready - running.");
        });
        set_status("Starting GPU...");
        Ok(())
    }

    /// Run one emulator frame and present it. Returns false while booting.
    #[wasm_bindgen]
    pub fn step_frame() -> bool {
        GAME.with(|slot| {
            let mut borrow = slot.borrow_mut();
            let Some(game) = borrow.as_mut() else { return false };
            let w = game.canvas.width().max(1);
            let h = game.canvas.height().max(1);
            if game.config.width != w || game.config.height != h {
                game.config.width = w;
                game.config.height = h;
                game.surface.configure(&game.device, &game.config);
            }

            game.machine.bus.keys = keyinput(KEYS.with(|k| k.get()));
            game.machine.run_frame(5_000_000);
            let viewport =
                fit_viewport(w, h, ASPECT.with(|a| *a.borrow()), INTEGER.with(|i| i.get()));

            let texture = match game.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(t)
                | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
                wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                    return true
                }
                wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                    game.surface.configure(&game.device, &game.config);
                    return true;
                }
                wgpu::CurrentSurfaceTexture::Validation => {
                    set_status("GPU validation error while acquiring a frame.");
                    return true;
                }
            };
            let view = texture.texture.create_view(&Default::default());
            game.renderer
                .render(&view, &game.machine.bus.framebuffer, viewport, (w, h));
            game.queue.present(texture);
            true
        })
    }
}

// Host builds only need the crate to typecheck; the real implementation is
// wasm-only and gated above.
#[cfg(not(target_arch = "wasm32"))]
mod web {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    pub fn status() -> String {
        "web-only build".to_string()
    }
    #[wasm_bindgen]
    pub fn load_rom(_data: &[u8]) -> Result<String, JsValue> {
        Err(JsValue::from_str("compile for wasm32 to use the web port"))
    }
    #[wasm_bindgen]
    pub fn load_bios(_data: &[u8]) -> Result<(), JsValue> {
        Err(JsValue::from_str("compile for wasm32 to use the web port"))
    }
    #[wasm_bindgen]
    pub fn set_aspect(_name: &str) -> Result<(), JsValue> {
        Err(JsValue::from_str("compile for wasm32 to use the web port"))
    }
    #[wasm_bindgen]
    pub fn set_integer_scale(_value: bool) {}
    #[wasm_bindgen]
    pub fn key_down(_name: &str) {}
    #[wasm_bindgen]
    pub fn key_up(_name: &str) {}
    #[wasm_bindgen]
    pub fn required_sha256() -> String {
        emerald_common::EMERALD_SHA256.to_string()
    }
    #[wasm_bindgen]
    pub fn step_frame() -> bool {
        false
    }
    #[wasm_bindgen]
    pub fn audio_samples(_out: &mut [f32], _out_rate: u32) {}
    #[wasm_bindgen]
    pub fn audio_debug() -> Vec<u32> {
        Vec::new()
    }
    #[wasm_bindgen]
    pub fn start(
        _canvas: web_sys::HtmlCanvasElement,
        _aspect: &str,
        _integer_scale: bool,
    ) -> Result<(), JsValue> {
        Err(JsValue::from_str("compile for wasm32 to use the web port"))
    }
}

pub use web::*;
