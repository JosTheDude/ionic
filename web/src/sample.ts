import { addDays, dayStart, hourOfDay } from "./days.ts";
import { emptyMask, setBit, SLICES_PER_HOUR } from "./masks.ts";
import { mergeHours, type Upload } from "./merge.ts";

/** Example data for the landing page and `bun run seed`. It goes through the same merge as real uploads. */

/** Collects slices into the per-hour uploads a device would send. */
export class Recorder {
  #rows = new Map<string, Upload>();

  add(device: string, project: string, lane: "you" | "agent", start: number, end: number): void {
    for (let slice = start; slice < end; slice++) {
      const hour = Math.floor(slice / SLICES_PER_HOUR);
      const key = `${device} ${project} ${hour}`;
      let row = this.#rows.get(key);
      if (!row) this.#rows.set(key, (row = { hour, device, project, you: emptyMask(), agent: emptyMask() }));
      setBit(row[lane], slice - hour * SLICES_PER_HOUR);
    }
  }

  uploads(): Upload[] {
    return [...this.#rows.values()];
  }
}

export const EXAMPLE_DAY = "2026-12-10";
export const EXAMPLE_TZ = "Europe/London";
export const EXAMPLE_NAMES = new Map([
  ["beam", "beam"],
  ["ionic", "ionic"],
  ["notes", "field-notes"],
]);

// Minutes after midnight. Hand-written, so the example reads like one real day.
const YOU: [string, number, number][] = [
  ["ionic", 551, 574], ["ionic", 576, 601], ["ionic", 604, 609], ["beam", 618, 641], ["beam", 644, 663],
  ["ionic", 671, 676], ["beam", 690, 717], ["beam", 720, 742],
  ["notes", 806, 829], ["notes", 832, 847], ["beam", 851, 858], ["beam", 881, 912], ["beam", 914, 921],
  ["ionic", 934, 962], ["ionic", 965, 988], ["ionic", 1003, 1011], ["beam", 1034, 1049],
];
const AGENTS: [string, number, number][] = [
  ["ionic", 562, 570], ["ionic", 583, 598], ["ionic", 601, 634], ["beam", 636, 649], ["beam", 655, 671],
  ["ionic", 676, 692], ["beam", 703, 711], ["beam", 733, 799],
  ["beam", 858, 884], ["beam", 896, 910], ["ionic", 921, 936], ["ionic", 952, 961], ["ionic", 978, 1006],
  ["beam", 1011, 1036], ["beam", 1049, 1078],
];

export function exampleDay(device?: "laptop" | "server") {
  const start = dayStart(EXAMPLE_DAY, EXAMPLE_TZ);
  const record = new Recorder();
  for (const [project, from, to] of YOU) record.add("laptop", project, "you", start + from * 6, start + to * 6);
  for (const [project, from, to] of AGENTS) record.add("server", project, "agent", start + from * 6, start + to * 6);
  return {
    day: EXAMPLE_DAY,
    tz: EXAMPLE_TZ,
    from: start,
    to: dayStart(addDays(EXAMPLE_DAY, 1), EXAMPLE_TZ),
    hours: mergeHours(record.uploads().filter(row => !device || row.device === device)),
    names: EXAMPLE_NAMES,
  };
}

/** Small repeatable generator (mulberry32), so the same seed gives the same weeks. */
export function random(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/**
 * Invents one day of work: a laptop that sees the person and some agents, and
 * a server that runs more agents and also counts part of the person's time.
 */
export function inventDay(record: Recorder, day: string, tz: string, next: () => number, laptop: string, server: string, until: number) {
  const between = (min: number, max: number) => min + next() * (max - min);
  const weekday = new Date(`${day}T00:00:00Z`).getUTCDay();
  const weekend = weekday === 0 || weekday === 6;
  if (weekend && next() < 0.55) return;

  const add = (device: string, project: string, lane: "you" | "agent", from: number, to: number) => {
    const end = Math.min(Math.round(to), until);
    if (from < end) record.add(device, project, lane, Math.round(from), end);
  };
  const favourites = next() < 0.5 ? ["beam", "ionic"] : ["ionic", "beam"];
  let at = hourOfDay(day, weekend ? 11 : 9, tz) + between(0, 50) * 6;
  const blocks = weekend ? 1 + Math.floor(next() * 2) : 3 + Math.floor(next() * 2);
  for (let block = 0; block < blocks; block++) {
    const roll = next();
    const project = roll < 0.55 ? favourites[0]! : roll < 0.82 ? favourites[1]! : roll < 0.95 ? "field-notes" : "";
    const end = at + between(45, 115) * 6;
    const agentHome = next() < 0.6 ? server : laptop;
    let turn = at + between(3, 12) * 6;
    while (at < end) {
      const stop = at + between(4, 26) * 6;
      add(laptop, project, "you", at, stop);
      // The server only knows about prompts, so it sees part of the same minutes.
      if (agentHome === server && next() < 0.7) add(server, project, "you", at, at + (stop - at) * between(0.1, 0.4));
      at = stop + between(0.5, 5) * 6;
    }
    if (project !== "") {
      while (turn < end + 60) {
        const stop = turn + between(2, 19) * 6;
        add(agentHome, project, "agent", turn, stop);
        turn = stop + between(1, 9) * 6;
      }
    }
    at += between(12, block === 1 ? 65 : 35) * 6;
  }
  // Now and then a long run is left going after hours.
  if (next() < 0.3) add(server, favourites[0]!, "agent", at, at + between(25, 110) * 6);
}
