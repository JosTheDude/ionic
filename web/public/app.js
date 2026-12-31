// Small helpers. Every page works without this file, apart from copying and live updates.

const all = (selector, root = document) => root.querySelectorAll(selector);

// Copy buttons are hidden until here, because they need a script.
for (const button of all("[data-copy]")) {
  button.hidden = false;
  const label = button.querySelector("[data-copy-label]");
  let timer;
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(button.dataset.copy);
      label.textContent = "Copied";
    } catch {
      getSelection()?.selectAllChildren(button.previousElementSibling);
      label.textContent = "Selected";
    }
    clearTimeout(timer);
    timer = setTimeout(() => (label.textContent = "Copy"), 2000);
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
        region.innerHTML = await response.text();
        // The day controls appear with the first computer.
        if (firstRun && !region.querySelector(".first-run")) return location.reload();
        for (const id of open) if (id) document.getElementById(id)?.setAttribute("open", "");
        const list = region.querySelector(".scroll");
        if (list) list.scrollTop = scrolled;
        if (focused) region.querySelector("summary")?.focus();
        refreshTimes();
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
