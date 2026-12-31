import { describe, expect, test } from "bun:test";
import { addDays, dayStart, duration, hourOfDay, parseDay, validTimeZone, weekRange, weekStart } from "../src/days.ts";
import { decodeMask, emptyMask, encodeMask, hasBit, popcount, setBit } from "../src/masks.ts";
import { mergeHour, mergeHours, projectTotals, runs, totals, type Upload } from "../src/merge.ts";

const mask = (...ranges: [number, number][]) => {
  const bits = emptyMask();
  for (const [start, end] of ranges) for (let i = start; i < end; i++) setBit(bits, i);
  return bits;
};
const row = (device: string, project: string, you: Uint8Array, agent = emptyMask(), hour = 100): Upload => ({ hour, device, project, you, agent });

describe("masks", () => {
  test("slice i is byte i / 8, bit i % 8, least significant first", () => {
    const bits = mask([0, 1], [9, 10], [359, 360]);
    expect([bits[0], bits[1], bits[44]]).toEqual([1, 2, 128]);
    expect(hasBit(bits, 9)).toBe(true);
    expect(popcount(bits)).toBe(3);
  });

  test("base64 round trip, and only 45 bytes are accepted", () => {
    const bits = mask([3, 77]);
    expect(encodeMask(bits)).toHaveLength(60);
    expect(decodeMask(encodeMask(bits))).toEqual(bits);
    for (const bad of ["", "AAAA", "A".repeat(59) + "=", "A".repeat(64), "A".repeat(59) + "-", null, 5]) expect(decodeMask(bad)).toBeNull();
  });
});

describe("merging devices", () => {
  test("a slice counts once however many devices saw it", () => {
    const merged = mergeHour(100, [row("a", "p", mask([0, 100])), row("b", "p", mask([50, 150]))]);
    expect(popcount(merged.you)).toBe(150);
    expect(popcount(merged.projects.get("p")!.you)).toBe(150);
  });

  test("the device with more of your time wins a project conflict", () => {
    const uploads = [row("a", "small", mask([0, 50])), row("b", "big", mask([0, 100]))];
    for (const order of [uploads, uploads.toReversed()]) {
      const merged = mergeHour(100, order);
      expect(popcount(merged.projects.get("big")!.you)).toBe(100);
      expect(popcount(merged.projects.get("small")!.you)).toBe(0);
    }
  });

  test("the hour's total decides, not one project's", () => {
    const merged = mergeHour(100, [row("a", "x", mask([0, 60])), row("b", "y", mask([0, 10])), row("b", "z", mask([100, 200]))]);
    expect(popcount(merged.projects.get("y")!.you)).toBe(10);
    expect(popcount(merged.projects.get("x")!.you)).toBe(50);
  });

  test("a tie goes to the smaller device id", () => {
    const uploads = [row("bbb", "from-b", mask([0, 10])), row("aaa", "from-a", mask([0, 10]))];
    for (const order of [uploads, uploads.toReversed()]) {
      expect(popcount(mergeHour(100, order).projects.get("from-a")!.you)).toBe(10);
    }
  });

  test("agent masks are ORed, also across projects", () => {
    const none = emptyMask();
    const merged = mergeHour(100, [
      row("a", "p", none, mask([0, 20])),
      row("b", "p", none, mask([10, 30])),
      row("b", "q", none, mask([25, 40])),
    ]);
    expect(popcount(merged.projects.get("p")!.agent)).toBe(30);
    expect(popcount(merged.projects.get("q")!.agent)).toBe(15);
    expect(popcount(merged.agent)).toBe(40);
  });

  test("a device that claims a slice for two projects still counts it once", () => {
    const merged = mergeHour(100, [row("a", "q", mask([0, 10])), row("a", "p", mask([0, 10]))]);
    expect([...merged.projects.values()].reduce((sum, lanes) => sum + popcount(lanes.you), 0)).toBe(10);
  });

  test("project totals always add up to the overall total", () => {
    let seed = 1;
    const noise = () => Uint8Array.from({ length: 45 }, () => (seed = (seed * 48271) % 2147483647) & 255);
    const uploads = ["a", "b", "c"].flatMap((device) => ["p", "q", ""].map((project) => row(device, project, noise(), noise())));
    const hours = mergeHours(uploads);
    const sum = projectTotals(hours, 0, 1e9).reduce((all, project) => all + project.you, 0);
    expect(sum).toBe(totals(hours, 0, 1e9).you);
  });

  test("an empty stored mask means nothing was counted", () => {
    const merged = mergeHour(100, [row("a", "p", new Uint8Array(0), mask([0, 5]))]);
    expect(popcount(merged.you)).toBe(0);
    expect(popcount(merged.agent)).toBe(5);
  });
});

describe("totals and runs", () => {
  const hours = mergeHours([
    row("a", "p", mask([350, 360]), mask([355, 360]), 100),
    row("a", "p", mask([0, 10], [13, 20]), mask([0, 30]), 101),
  ]);
  const base = 101 * 360;

  test("a range can start and end inside an hour", () => {
    expect(totals(hours, base - 5, base + 5)).toEqual({ you: 10, agent: 10, alone: 0 });
    expect(totals(hours, 0, 1e9)).toEqual({ you: 27, agent: 35, alone: 13 });
  });

  test("runs join across the hour, and closing gaps never adds time", () => {
    expect(runs(hours, 0, 1e9, "you")).toEqual([
      { start: base - 10, end: base + 10, slices: 20 },
      { start: base + 13, end: base + 20, slices: 7 },
    ]);
    expect(runs(hours, 0, 1e9, "you", 3)).toEqual([{ start: base - 10, end: base + 20, slices: 27 }]);
    expect(runs(hours, 0, 1e9, "you", 3, "missing")).toEqual([]);
  });
});

describe("days", () => {
  const length = (day: string, tz: string) => (dayStart(addDays(day, 1), tz) - dayStart(day, tz)) / 360;

  test("clock changes make 23 and 25 hour days", () => {
    expect(length("2026-03-28", "Europe/London")).toBe(24);
    expect(length("2026-03-29", "Europe/London")).toBe(23);
    expect(length("2026-10-25", "Europe/London")).toBe(25);
    expect(length("2026-11-01", "America/New_York")).toBe(25);
  });

  test("a day can start after midnight when midnight is skipped", () => {
    // Chile moves its clocks forward at midnight.
    expect(length("2026-09-06", "America/Santiago")).toBe(23);
    expect(hourOfDay("2026-09-06", 0, "America/Santiago")).toBe(dayStart("2026-09-06", "America/Santiago"));
  });

  test("offsets that are not whole hours still land on a slice", () => {
    const start = dayStart("2026-12-31", "Asia/Kathmandu");
    expect(new Date(start * 10_000).toISOString()).toBe("2026-12-30T18:15:00.000Z");
  });

  test("consecutive days split time without a gap or an overlap", () => {
    const uploads = Array.from({ length: 80 }, (_, i) => row("a", "p", mask([0, 360]), emptyMask(), 497_300 + i));
    const hours = mergeHours(uploads);
    const start = 497_300 * 360;
    const day = new Date(start * 10_000).toISOString().slice(0, 10);
    let sum = 0;
    for (let i = -1; i < 6; i++) sum += totals(hours, dayStart(addDays(day, i), "Asia/Kathmandu"), dayStart(addDays(day, i + 1), "Asia/Kathmandu")).you;
    expect(sum).toBe(80 * 360);
  });

  test("weeks start on Monday", () => {
    expect(weekStart("2026-12-31")).toBe("2026-12-28");
    expect(weekStart("2026-12-28")).toBe("2026-12-28");
    expect(weekStart("2027-01-03")).toBe("2026-12-28");
    expect(weekRange("2026-12-28")).toBe("28 Dec to 3 Jan");
    expect(weekRange("2026-12-07")).toBe("7 to 13 Dec");
  });

  test("bad dates and timezones are refused", () => {
    expect(parseDay("2026-02-30")).toBeNull();
    expect(parseDay("2026-2-3")).toBeNull();
    expect(parseDay("2026-02-28")).toBe("2026-02-28");
    expect(validTimeZone("Europe/London")).toBe(true);
    for (const bad of ["Mars/Base", "", "x".repeat(100), 4, null]) expect(validTimeZone(bad)).toBe(false);
  });

  test("durations read 2h 32m", () => {
    expect([5, 11].map(duration)).toEqual(["<1m", "1m"]);
    expect([0, 1, 6, 912, 720].map(duration)).toEqual(["0m", "<1m", "1m", "2h 32m", "2h"]);
  });
});
