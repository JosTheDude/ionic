/** Calendar days in the account's timezone. Days can be 23 or 25 hours long. */

const SLICE_MS = 10_000;

export const sliceAt = (ms: number): number => Math.floor(ms / SLICE_MS);
export const nowSlice = (): number => sliceAt(Date.now());

export function validTimeZone(tz: unknown): tz is string {
  if (typeof tz !== "string" || tz.length > 64) return false;
  try {
    Temporal.Now.zonedDateTimeISO(tz);
    return true;
  } catch {
    return false;
  }
}

/** Returns the date if it is real and written as YYYY-MM-DD, else null. */
export function parseDay(text: string | undefined): string | null {
  if (!text || !/^20\d\d-\d\d-\d\d$/.test(text)) return null;
  try {
    return Temporal.PlainDate.from(text, { overflow: "reject" }).toString();
  } catch {
    return null;
  }
}

export const today = (tz: string): string => Temporal.Now.plainDateISO(tz).toString();

export const addDays = (day: string, days: number): string => Temporal.PlainDate.from(day).add({ days }).toString();

/** The Monday of that day's week. */
export function weekStart(day: string): string {
  return addDays(day, 1 - Temporal.PlainDate.from(day).dayOfWeek);
}

/** First slice of a local day. */
export const dayStart = (day: string, tz: string): number =>
  sliceAt(Temporal.PlainDate.from(day).toZonedDateTime(tz).epochMilliseconds);

/** Slice at a whole local hour, where 24 is the next midnight. */
export function hourOfDay(day: string, hour: number, tz: string): number {
  if (hour >= 24) return dayStart(addDays(day, 1), tz);
  if (hour <= 0) return dayStart(day, tz);
  const zoned = Temporal.PlainDate.from(day).toZonedDateTime({ timeZone: tz, plainTime: new Temporal.PlainTime(hour) });
  return sliceAt(zoned.epochMilliseconds);
}

const local = (slice: number, tz: string) => Temporal.Instant.fromEpochMilliseconds(slice * SLICE_MS).toZonedDateTimeISO(tz);

/** Local time as a fraction of hours, such as 9.5. */
export function localHour(slice: number, tz: string): number {
  const time = local(slice, tz);
  return time.hour + time.minute / 60 + time.second / 3600;
}

export function clock(slice: number, tz: string): string {
  const time = local(slice, tz);
  return `${String(time.hour).padStart(2, "0")}:${String(time.minute).padStart(2, "0")}`;
}

const format = (day: string, options: Intl.DateTimeFormatOptions) =>
  new Intl.DateTimeFormat("en-GB", { timeZone: "UTC", ...options }).format(new Date(`${day}T00:00:00Z`));

export const longDay = (day: string) => format(day, { weekday: "long", day: "numeric", month: "long" });
export const shortDay = (day: string) => format(day, { day: "numeric", month: "short" });
export const weekdayDay = (day: string) => format(day, { weekday: "short", day: "numeric" });
export const monthOf = (day: string) => format(day, { month: "short" });
export function weekRange(monday: string): string {
  const sunday = addDays(monday, 6);
  const start = monday.slice(0, 7) === sunday.slice(0, 7) ? String(Number(monday.slice(8))) : shortDay(monday);
  return `${start} to ${shortDay(sunday)}`;
}

/** Slices as `2h 32m`. */
export function duration(slices: number): string {
  if (slices === 0) return "0m";
  const minutes = Math.floor(slices / 6);
  if (minutes === 0) return "<1m";
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  if (hours === 0) return `${rest}m`;
  return rest === 0 ? `${hours}h` : `${hours}h ${rest}m`;
}
