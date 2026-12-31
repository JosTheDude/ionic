// The landing page's example day, played as an electric field. You are a plus
// charge, agents are minus charges, and each grows while it works. The curves are
// electric field lines, dithered in two inks. The day plays once and then rests.
// Dragging the slider moves the day, and a mouse adds one more plus to the field.

const canvas = document.querySelector("[data-field]");
const context = canvas?.getContext("2d");

// 8 by 8 ordered dither, as thresholds from 0 to 1.
const BAYER = Float32Array.from([0, 32, 8, 40, 2, 34, 10, 42, 48, 16, 56, 24, 50, 18, 58, 26, 12, 44, 4, 36, 14, 46, 6, 38, 60, 28, 52, 20, 62, 30, 54, 22, 3, 35, 11, 43, 1, 33, 9, 41, 51, 19, 59, 27, 49, 17, 57, 25, 15, 47, 7, 39, 13, 45, 5, 37, 63, 31, 55, 23, 61, 29, 53, 21], (n) => (n + 0.5) / 64);
const DAY_MS = 60_000;
const FRAME_MS = 50;
const HAND_FRAME_MS = 30;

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
  // The pointer as a small plus charge. `pull` eases between 0 and 1.
  const hand = { x: 0, y: 0, toX: 0, toY: 0, pull: 0, to: 0 };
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
    // The lines only move because the charges grow. Nothing orbits or streams.
    const handQ = unit * 0.055 * hand.pull;
    const handX = hand.x * width;
    const handY = hand.y * height;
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
      const handDy = (y - handY) ** 2;
      for (const agent of agents) agent.dy = (y - agent.y) ** 2;
      for (let x = 0; x < width; x++, i++) {
        let mine = youQ / Math.sqrt((x - youX) ** 2 + youDy + 1);
        // Sum the signed flux through a disc about the horizontal axis
        // of each source. The contours fan out from one ink into the other.
        let flux = (x - youX) * mine;
        if (handQ) {
          const contribution = handQ / Math.sqrt((x - handX) ** 2 + handDy + 1);
          mine += contribution;
          flux += (x - handX) * contribution;
        }
        let theirs = 0;
        for (const agent of agents) {
          const contribution = agent.q / Math.sqrt((x - agent.x) ** 2 + agent.dy + 1);
          theirs += contribution;
          flux -= (x - agent.x) * contribution;
        }
        const strength = Math.abs(mine - theirs);
        const isMine = mine > theirs;
        const wave = 0.5 + 0.5 * Math.cos(flux * 225 / unit);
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

  const ended = () => minute >= day.length;
  const playing = () => visible && !paused && !ended() && !still.matches && !document.hidden;
  const settled = () => hand.pull === hand.to && (!hand.pull || (hand.x === hand.toX && hand.y === hand.toY));

  function step() {
    draw();
    show();
  }

  function run(now) {
    if (!playing() && settled()) return void (timer = undefined);
    timer = requestAnimationFrame(run);
    // Following a hand needs more frames than watching a day go by.
    if (now - last < (settled() ? FRAME_MS : HAND_FRAME_MS)) return;
    const passed = Math.min(now - last, FRAME_MS * 2);
    last = now;
    // After a pause the day carries on from where it was.
    if (playing()) minute = Math.min(day.length, minute + (passed / DAY_MS) * day.length);
    if (ended()) name();
    follow(1 - Math.exp(-passed / 90));
    step();
  }
  function follow(share) {
    const ease = (from, to, close) => (Math.abs(to - from) < close ? to : from + (to - from) * share);
    hand.pull = ease(hand.pull, hand.to, 0.02);
    hand.x = ease(hand.x, hand.toX, 0.001);
    hand.y = ease(hand.y, hand.toY, 0.001);
  }
  const play = () => {
    if (!timer && (playing() || !settled())) timer = requestAnimationFrame(run);
  };
  const name = () => (button.textContent = ended() ? "Play again" : paused ? "Play" : "Pause");
  const setPaused = (value) => {
    paused = value;
    name();
    play();
  };

  // Touch scrolls the page, so only a pointer that can hover joins in.
  canvas.addEventListener("pointermove", (event) => {
    if (event.pointerType === "touch" || still.matches) return;
    const box = canvas.getBoundingClientRect();
    hand.toX = (event.clientX - box.left) / box.width;
    hand.toY = (event.clientY - box.top) / box.height;
    if (!hand.pull) [hand.x, hand.y] = [hand.toX, hand.toY];
    if (event.buttons === 0) hand.to = 1;
    play();
  });
  canvas.addEventListener("pointerdown", (event) => {
    if (event.pointerType === "touch" || still.matches) return;
    hand.to = 2.2;
    play();
  });
  canvas.addEventListener("pointerup", () => {
    if (hand.to) hand.to = 1;
    play();
  });
  canvas.addEventListener("pointerleave", () => {
    hand.to = 0;
    play();
  });

  slider.addEventListener("pointerdown", () => setPaused(true));
  slider.addEventListener("input", () => {
    setPaused(true);
    minute = Number(slider.value);
    step();
  });
  button.addEventListener("click", () => {
    if (!ended()) return setPaused(!paused);
    minute = 0;
    setPaused(false);
  });
  const showButton = () => (button.hidden = still.matches);
  still.addEventListener("change", () => {
    showButton();
    if (still.matches) {
      hand.pull = hand.to = 0;
      minute = day.length;
      name();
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
  name();
  showButton();
  measure();
  step();
  play();
}
