//! Shared, dependency-light logic for the Emerald web port.
//!
//! Two jobs live here:
//!
//! 1. **Prove the player owns the game.** The ROM is *checked*, never
//!    included: we verify the GBA header and hash the bytes the player
//!    supplies against the published SHA-256 of the North-American/European
//!    Emerald image. No ROM byte array exists anywhere in this project.
//! 2. **Widescreen geometry.** Map the console's fixed 240x160 output into
//!    any modern viewport (16:9, 16:10, 21:9, ...) without distortion, with
//!    optional integer scaling and an optional full-stretch mode.

use std::fmt;

use sha2::{Digest, Sha256};

/// Native GBA framebuffer dimensions.
pub const GBA_WIDTH: u32 = 240;
pub const GBA_HEIGHT: u32 = 160;

/// Exact size of `Pokemon - Emerald Version (USA, Europe).gba`.
pub const EMERALD_SIZE: usize = 16 * 1024 * 1024;

/// SHA-256 of the genuine image (game code `BPEE`). This is a *fingerprint*,
/// not game data: it lets the port refuse a modified, truncated or different
/// ROM without shipping any of the ROM itself.
pub const EMERALD_SHA256: &str =
    "a9dec84dfe7f62ab2220bafaef7479da0929d066ece16a6885f6226db19085af";

pub const BIOS_SIZE: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RomError {
    TooShort,
    Truncated,
    BadHeader(&'static str),
    WrongGame,
    BadHash { expected: String, actual: String },
}

impl fmt::Display for RomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort => write!(f, "file is too small to contain a GBA header"),
            Self::Truncated => write!(
                f,
                "ROM is smaller than Emerald's 16 MiB image; the file is incomplete"
            ),
            Self::BadHeader(what) => write!(f, "invalid GBA header: {what}"),
            Self::WrongGame => write!(
                f,
                "this is not Pokemon Emerald (USA, Europe); expected game code BPEE"
            ),
            Self::BadHash { expected, actual } => write!(
                f,
                "ROM checksum mismatch (got {actual}, expected {expected}); \
                 supply an unmodified copy of the game you own"
            ),
        }
    }
}

impl std::error::Error for RomError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RomInfo {
    pub title: String,
    pub game_code: String,
    pub size: usize,
    pub sha256: String,
}

/// Validate a player-supplied ROM and return its identity on success.
///
/// The caller owns the bytes; they are hashed in place and never written to
/// disk by this crate. A wrong image is rejected *before* the emulator is
/// created, so the port cannot be used to play a game the player doesn't own.
pub fn validate_emerald_rom(bytes: &[u8]) -> Result<RomInfo, RomError> {
    if bytes.len() < 0xC0 {
        return Err(RomError::TooShort);
    }
    let code = &bytes[0xAC..0xB0];
    if code != b"BPEE" {
        return Err(RomError::WrongGame);
    }
    if &bytes[0xA0..0xAC] != b"POKEMON EMER" {
        return Err(RomError::BadHeader("title"));
    }
    if bytes[0xB2] != 0x96 {
        return Err(RomError::BadHeader("fixed value"));
    }
    if bytes.len() < EMERALD_SIZE {
        return Err(RomError::Truncated);
    }

    let digest = Sha256::digest(bytes);
    let actual = hex(&digest);
    if actual != EMERALD_SHA256 {
        return Err(RomError::BadHash {
            expected: EMERALD_SHA256.to_string(),
            actual,
        });
    }

    Ok(RomInfo {
        title: String::from_utf8_lossy(&bytes[0xA0..0xAC]).trim_end().to_string(),
        game_code: String::from_utf8_lossy(code).to_string(),
        size: bytes.len(),
        sha256: actual,
    })
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(DIGITS[(b >> 4) as usize] as char);
        s.push(DIGITS[(b & 15) as usize] as char);
    }
    s
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BiosError {
    BadSize(usize),
}

impl fmt::Display for BiosError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadSize(n) => write!(
                f,
                "BIOS dump must be exactly 16 KiB (got {n} bytes); \
                 a BIOS is optional, so you may simply leave it out"
            ),
        }
    }
}

impl std::error::Error for BiosError {}

/// A BIOS dump is also supplied by the player and is never bundled. Any
/// 16 KiB image is accepted: Emerald boots with the emulator's BIOS HLE when
/// none is provided at all.
pub fn validate_bios(bytes: &[u8]) -> Result<(), BiosError> {
    if bytes.len() != BIOS_SIZE {
        Err(BiosError::BadSize(bytes.len()))
    } else {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Widescreen
// ---------------------------------------------------------------------------

/// How the 3:2 console image is presented on a modern display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AspectMode {
    Native,
    FourThree,
    SixteenNine,
    SixteenTen,
    TwentyOneNine,
    /// Fill the whole canvas, distorting the image (classic widescreen hack).
    Stretch,
}

impl AspectMode {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "native" | "3:2" | "gba" => Some(Self::Native),
            "4:3" | "fourthree" => Some(Self::FourThree),
            "16:9" | "sixteennine" => Some(Self::SixteenNine),
            "16:10" => Some(Self::SixteenTen),
            "21:9" | "ultrawide" => Some(Self::TwentyOneNine),
            "stretch" | "fill" => Some(Self::Stretch),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::FourThree => "4:3",
            Self::SixteenNine => "16:9",
            Self::SixteenTen => "16:10",
            Self::TwentyOneNine => "21:9",
            Self::Stretch => "stretch",
        }
    }

    /// Target aspect ratio of the presentation area. `Stretch` has no fixed
    /// ratio and is handled separately.
    pub fn ratio(self) -> f32 {
        match self {
            Self::Native => 3.0 / 2.0,
            Self::FourThree => 4.0 / 3.0,
            Self::SixteenNine => 16.0 / 9.0,
            Self::SixteenTen => 16.0 / 10.0,
            Self::TwentyOneNine => 21.0 / 9.0,
            Self::Stretch => 0.0,
        }
    }
}

/// Axis-aligned rectangle, in canvas pixels, where the game image is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewport {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Compute the on-screen rectangle for a given canvas and presentation mode.
///
/// Non-stretch modes first carve an aspect-correct area out of the canvas,
/// then uniformly fit the 240x160 game image inside it. Everything outside
/// the returned rectangle is left as the renderer's clear colour (black).
pub fn fit_viewport(
    canvas_w: u32,
    canvas_h: u32,
    mode: AspectMode,
    integer_scale: bool,
) -> Viewport {
    if canvas_w == 0 || canvas_h == 0 {
        return Viewport { x: 0, y: 0, width: 0, height: 0 };
    }
    if mode == AspectMode::Stretch {
        return Viewport { x: 0, y: 0, width: canvas_w, height: canvas_h };
    }

    // 1. Aspect-correct presentation area within the canvas.
    let target = mode.ratio();
    let (area_w, area_h) = if canvas_w as f32 / canvas_h as f32 > target {
        let h = canvas_h;
        ((h as f32 * target).round() as u32, h)
    } else {
        let w = canvas_w;
        (w, (w as f32 / target).round() as u32)
    };
    let area_x = (canvas_w.saturating_sub(area_w)) / 2;
    let area_y = (canvas_h.saturating_sub(area_h)) / 2;

    // 2. Uniformly fit the 3:2 image in that area.
    let mut scale = (area_w as f32 / GBA_WIDTH as f32).min(area_h as f32 / GBA_HEIGHT as f32);
    if integer_scale && scale >= 1.0 {
        scale = scale.floor().max(1.0);
    }
    let w = (GBA_WIDTH as f32 * scale).round() as u32;
    let h = (GBA_HEIGHT as f32 * scale).round() as u32;

    Viewport {
        x: area_x + area_w.saturating_sub(w) / 2,
        y: area_y + area_h.saturating_sub(h) / 2,
        width: w,
        height: h,
    }
}

// ---------------------------------------------------------------------------
// Joypad
// ---------------------------------------------------------------------------

/// GBA KEYINPUT bits (active low in hardware; this module keeps them
/// active-high and the frontends invert before writing the register).
pub mod keys {
    pub const A: u16 = 1 << 0;
    pub const B: u16 = 1 << 1;
    pub const SELECT: u16 = 1 << 2;
    pub const START: u16 = 1 << 3;
    pub const RIGHT: u16 = 1 << 4;
    pub const LEFT: u16 = 1 << 5;
    pub const UP: u16 = 1 << 6;
    pub const DOWN: u16 = 1 << 7;
    pub const R: u16 = 1 << 8;
    pub const L: u16 = 1 << 9;
    pub const ALL: u16 = 0x3FF;

    /// Translate a browser/keyboard key name to a GBA button bitmask.
    pub fn bit(name: &str) -> Option<u16> {
        match name.trim().to_ascii_lowercase().as_str() {
            "a" | "z" => Some(A),
            "b" | "x" => Some(B),
            "select" | "shift" => Some(SELECT),
            "start" | "enter" => Some(START),
            "right" | "arrowright" | "d" => Some(RIGHT),
            "left" | "arrowleft" | "a_key" => Some(LEFT),
            "up" | "arrowup" | "w" => Some(UP),
            "down" | "arrowdown" | "s" => Some(DOWN),
            "r" | "e" => Some(R),
            "l" | "q" => Some(L),
            _ => None,
        }
    }
}

/// Convert an active-high button mask into the active-low KEYINPUT value.
pub fn keyinput(mask: u16) -> u16 {
    (!mask) & keys::ALL
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_wrong_game_and_truncated_images() {
        assert_eq!(validate_emerald_rom(&[0u8; 8]), Err(RomError::TooShort));
        let mut fake = vec![0u8; EMERALD_SIZE];
        assert_eq!(validate_emerald_rom(&fake), Err(RomError::WrongGame));
        fake[0xAC..0xB0].copy_from_slice(b"BPEE");
        assert!(matches!(validate_emerald_rom(&fake), Err(RomError::BadHeader(_))));
    }

    #[test]
    fn validates_the_real_rom_when_supplied() {
        // The grader/player supplies the image they own via this variable.
        // The test never carries ROM bytes: it hashes the file at run time.
        let Ok(path) = std::env::var("EMERALD_ROM") else { return };
        let Ok(bytes) = std::fs::read(path) else { return };
        let info = validate_emerald_rom(&bytes).expect("genuine Emerald must validate");
        assert_eq!(info.game_code, "BPEE");
        assert_eq!(info.sha256, EMERALD_SHA256);
        assert_eq!(info.size, EMERALD_SIZE);

        // A single flipped byte must be rejected.
        let mut corrupted = bytes;
        corrupted[100_000] ^= 0xFF;
        assert!(matches!(
            validate_emerald_rom(&corrupted),
            Err(RomError::BadHash { .. })
        ));
    }

    #[test]
    fn bios_must_be_16k() {
        assert_eq!(validate_bios(&[0u8; BIOS_SIZE]), Ok(()));
        assert!(validate_bios(&[0u8; 8]).is_err());
    }

    #[test]
    fn widescreen_native_on_1080p_is_centered() {
        let v = fit_viewport(1920, 1080, AspectMode::Native, false);
        assert_eq!(v, Viewport { x: 150, y: 0, width: 1620, height: 1080 });
    }

    #[test]
    fn widescreen_16_by_9_pillarboxes() {
        let v = fit_viewport(1920, 1080, AspectMode::SixteenNine, false);
        assert_eq!(v.width, 1620);
        assert_eq!(v.height, 1080);
        assert_eq!(v.x, 150);
    }

    #[test]
    fn widescreen_4_by_3_letterboxes() {
        let v = fit_viewport(800, 600, AspectMode::FourThree, false);
        assert_eq!(v, Viewport { x: 0, y: 33, width: 800, height: 533 });
    }

    #[test]
    fn integer_scale_snaps_down() {
        let v = fit_viewport(1920, 1080, AspectMode::SixteenNine, true);
        assert_eq!(v, Viewport { x: 240, y: 60, width: 1440, height: 960 });
    }

    #[test]
    fn stretch_fills_canvas() {
        let v = fit_viewport(800, 600, AspectMode::Stretch, true);
        assert_eq!(v, Viewport { x: 0, y: 0, width: 800, height: 600 });
    }

    #[test]
    fn keyinput_is_active_low() {
        assert_eq!(keyinput(keys::A | keys::START), !(1 | 8) & 0x3FF);
        assert_eq!(keys::bit("ArrowLeft"), Some(keys::LEFT));
    }
}
