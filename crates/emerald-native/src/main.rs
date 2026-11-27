//! Native counterpart of the web port: a winit window with a WGPU surface.
//! Requires the player's own Emerald ROM; nothing is bundled.

use emerald_common::{fit_viewport, keyinput, keys, validate_bios, validate_emerald_rom, AspectMode};
use emerald_gpu::Renderer;
use gba_core::machine::Machine;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::dpi::LogicalSize;
use winit::event::{ElementState, Event, KeyEvent, WindowEvent};
use winit::event_loop::{ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::Window;

struct Args {
    rom: String,
    bios: Option<String>,
    aspect: AspectMode,
    integer_scale: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let mut rom = None;
    let mut bios = None;
    let mut aspect = AspectMode::SixteenNine;
    let mut integer_scale = false;
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--bios" => bios = Some(it.next().ok_or("--bios needs a path")?),
            "--aspect" => {
                let value = it.next().ok_or("--aspect needs a value")?;
                aspect = AspectMode::from_str(&value)
                    .ok_or_else(|| format!("unknown aspect ratio: {value}"))?;
            }
            "--integer-scale" => integer_scale = true,
            "--help" | "-h" => {
                return Err(
                    "usage: emerald-native <rom.gba> [--bios bios.bin] \
                     [--aspect native|4:3|16:9|16:10|21:9|stretch] [--integer-scale]"
                        .to_string(),
                )
            }
            other if rom.is_none() => rom = Some(other.to_string()),
            other => return Err(format!("unexpected argument: {other}")),
        }
    }
    Ok(Args {
        rom: rom.ok_or("you must supply an Emerald ROM (the game you own)")?,
        bios,
        aspect,
        integer_scale,
    })
}

fn key_name(key: &Key) -> Option<&'static str> {
    match key {
        Key::Named(NamedKey::ArrowLeft) => Some("left"),
        Key::Named(NamedKey::ArrowRight) => Some("right"),
        Key::Named(NamedKey::ArrowUp) => Some("up"),
        Key::Named(NamedKey::ArrowDown) => Some("down"),
        Key::Named(NamedKey::Enter) => Some("start"),
        Key::Named(NamedKey::Shift) => Some("select"),
        Key::Character(c) => match c.as_str() {
            "z" | "Z" => Some("a"),
            "x" | "X" => Some("b"),
            "q" | "Q" => Some("l"),
            "e" | "E" => Some("r"),
            _ => None,
        },
        _ => None,
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse_args()?;

    // The game is checked, never embedded. A wrong or missing image is a
    // hard error: the port cannot run without a legitimate ROM.
    let rom_bytes = std::fs::read(&args.rom)?;
    let info = validate_emerald_rom(&rom_bytes)
        .map_err(|e| format!("ROM check failed: {e}"))?;
    println!("ROM accepted: {} [{}] {}", info.title, info.game_code, info.sha256);

    let bios_bytes = match &args.bios {
        Some(path) => {
            let bytes = std::fs::read(path)?;
            validate_bios(&bytes).map_err(|e| format!("BIOS check failed: {e}"))?;
            Some(bytes)
        }
        None => {
            println!("No BIOS supplied - using the emulator's BIOS HLE.");
            None
        }
    };

    let machine = match bios_bytes {
        Some(bios) => Machine::new_with_bios(rom_bytes, &bios),
        None => Machine::new(rom_bytes),
    };

    let event_loop = EventLoop::new()?;
    let window = event_loop.create_window(
        Window::default_attributes()
            .with_title("Pokemon Emerald - Rust WGPU widescreen port")
            .with_inner_size(LogicalSize::new(1280u32, 720u32)),
    )?;

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    // Raw handles are owned values, so the surface does not borrow `window`
    // and both can live in the event-loop closure together.
    let surface = unsafe {
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(window.display_handle()?.as_raw()),
            raw_window_handle: window.window_handle()?.as_raw(),
        })
    }
    .map_err(|e| format!("could not create a GPU surface: {e}"))?;
    let adapter = futures_lite::future::block_on(instance.request_adapter(
        &wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        },
    ))
    .map_err(|e| format!("no compatible WebGPU adapter found: {e}"))?;
    let size = window.inner_size();
    let mut config = surface
        .get_default_config(&adapter, size.width.max(1), size.height.max(1))
        .ok_or("this GPU cannot present to the window")?;
    let format = config.format;
    let (device, queue) = futures_lite::future::block_on(
        adapter.request_device(&wgpu::DeviceDescriptor::default()),
    )?;
    surface.configure(&device, &config);

    let mut renderer = Renderer::new(device.clone(), queue.clone(), format);
    let mut machine = machine;
    let mut pressed: u16 = 0;

    event_loop.run(move |event, elwt| {
        elwt.set_control_flow(ControlFlow::Poll);
        match event {
            Event::WindowEvent { event, .. } => match event {
                WindowEvent::CloseRequested => elwt.exit(),
                WindowEvent::Resized(size) => {
                    config.width = size.width.max(1);
                    config.height = size.height.max(1);
                    surface.configure(&device, &config);
                    window.request_redraw();
                }
                WindowEvent::KeyboardInput {
                    event: KeyEvent { logical_key, state, .. },
                    ..
                } => {
                    if let Some(name) = key_name(&logical_key) {
                        if let Some(bit) = keys::bit(name) {
                            match state {
                                ElementState::Pressed => pressed |= bit,
                                ElementState::Released => pressed &= !bit,
                            }
                        }
                    }
                }
                WindowEvent::RedrawRequested => {
                    machine.bus.keys = keyinput(pressed);
                    machine.run_frame(5_000_000);
                    let (w, h) = (config.width, config.height);
                    let viewport = fit_viewport(w, h, args.aspect, args.integer_scale);
                    let texture = match surface.get_current_texture() {
                        wgpu::CurrentSurfaceTexture::Success(t)
                        | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
                        wgpu::CurrentSurfaceTexture::Timeout
                        | wgpu::CurrentSurfaceTexture::Occluded => return,
                        wgpu::CurrentSurfaceTexture::Outdated
                        | wgpu::CurrentSurfaceTexture::Lost => {
                            surface.configure(&device, &config);
                            return;
                        }
                        wgpu::CurrentSurfaceTexture::Validation => {
                            eprintln!("GPU validation error acquiring a frame");
                            return;
                        }
                    };
                    let view = texture.texture.create_view(&Default::default());
                    renderer.render(&view, &machine.bus.framebuffer, viewport, (w, h));
                    queue.present(texture);
                }
                _ => {}
            },
            Event::AboutToWait => window.request_redraw(),
            _ => {}
        }
    })?;
    Ok(())
}
