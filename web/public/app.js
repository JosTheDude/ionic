// Small helpers. Every page works without this file, apart from copying and live updates.

const all = (selector, root = document) => root.querySelectorAll(selector);

// A few charges thrown off by something that just worked: pluses for on or done, minuses for off.
const still = matchMedia("(prefers-reduced-motion: reduce)");
function spark(from, sign) {
  if (still.matches) return;
  const box = from.getBoundingClientRect();
  for (let i = 0; i < 6; i++) {
    const charge = document.createElement("span");
    charge.className = `spark ${sign}`;
    charge.setAttribute("aria-hidden", "true");
    charge.style.left = `${box.left + box.width / 2 - 5}px`;
    charge.style.top = `${box.top + box.height / 2 - 5}px`;
    document.body.append(charge);
    const angle = ((i + Math.random() * 0.6) / 6) * Math.PI * 2;
    const far = 22 + Math.random() * 16;
    const x = Math.cos(angle) * far;
    // Pluses lift, minuses fall.
    const y = Math.sin(angle) * far + (sign === "plus" ? -10 : 14);
    const flight = charge.animate(
      [
        { transform: "scale(0.4)", opacity: 1 },
        { transform: `translate(${x}px, ${y}px)`, opacity: 1, offset: 0.6 },
        { transform: `translate(${x * 1.15}px, ${y * 1.15}px) scale(0)`, opacity: 1 },
      ],
      { duration: 460 + Math.random() * 140, easing: "cubic-bezier(0.2, 0.8, 0.3, 1)" },
    );
    flight.finished.finally(() => charge.remove());
  }
}

for (const toggle of all('.check input')) {
  toggle.addEventListener("change", () => {
    if (toggle.checked) spark(toggle, "plus");
    else if (toggle.role === "switch") spark(toggle, "minus");
  });
}

// Copy buttons are hidden until here, because they need a script.
for (const button of all("[data-copy]")) {
  button.hidden = false;
  const label = button.querySelector("[data-copy-label]");
  let timer;
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(button.dataset.copy);
      label.textContent = "Copied";
      button.classList.add("done");
      spark(button.querySelector(".icon"), "plus");
    } catch {
      getSelection()?.selectAllChildren(button.previousElementSibling);
      label.textContent = "Selected";
    }
    clearTimeout(timer);
    timer = setTimeout(() => {
      label.textContent = "Copy";
      button.classList.remove("done");
    }, 2000);
  });
  label.setAttribute("aria-live", "polite");
}

// Start on the command for this computer.
if (/Windows/.test(navigator.userAgent)) for (const input of all('.install [value="windows"]')) input.checked = true;

// "Last synced 2 minutes ago", kept current.
const relative = new Intl.RelativeTimeFormat("en", { numeric: "auto" });
function ago(date) {
  const seconds = Math.min(0, (date - Date.now()) / 1000);
  if (seconds > -45) return "just now";
  if (seconds > -3570) return relative.format(Math.min(-1, Math.round(seconds / 60)), "minute");
  if (seconds > -84600) return relative.format(Math.round(seconds / 3600), "hour");
  return relative.format(Math.round(seconds / 86400), "day");
}
function refreshTimes() {
  for (const time of all("time[data-ago]")) {
    time.title ||= new Date(time.dateTime).toLocaleString();
    time.textContent = ago(new Date(time.dateTime));
  }
}
refreshTimes();
setInterval(refreshTimes, 30_000);

// Pointing at a block says what it is. The same facts are in "Show as text".
function hideTips() {
  for (const tip of all(".tip")) tip.remove();
}
document.addEventListener("pointermove", (event) => {
  const block = event.target.closest?.("[data-tip]");
  const area = block?.closest("[data-timeline]");
  if (!area) return hideTips();
  let tip = area.querySelector(".tip");
  if (!tip) {
    hideTips();
    tip = document.createElement("div");
    tip.className = "tip";
    tip.setAttribute("aria-hidden", "true");
    area.append(tip);
  }
  if (tip.textContent !== block.dataset.tip) tip.textContent = block.dataset.tip;
  const box = area.getBoundingClientRect();
  const left = event.clientX - box.left - tip.offsetWidth / 2;
  tip.style.transform = `translateX(${Math.max(0, Math.min(left, box.width - tip.offsetWidth))}px)`;
});
document.addEventListener("pointerleave", hideTips);

// A total that just grew counts up to its new value, and its charge gives a quarter turn.
const minutes = (text) => (Number(/(\d+)h/.exec(text)?.[1] ?? 0) * 60) + Number(/(\d+)m/.exec(text)?.[1] ?? 0);
const length = (whole) => (whole < 60 ? `${whole}m` : whole % 60 ? `${Math.floor(whole / 60)}h ${whole % 60}m` : `${whole / 60}h`);
const figures = () => [...all(".figures dd")];
function countUp(before) {
  if (still.matches) return;
  figures().forEach((place, i) => {
    const final = place.textContent;
    const from = minutes(before[i] ?? final);
    const to = minutes(final);
    if (to <= from) return;
    place.previousElementSibling.querySelector("svg").animate([{ transform: "none" }, { transform: `rotate(${i ? 180 : 90}deg)` }], { duration: 400, easing: "ease-out" });
    const began = performance.now();
    const tick = (now) => {
      if (!place.isConnected) return;
      const share = Math.min(1, Math.max(0, now - began) / 600);
      place.textContent = share < 1 ? length(Math.round(from + (to - from) * (1 - (1 - share) ** 3))) : final;
      if (share < 1) requestAnimationFrame(tick);
    };
    tick(began);
  });
}

// Live dashboard: after each sync, fetch the same part again and swap it in.
const region = document.querySelector("[data-live]");
if (region) {
  let busy = false;
  let again = false;
  const refresh = async () => {
    if (busy) return void (again = true);
    busy = true;
    try {
      const response = await fetch(region.dataset.live, { headers: { Accept: "text/html" } });
      if (response.redirected) return location.reload();
      if (response.ok) {
        const open = [...all("details[open]", region)].map((item) => item.id);
        const scrolled = region.querySelector(".scroll")?.scrollTop ?? 0;
        const focused = region.contains(document.activeElement) && document.activeElement.matches("summary");
        const firstRun = region.querySelector(".first-run");
        const before = figures().map((place) => place.textContent);
        region.innerHTML = await response.text();
        // The day controls appear with the first computer.
        if (firstRun && !region.querySelector(".first-run")) return location.reload();
        for (const id of open) if (id) document.getElementById(id)?.setAttribute("open", "");
        const list = region.querySelector(".scroll");
        if (list) list.scrollTop = scrolled;
        if (focused) region.querySelector("summary")?.focus();
        refreshTimes();
        countUp(before);
      }
    } catch {
      // Offline. The stream reconnects by itself and the next sync tries again.
    } finally {
      busy = false;
      if (again) {
        again = false;
        refresh();
      }
    }
  };
  let dropped = false;
  const events = new EventSource("/app/events");
  events.addEventListener("sync", refresh);
  events.addEventListener("error", () => (dropped = true));
  // Something may have synced while the connection was down.
  events.addEventListener("open", () => {
    if (dropped) refresh();
    dropped = false;
  });
  // Moves the line for the present along, and starts the new day after midnight.
  setInterval(() => document.visibilityState === "visible" && refresh(), 5 * 60_000);
}

// Sign-up: the preview follows the form.
const handle = document.querySelector("[data-handle-input]");
handle?.addEventListener("input", () => {
  for (const place of all("[data-handle-preview]")) place.textContent = handle.value.trim().toLowerCase() || "you";
});
const publicSwitch = document.querySelector("[data-public-switch]");
if (publicSwitch) {
  const show = () => document.querySelector("[data-public-preview]").classList.toggle("off", !publicSwitch.checked);
  publicSwitch.addEventListener("change", show);
  show();
}

// Deleting an account needs the handle typed out. The server checks it too.
const confirmForm = document.querySelector("form[data-confirm]");
if (confirmForm) {
  const input = confirmForm.elements.confirm;
  const button = confirmForm.querySelector("button[type=submit]");
  const check = () => (button.disabled = input.value.trim().toLowerCase() !== confirmForm.dataset.confirm);
  input.addEventListener("input", check);
  check();
}
