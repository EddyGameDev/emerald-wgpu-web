import init, * as core from './pkg/emerald_wasm.js';

const canvas = document.getElementById('screen');
const statusEl = document.getElementById('status');
const romInput = document.getElementById('rom');
const biosInput = document.getElementById('bios');
const aspectEl = document.getElementById('aspect');
const integerEl = document.getElementById('integer');
const soundEl = document.getElementById('sound');
const startBtn = document.getElementById('start');
const fullscreenBtn = document.getElementById('fullscreen');
const shaEl = document.getElementById('sha');
const onscreenEl = document.getElementById('onscreen');
const touchRoot = document.getElementById('touch-controls');

let romLoaded = false;

function status(message) {
  statusEl.textContent = message;
}

function resizeCanvas() {
  const rect = canvas.getBoundingClientRect();
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  canvas.width = Math.max(1, Math.round(rect.width * dpr));
  canvas.height = Math.max(1, Math.round(rect.height * dpr));
}

async function main() {
  await init();
  window.__emerald = core; // handy for debugging from the console
  shaEl.textContent = core.required_sha256();
  status('WebAssembly ready. Choose your Emerald ROM to begin.');
}
main().catch((e) => status('Failed to load: ' + e));

// Onscreen gamepad: one entry per active pointer so multi-touch works
// (e.g. holding B while pressing the D-pad).
const activePointers = new Map();

function showOnscreen(visible) {
  touchRoot.classList.toggle('visible', visible);
  onscreenEl.checked = visible;
}

function bindOnscreenControls() {
  for (const button of touchRoot.querySelectorAll('[data-key]')) {
    const key = button.dataset.key;
    button.addEventListener('pointerdown', (event) => {
      event.preventDefault();
      activePointers.set(event.pointerId, key);
      try { button.setPointerCapture(event.pointerId); } catch (_) { /* synthetic events */ }
      button.classList.add('pressed');
      core.key_down(key);
      // Mobile browsers suspend audio until a gesture; recover here too.
      if (audioCtx && audioCtx.state === 'suspended') audioCtx.resume();
    });
    const release = (event) => {
      if (activePointers.get(event.pointerId) === key) {
        core.key_up(key);
        activePointers.delete(event.pointerId);
      }
      button.classList.remove('pressed');
    };
    button.addEventListener('pointerup', release);
    button.addEventListener('pointercancel', release);
    button.addEventListener('lostpointercapture', release);
  }
}
bindOnscreenControls();

// Touch devices get the pad by default; everyone can toggle it manually.
showOnscreen(navigator.maxTouchPoints > 0 || 'ontouchstart' in window);
onscreenEl.addEventListener('change', () => showOnscreen(onscreenEl.checked));

romInput.addEventListener('change', async () => {
  const file = romInput.files[0];
  if (!file) return;
  status('Reading and verifying ROM…');
  try {
    const bytes = new Uint8Array(await file.arrayBuffer());
    const info = core.load_rom(bytes);
    romLoaded = true;
    startBtn.disabled = false;
    status('ROM accepted — ' + info);
  } catch (e) {
    romLoaded = false;
    startBtn.disabled = true;
    status('ROM rejected: ' + e);
  }
});

biosInput.addEventListener('change', async () => {
  const file = biosInput.files[0];
  if (!file) return;
  try {
    const bytes = new Uint8Array(await file.arrayBuffer());
    core.load_bios(bytes);
    status('BIOS accepted (optional real-BIOS boot enabled).');
  } catch (e) {
    status('BIOS rejected: ' + e);
  }
});

aspectEl.addEventListener('change', () => {
  try { core.set_aspect(aspectEl.value); } catch (e) { status(e); }
});
integerEl.addEventListener('change', () => core.set_integer_scale(integerEl.checked));

startBtn.addEventListener('click', async () => {
  if (!romLoaded) return;
  resizeCanvas();
  try {
    core.start(canvas, aspectEl.value, integerEl.checked);
  } catch (e) {
    status('Could not start: ' + e);
    return;
  }
  startBtn.disabled = true;
  romInput.disabled = true;
  requestAnimationFrame(loop);
  // Audio must never hold up rendering if the browser is slow to resume it.
  initAudio().catch((e) => status('Audio unavailable: ' + e));
});

function loop() {
  core.step_frame();
  const s = core.status();
  if (s) status(s);
  requestAnimationFrame(loop);
}

let audioCtx = null;
let audioScratch = null;

async function initAudio() {
  if (audioCtx) { await audioCtx.resume(); return; }
  const Ctx = window.AudioContext || window.webkitAudioContext;
  if (!Ctx) { status('Web Audio unavailable in this browser.'); return; }
  audioCtx = new Ctx();
  await audioCtx.resume();
  const node = audioCtx.createScriptProcessor(4096, 2, 2);
  audioScratch = new Float32Array(4096 * 2);
  node.onaudioprocess = (event) => {
    const left = event.outputBuffer.getChannelData(0);
    const right = event.outputBuffer.getChannelData(1);
    core.audio_samples(audioScratch, audioCtx.sampleRate);
    const mute = !soundEl.checked;
    for (let i = 0; i < left.length; i++) {
      left[i] = mute ? 0 : audioScratch[2 * i];
      right[i] = mute ? 0 : audioScratch[2 * i + 1];
    }
  };
  node.connect(audioCtx.destination);
}

async function toggleFullscreen() {
  try {
    if (document.fullscreenElement === canvas) {
      await document.exitFullscreen();
    } else {
      await canvas.requestFullscreen();
    }
  } catch (e) {
    status('Fullscreen unavailable: ' + e);
  }
}

fullscreenBtn.addEventListener('click', toggleFullscreen);
document.addEventListener('fullscreenchange', () => {
  resizeCanvas();
  canvas.focus();
  status(document.fullscreenElement === canvas
    ? 'Fullscreen on — press F or Esc to exit.'
    : 'Fullscreen off.');
});

const keyMap = {
  ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down',
  KeyZ: 'a', KeyX: 'b', Enter: 'start', ShiftLeft: 'select', ShiftRight: 'select',
  KeyQ: 'l', KeyE: 'r',
};
window.addEventListener('keydown', (e) => {
  if (e.code === 'KeyF') { toggleFullscreen(); e.preventDefault(); return; }
  const name = keyMap[e.code];
  if (name) { core.key_down(name); e.preventDefault(); }
});
window.addEventListener('keyup', (e) => {
  const name = keyMap[e.code];
  if (name) { core.key_up(name); e.preventDefault(); }
});
window.addEventListener('resize', resizeCanvas);
resizeCanvas();

if ('serviceWorker' in navigator) {
  window.addEventListener('load', () => {
    navigator.serviceWorker.register('./sw.js').catch(() => {});
  });
}
