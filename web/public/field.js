// The landing page's example day, played as an electric field. You are a plus
// charge, agents are minus charges, and each grows while it works. The curves are
// electric field lines, dithered in two inks. Dragging the slider moves the day.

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
  let shownMinute;
  let visible = true;
  let paused = false;
  let timer;
  let last = 0;
  let cell;
  let image;
  let pixels;
  let inks;

  const spent = (runs, until = minute) => runs.reduce((sum, [from, to]) => sum + Math.max(0, Math.min(until, to) - from), 0);
  const peak = Math.max(spent(day.you, day.length), spent(day.agent, day.length));
  const level = (runs) => Math.sqrt(spent(runs) / peak);
  const length = (minutes) => {
    const whole = Math.floor(minutes);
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
    const narrow = width * cell < 720;
    const spread = unit * (narrow ? 0.36 : 0.44);
    const center = height * (narrow ? 0.4 : 0.32);
    const youX = width / 2 - spread;
    const youY = center + unit * 0.04;
    const youQ = unit * (0.075 + 0.12 * level(day.you));
    const phaseYou = spent(day.you) * 0.24;
    const phaseAgent = spent(day.agent) * 0.24;
    const agents = day.projects.map((runs, index) => {
      const offset = index - (day.projects.length - 1) / 2;
      return {
        x: width / 2 + spread + offset * unit * (narrow ? 0.23 : 0.32),
        y: center + offset * unit * (narrow ? 0.32 : 0.21),
        q: unit * (0.075 + 0.16 * level(runs)) / day.projects.length,
        dy: 0,
      };
    });
    const reach = 0.033;

    for (let y = 0, i = 0; y < height; y++) {
      const row = (y & 7) * 8;
      const youDy = (y - youY) ** 2;
      for (const agent of agents) agent.dy = (y - agent.y) ** 2;
      for (let x = 0; x < width; x++, i++) {
        const mine = youQ / Math.sqrt((x - youX) ** 2 + youDy + 1);
        // Sum the signed flux through a disc about the horizontal axis
        // of each source. The contours fan out from one ink into the other.
        let flux = (x - youX) * mine;
        let theirs = 0;
        for (const agent of agents) {
          const contribution = agent.q / Math.sqrt((x - agent.x) ** 2 + agent.dy + 1);
          theirs += contribution;
          flux -= (x - agent.x) * contribution;
        }
        const strength = Math.abs(mine - theirs);
        const isMine = mine > theirs;
        const wave = 0.5 + 0.5 * Math.cos(flux * 225 / unit + (isMine ? phaseYou : phaseAgent));
        const ink = strength > 0.92 ? 1 : wave * wave * Math.min(0.96, strength * 2.6 + 0.13) * Math.min(1, strength / reach);
        pixels[i] = ink > BAYER[row + (x & 7)] ? (isMine ? plus : minus) : paper;
      }
    }
    // Knock the wordmark signs out of the cores so colour is optional.
    function sign(x, y, charge, positive) {
      const stroke = Math.max(1, Math.round(charge * 0.31));
      const left = Math.round(x - stroke / 2);
      const top = Math.round(y - stroke / 2);
      for (let i = 0; i < stroke; i++) {
        const at = (top + i) * width + left;
        pixels.fill(paper, at - stroke, at + 2 * stroke);
        if (positive) {
          pixels.fill(paper, at - stroke * width, at - stroke * width + stroke);
          pixels.fill(paper, at + stroke * width, at + stroke * width + stroke);
        }
      }
    }
    sign(youX, youY, youQ, true);
    for (const agent of agents) sign(agent.x, agent.y, agent.q, false);
    context.putImageData(image, 0, 0);
  }

  function show() {
    const at = Math.floor((day.start + minute) % 1440);
    if (shownMinute !== at) {
      shownMinute = at;
      readout("you").textContent = length(spent(day.you));
      readout("agent").textContent = length(spent(day.agent));
      readout("clock").textContent = `${String(Math.floor(at / 60)).padStart(2, "0")}:${String(at % 60).padStart(2, "0")}`;
      slider.setAttribute("aria-valuetext", `${readout("clock").textContent}, you ${readout("you").textContent}, agents ${readout("agent").textContent}`);
    }
    slider.value = Math.floor(minute);
    head.style.transform = `translateX(${(minute / day.length) * area.clientWidth}px)`;
  }

  const playing = () => visible && !paused && !still.matches && !document.hidden;

  function step() {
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

  slider.addEventListener("pointerdown", () => setPaused(true));
  slider.addEventListener("input", () => {
    setPaused(true);
    minute = Number(slider.value);
    step();
  });
  button.addEventListener("click", () => setPaused(!paused));
  const showButton = () => (button.hidden = still.matches);
  still.addEventListener("change", () => {
    showButton();
    if (still.matches) {
      minute = day.length;
      step();
    }
    play();
  });
  document.addEventListener("visibilitychange", play);
  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => (measure(), draw()));
  new ResizeObserver(() => (measure(), draw(), show())).observe(canvas);
  const inView = new Set();
  const observer = new IntersectionObserver(entries => {
    for (const entry of entries) {
      if (entry.isIntersecting) inView.add(entry.target);
      else inView.delete(entry.target);
    }
    visible = inView.size > 0;
    play();
  });
  observer.observe(canvas);
  observer.observe(area);
  showButton();
  measure();
  step();
  play();
}
