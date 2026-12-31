// The dithered clock behind the landing headline. One turn takes a minute, and
// the bright end is at the current second. Drawn small and scaled up without
// smoothing, so a frame costs one pass over a few tens of thousands of pixels.

const canvas = document.querySelector("[data-field]");
const context = canvas?.getContext("2d");

// 8 by 8 ordered dither, as thresholds from 0 to 1.
const BAYER = [0, 32, 8, 40, 2, 34, 10, 42, 48, 16, 56, 24, 50, 18, 58, 26, 12, 44, 4, 36, 14, 46, 6, 38, 60, 28, 52, 20, 62, 30, 54, 22, 3, 35, 11, 43, 1, 33, 9, 41, 51, 19, 59, 27, 49, 17, 57, 25, 15, 47, 7, 39, 13, 45, 5, 37, 63, 31, 55, 23, 61, 29, 53, 21].map((n) => (n + 0.5) / 64);
const TURN = Math.PI * 2;

if (context) {
  const button = document.querySelector("[data-field-pause]");
  const still = matchMedia("(prefers-reduced-motion: reduce)");
  let image;
  let cell = 3;
  let colors;
  let visible = true;
  let paused = false;
  let timer;

  const rgba = (name) => {
    const hex = getComputedStyle(canvas).getPropertyValue(name).trim().slice(1);
    const [r, g, b] = [0, 2, 4].map((at) => parseInt(hex.slice(at, at + 2), 16));
    // Canvas pixels are stored red first, which is the low byte here.
    return ((255 << 24) | (b << 16) | (g << 8) | r) >>> 0;
  };

  function measure() {
    const box = canvas.getBoundingClientRect();
    cell = box.width < 720 ? 2 : 3;
    canvas.width = Math.ceil(box.width / cell);
    canvas.height = Math.ceil(box.height / cell);
    image = context.createImageData(canvas.width, canvas.height);
    colors = ["--sky", "--sky-mid", "--sky-high", "--canvas"].map(rgba);
  }

  function draw(now) {
    const { width, height } = canvas;
    const pixels = new Uint32Array(image.data.buffer);
    const [ground, mid, high, paper] = colors;
    const narrow = width * cell < 720;
    // On a phone it sits above the headline, elsewhere to the right of it.
    const size = narrow ? 76 / cell : Math.min(height * 0.36, width * 0.24, 400 / cell);
    const cx = narrow ? width - 124 / cell : Math.min(width * 0.5 + 396 / cell, width * 0.8);
    const cy = narrow ? 160 / cell : height * 0.42;
    const second = ((now / 60_000) % 1) * TURN;
    const dotX = cx + Math.sin(second) * size * 1.06;
    const dotY = cy - Math.cos(second) * size * 1.06;
    const thick = size * 0.15;
    const dot = size * 0.13;
    const fade = height * 0.8;
    for (let y = 0, i = 0; y < height; y++) {
      for (let x = 0; x < width; x++, i++) {
        const threshold = BAYER[(y & 7) * 8 + (x & 7)];
        // The bottom dissolves into the page.
        if (y > fade && (y - fade) / (height - fade) > threshold) {
          pixels[i] = paper;
          continue;
        }
        const dx = x - cx;
        const dy = y - cy;
        const away = Math.hypot(dx, dy);
        // How long ago the hand passed here: 0 now, 1 a full turn ago.
        let age = (second - Math.atan2(dx, -dy)) / TURN;
        age -= Math.floor(age);
        // The ring stays open around the dot, as in the logo.
        const open = Math.min(1, Math.max(0, (Math.min(age, 1 - age) - 0.05) / 0.03));
        const ring = Math.exp(-(((away - size) / thick) ** 2)) * open;
        const swept = away < size ? (1 - age) ** 3 * 0.42 * (away / size) : 0;
        const halo = away > size ? Math.exp(-(away - size) / (size * 0.3)) * 0.2 * open : 0;
        const near = Math.hypot(x - dotX, y - dotY) / dot;
        const spark = near < 1 ? 2 : 0.5 * Math.exp((1 - near) * 2.4);
        const light = ring * (0.26 + 0.95 * (1 - age) ** 1.6) + swept + halo + spark;
        pixels[i] = light - 0.75 > threshold * 0.7 ? high : light > threshold ? mid : ground;
      }
    }
    context.putImageData(image, 0, 0);
  }

  function run() {
    clearTimeout(timer);
    draw(Date.now());
    // The hand moves about a pixel in this time, so more frames would show nothing new.
    if (visible && !paused && !still.matches && !document.hidden) timer = setTimeout(() => requestAnimationFrame(run), 66);
  }

  measure();
  run();
  new ResizeObserver(() => (measure(), run())).observe(canvas);
  new IntersectionObserver(([entry]) => ((visible = entry.isIntersecting), run())).observe(canvas);
  document.addEventListener("visibilitychange", run);
  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => (measure(), run()));
  const showButton = () => (button.hidden = still.matches);
  still.addEventListener("change", () => (showButton(), run()));
  showButton();
  button.addEventListener("click", () => {
    paused = !paused;
    button.textContent = paused ? "Play" : "Pause";
    run();
  });
}
