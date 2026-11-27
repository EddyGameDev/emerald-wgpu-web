//! Proves the engine actually executes the player's Emerald ROM and produces
//! rendered pixels. Skips when EMERALD_ROM is not set (CI without game data).

use emerald_common::{keyinput, keys, validate_emerald_rom};
use gba_core::machine::Machine;

#[test]
fn boots_emerald_and_renders_frames() {
    let Ok(path) = std::env::var("EMERALD_ROM") else {
        eprintln!("EMERALD_ROM not set - skipping boot test");
        return;
    };
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("ROM not readable - skipping boot test");
        return;
    };
    validate_emerald_rom(&bytes).expect("genuine ROM must pass validation");

    let mut machine = Machine::new(bytes);
    for _ in 0..30 {
        machine.run_frame(5_000_000);
    }

    let pcm = machine.bus.audio_buf.len();
    assert!(pcm > 0, "expected generated stereo PCM samples, got {pcm}");
    let audible = machine.bus.audio_buf.iter().filter(|&&s| s != 0).count();

    let frame = &machine.bus.framebuffer;
    assert_eq!(frame.len(), 240 * 160);
    let nonblack = frame.iter().filter(|&&px| px & 0x7FFF != 0).count();
    assert!(
        nonblack > 100,
        "the game did not render a meaningful frame (nonblack={nonblack})"
    );

    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &px in frame {
        hash ^= px as u64;
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    println!(
        "Emerald booted: 30 frames, nonblack={nonblack}, pcm_i16={pcm}, audible_i16={audible}, frame_hash={hash:016x}"
    );

    // Tap A to dismiss the RTC notice and advance into the title/game, then
    // check that the APU eventually produces non-silent PCM.
    let mut audible_total = 0usize;
    for frame in 0..300 {
        machine.bus.keys = if frame < 12 { keyinput(keys::A) } else { 0x3FF };
        machine.run_frame(5_000_000);
        audible_total += machine.bus.audio_buf.iter().filter(|&&s| s != 0).count();
        machine.bus.audio_buf.clear();
    }
    println!("After 300 more frames: audible_i16={audible_total}");
    assert!(audible_total > 0, "APU produced no audible samples during gameplay");
}
