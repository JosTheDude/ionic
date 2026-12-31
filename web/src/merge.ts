import { emptyMask, hasBit, type Mask, orInto, popcount, SLICES_PER_HOUR } from "./masks.ts";

/** One device's masks for one project in one hour, as uploaded. */
export interface Upload {
  hour: number;
  /** The device's UUID, lowercase. Decides ties. */
  device: string;
  project: string;
  unnamed?: boolean;
  you: Mask;
  agent: Mask;
}

export interface Lanes {
  you: Mask;
  agent: Mask;
}

export interface MergedHour extends Lanes {
  hour: number;
  projects: Map<string, Lanes>;
}

export type Lane = keyof Lanes;

/**
 * Combines every device's upload for one hour so that each slice of `you`
 * counts once and belongs to one project. A named project beats none, then the
 * device with more `you` bits in the hour wins, then the smaller device id.
 */
export function mergeHour(hour: number, uploads: Upload[]): MergedHour {
  const devices = new Map<string, { rows: Upload[]; bits: number }>();
  for (const row of uploads) {
    const device = devices.get(row.device) ?? { rows: [], bits: 0 };
    device.rows.push(row);
    devices.set(row.device, device);
  }
  for (const device of devices.values()) {
    const all = emptyMask();
    for (const row of device.rows) orInto(all, row.you);
    device.bits = popcount(all);
  }
  const ranked = [...devices].sort(([a, x], [b, y]) => y.bits - x.bits || (a < b ? -1 : 1));

  const merged: MergedHour = { hour, you: emptyMask(), agent: emptyMask(), projects: new Map() };
  // A device should never claim a slice twice. If it does, stay deterministic.
  const rows = ranked.flatMap(([, d]) => d.rows.sort((a, b) => (a.project < b.project ? -1 : 1)));
  // Array sorting is stable, so this only moves the rows without a project last.
  rows.sort((a, b) => Number(a.unnamed ?? a.project === "") - Number(b.unnamed ?? b.project === ""));
  for (const row of rows) {
    const project = merged.projects.get(row.project) ?? { you: emptyMask(), agent: emptyMask() };
    merged.projects.set(row.project, project);
    for (let i = 0; i < row.you.length; i++) {
      const fresh = row.you[i]! & ~merged.you[i]!;
      project.you[i]! |= fresh;
      merged.you[i]! |= fresh;
    }
    orInto(project.agent, row.agent);
    orInto(merged.agent, row.agent);
  }
  return merged;
}

/** Merges any number of hours, returned in time order. */
export function mergeHours(uploads: Upload[]): MergedHour[] {
  const byHour = new Map<number, Upload[]>();
  for (const row of uploads) {
    const rows = byHour.get(row.hour);
    if (rows) rows.push(row);
    else byHour.set(row.hour, [row]);
  }
  return [...byHour].sort(([a], [b]) => a - b).map(([hour, rows]) => mergeHour(hour, rows));
}

/** Calls `visit` for each hour that overlaps `[from, to)`, with the part of the hour inside it. */
function clip(hours: MergedHour[], from: number, to: number, visit: (hour: MergedHour, start: number, end: number) => void) {
  for (const hour of hours) {
    const base = hour.hour * SLICES_PER_HOUR;
    const start = Math.max(from - base, 0);
    const end = Math.min(to - base, SLICES_PER_HOUR);
    if (start < end) visit(hour, start, end);
  }
}

function countBits(mask: Mask, start: number, end: number): number {
  if (start === 0 && end === SLICES_PER_HOUR) return popcount(mask);
  let total = 0;
  for (let i = start; i < end; i++) if (hasBit(mask, i)) total++;
  return total;
}

export interface Totals {
  /** All in slices. */
  you: number;
  agent: number;
  /** Agent time while you were not active. */
  alone: number;
}

export interface ProjectTotals {
  project: string;
  you: number;
  agent: number;
}

/** Totals over the slices in `[from, to)`. */
export function totals(hours: MergedHour[], from: number, to: number): Totals {
  const sum: Totals = { you: 0, agent: 0, alone: 0 };
  clip(hours, from, to, (hour, start, end) => {
    sum.you += countBits(hour.you, start, end);
    sum.agent += countBits(hour.agent, start, end);
    sum.alone += countBits(hour.agent.map((byte, i) => byte & ~hour.you[i]!), start, end);
  });
  return sum;
}

/** Per-project totals over `[from, to)`, most of your time first. Projects with nothing are left out. */
export function projectTotals(hours: MergedHour[], from: number, to: number): ProjectTotals[] {
  const sums = new Map<string, ProjectTotals>();
  clip(hours, from, to, (hour, start, end) => {
    for (const [project, lanes] of hour.projects) {
      const sum = sums.get(project) ?? { project, you: 0, agent: 0 };
      sum.you += countBits(lanes.you, start, end);
      sum.agent += countBits(lanes.agent, start, end);
      sums.set(project, sum);
    }
  });
  return [...sums.values()]
    .filter((sum) => sum.you + sum.agent > 0)
    .sort((a, b) => b.you - a.you || b.agent - a.agent || (a.project < b.project ? -1 : 1));
}

export interface Run {
  /** Slices, `end` exclusive. */
  start: number;
  end: number;
  /** Slices that really counted, without the gaps that were closed. */
  slices: number;
}

/**
 * Continuous stretches of a lane inside `[from, to)`. Gaps of up to `gap`
 * slices are drawn closed; they never change a total.
 */
export function runs(hours: MergedHour[], from: number, to: number, lane: Lane, gap = 0, project?: string): Run[] {
  const found: Run[] = [];
  let last: Run | undefined;
  clip(hours, from, to, (hour, start, end) => {
    const mask = project === undefined ? hour[lane] : hour.projects.get(project)?.[lane];
    if (!mask) return;
    const base = hour.hour * SLICES_PER_HOUR;
    for (let i = start; i < end; i++) {
      if (!hasBit(mask, i)) continue;
      const slice = base + i;
      if (last && slice - last.end <= gap) {
        last.end = slice + 1;
        last.slices++;
      } else {
        last = { start: slice, end: slice + 1, slices: 1 };
        found.push(last);
      }
    }
  });
  return found;
}
