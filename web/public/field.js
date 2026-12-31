// The landing page's example day, played as an electric field. You are a plus
// charge, agents are minus charges, and each grows while it works. The rings are
// lines of equal potential, dithered in two inks. Dragging the slider moves the day.

const canvas = document.querySelector("[data-field]");
const context = canvas?.getContext("2d");

// 8 by 8 ordered dither, as thresholds from 0 to 1.
const BAYER = Float32Array.from([0, 32, 8, 40, 2, 34, 10, 42, 48, 16, 56, 24, 50, 18, 58, 26, 12, 44, 4, 36, 14, 46, 6, 38, 60, 28, 52, 20, 62, 30, 54, 22, 3, 35, 11, 43, 1, 33, 9, 41, 51, 19, 59, 27, 49, 17, 57, 25, 15, 47, 7, 39, 13, 45, 5, 37, 63, 31, 55, 23, 61, 29, 53, 21], (n) => (n + 0.5) / 64);
const DAY_MS = 48_000;
const FRAME_MS = 50;

if (context) {
  const day = JSON.parse(canvas.dataset.field);
  const area = document.querySelector("[data-scrub] [data-timeline]");
  const button = document.querySelector("[data-field-pause]");
  const readout = (name) => document.querySelector(`[data-readout="${name}"]`);
  const still = matchMedia("(prefers-reduced-motion: reduce)");
  const calm = still.matches;

  const slider = document.createElement("input");
  slider.type = "range";
  slider.className = "scrub";
  slider.max = day.length;
  slider.setAttribute("aria-label", "Time in the example day");
  const head = document.createElement("div");
  head.className = "playhead";
  area.append(head, slider);
  readout("clock").hidden = false;

  let minute = calm ? day.length : 90;
  let phase = { you: 0, agent: 0 };
  let level = { you: 0.4, agent: 0.4 };
  let visible = true;
  let paused = false;
  let timer;
  let last = 0;
  let cell;
  let image;
  let pixels;
  let inks;

  const spent = (runs) => runs.reduce((sum, [from, to]) => sum + Math.max(0, Math.min(minute, to) - from), 0);
  const on = (runs) => runs.some(([from, to]) => minute >= from && minute < to);
  const length = (minutes) => {
    const whole = Math.round(minutes);
    return whole < 60 ? `${whole}m` : whole % 60 ? `${Math.floor(whole / 60)}h ${whole % 60}m` : `${whole / 60}h`;
  };

  function measure() {
    const box = canvas.getBoundingClientRect();
    cell = box.width < 720 ? 2 : box.width > 1700 ? 4 : 3;
    canvas.width = Math.ceil(box.width / cell);
    canvas.height = Math.ceil(box.height / cell);
    image = context.createImageData(canvas.width, canvas.height);
    pixels = new Uint32Array(image.data.buffer);
    const style = getComputedStyle(canvas);
    inks = ["--canvas", "--plus", "--minus"].map((name) => {
      const hex = parseInt(style.getPropertyValue(name).trim().slice(1), 16);
      // Canvas pixels are stored red first, which is the low byte here.
      return ((255 << 24) | ((hex & 255) << 16) | (hex & 0xff00) | (hex >> 16)) >>> 0;
    });
  }

  function draw() {
    const { width, height } = canvas;
    const [paper, plus, minus] = inks;
    const unit = Math.min(height, width * 0.6);
    const turn = (minute / day.length) * Math.PI * 2;
    const narrow = width * cell < 720;
    const spread = narrow ? 0.25 : 0.21;
    const youX = width * (0.5 - spread) + Math.sin(turn * 2) * unit * 0.06;
    const youY = height * 0.46 + Math.cos(turn * 3) * unit * 0.07;
    const youQ = unit * (0.05 + 0.1 * level.you);
    // Three agents share one charge and circle each other.
    const agents = [0, 1, 2].map((i) => {
      const angle = turn * 5 + (i * Math.PI * 2) / 3;
      const away = unit * (0.13 + 0.05 * level.agent);
      return [width * (0.5 + spread) + Math.cos(angle) * away * 1.25, height * 0.46 + Math.sin(angle) * away];
    });
    const agentQ = (unit * (0.05 + 0.1 * level.agent)) / 3;
    const [[ax, ay], [bx, by], [cx, cy]] = agents;
    const reach = unit * 0.011;

    for (let y = 0, i = 0; y < height; y++) {
      const row = (y & 7) * 8;
      const youDy = (y - youY) ** 2;
      const aDy = (y - ay) ** 2;
      const bDy = (y - by) ** 2;
      const cDy = (y - cy) ** 2;
      for (let x = 0; x < width; x++, i++) {
        const mine = youQ / Math.sqrt((x - youX) ** 2 + youDy + 1);
        const theirs = agentQ / Math.sqrt((x - ax) ** 2 + aDy + 1) + agentQ / Math.sqrt((x - bx) ** 2 + bDy + 1) + agentQ / Math.sqrt((x - cx) ** 2 + cDy + 1);
        const potential = mine - theirs;
        const strength = Math.abs(potential);
        const isMine = potential > 0;
        // Close in it is solid ink. Further out, rings of equal potential that thin with distance.
        const ring = 0.5 + 0.5 * Math.cos(Math.log2(strength + 0.002) * 9 + (isMine ? phase.you : phase.agent));
        const ink = strength > 0.92 ? 1 : ring * ring * Math.min(0.94, strength * 2.1 + 0.1) * Math.min(1, strength / (reach / unit) / 3);
        pixels[i] = ink > BAYER[row + (x & 7)] ? (isMine ? plus : minus) : paper;
      }
    }
    context.putImageData(image, 0, 0);
  }

  function show() {
    const at = Math.floor((day.start + minute) % 1440);
    readout("you").textContent = length(spent(day.you));
    readout("agent").textContent = length(spent(day.agent));
    readout("clock").textContent = `${String(Math.floor(at / 60)).padStart(2, "0")}:${String(at % 60).padStart(2, "0")}`;
    slider.value = minute;
    slider.setAttribute("aria-valuetext", `${readout("clock").textContent}, you ${readout("you").textContent}, agents ${readout("agent").textContent}`);
    head.style.transform = `translateX(${(minute / day.length) * area.clientWidth}px)`;
  }

  const playing = () => visible && !paused && !still.matches && !document.hidden;

  function step(jump) {
    for (const lane of ["you", "agent"]) {
      const target = on(day[lane]) ? 1 : 0.12;
      level[lane] += (target - level[lane]) * (jump ? 1 : 0.14);
      phase[lane] += level[lane] * 0.22;
    }
    draw();
    show();
  }

  function run(now) {
    if (!playing()) return void (timer = undefined);
    timer = requestAnimationFrame(run);
    if (now - last < FRAME_MS) return;
    // After a pause the day carries on from where it was.
    minute = (minute + (Math.min(now - last, FRAME_MS * 2) / DAY_MS) * day.length) % day.length;
    last = now;
    step();
  }
  const play = () => {
    if (!timer && playing()) timer = requestAnimationFrame(run);
  };
  const setPaused = (value) => {
    paused = value;
    button.textContent = paused ? "Play" : "Pause";
    play();
  };

  slider.addEventListener("input", () => {
    setPaused(true);
    minute = Number(slider.value);
    step(true);
  });
  button.addEventListener("click", () => setPaused(!paused));
  const showButton = () => (button.hidden = still.matches);
  still.addEventListener("change", () => (showButton(), play()));
  document.addEventListener("visibilitychange", play);
  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => (measure(), draw()));
  new ResizeObserver(() => (measure(), draw(), show())).observe(canvas);
  new IntersectionObserver(([entry]) => ((visible = entry.isIntersecting), play())).observe(canvas);
  showButton();
  measure();
  step(calm);
  play();
}
