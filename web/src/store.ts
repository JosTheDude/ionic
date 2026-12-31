import type { SQL } from "bun";
import { addDays, dayStart, today, weekStart } from "./days.ts";
import { type Mask, MASK_BYTES, popcount, SLICES_PER_HOUR } from "./masks.ts";
import { type MergedHour, mergeHours, projectTotals, type ProjectTotals, totals, type Totals, type Upload } from "./merge.ts";

/** Every query here takes the account id, and only returns that account's rows. */

export interface Account {
  id: string;
  handle: string | null;
  /** Only until a handle is chosen. */
  suggested_handle: string | null;
  public: boolean;
  tz: string | null;
  last_sync_at: Date | null;
}

export interface Project {
  id: string;
  key: string;
  name: string;
  published: boolean;
}

export interface SyncBody {
  device: { id: string; name: string };
  tz: string;
  hours: { hour: number; rules: number; projects: { key: string; name: string; you: Mask; agent: Mask }[] }[];
  seals: { seq: number; root: string; count: number; sealed_at: number }[];
}

export class Conflict extends Error {
  constructor(
    readonly code: "unauthorized" | "seal_conflict" | "device_mismatch",
    message: string,
  ) {
    super(message);
  }
}

const NONE = new Uint8Array(0);
const packed = (mask: Mask): Mask => (popcount(mask) === 0 ? NONE : mask);

/** Postgres takes at most 65,535 parameters per statement. */
function* chunks<T>(rows: T[], size = 5000): Generator<T[]> {
  for (let i = 0; i < rows.length; i += size) yield rows.slice(i, i + size);
}

const isUtc = (tz: string) => /^(Etc\/)?(UTC|GMT|UCT|Zulu|Universal)$/i.test(tz);

export async function applySync(sql: SQL, account: string, token: string, body: SyncBody): Promise<void> {
  await sql.begin(async (tx) => {
    // One sync at a time per account, so two devices can't deadlock on shared projects.
    await tx`SELECT 1 FROM accounts WHERE id = ${account} FOR UPDATE`;

    const [bound] = await tx<{ device_id: string | null }[]>`
      SELECT device_id FROM device_tokens WHERE id = ${token} AND account_id = ${account} FOR UPDATE`;
    if (!bound) throw new Conflict("unauthorized", "This computer is not signed in. Run ionic login.");

    const [device] = await tx<{ id: string }[]>`
      INSERT INTO devices (account_id, uid, name) VALUES (${account}, ${body.device.id}, ${body.device.name})
      ON CONFLICT (account_id, uid) DO UPDATE SET name = excluded.name, last_sync_at = now()
      RETURNING id`;
    const deviceId = device!.id;

    if (bound.device_id && bound.device_id !== deviceId) {
      throw new Conflict("device_mismatch", "This sign-in belongs to another device id. Run ionic login again.");
    }
    if (!bound.device_id) {
      // Signing in again on the same computer replaces its old token.
      await tx`DELETE FROM device_tokens WHERE account_id = ${account} AND device_id = ${deviceId} AND id <> ${token}`;
      await tx`UPDATE device_tokens SET device_id = ${deviceId} WHERE id = ${token} AND account_id = ${account}`;
    }

    const names = new Map<string, string>();
    for (const hour of body.hours) for (const project of hour.projects) names.set(project.key, project.name);
    const ids = new Map<string, string>();
    for (const part of chunks([...names].map(([key, name]) => ({ account_id: account, key, name })))) {
      const rows = await tx<{ id: string; key: string }[]>`
        INSERT INTO projects ${tx(part)}
        ON CONFLICT (account_id, key) DO UPDATE SET name = excluded.name
        RETURNING id, key`;
      for (const row of rows) ids.set(row.key, row.id);
    }

    if (body.hours.length > 0) {
      const numbers = body.hours.map((hour) => hour.hour);
      await tx`DELETE FROM hours WHERE account_id = ${account} AND device_id = ${deviceId} AND hour = ANY(${numbers}::int[])`;
      const rows = body.hours.flatMap((hour) =>
        hour.projects.map((project) => ({
          account_id: account,
          hour: hour.hour,
          device_id: deviceId,
          project_id: ids.get(project.key)!,
          rules: hour.rules,
          you: packed(project.you),
          agent: packed(project.agent),
        })),
      );
      for (const part of chunks(rows.filter((row) => row.you.length + row.agent.length > 0))) {
        await tx`INSERT INTO hours ${tx(part)}`;
      }
    }

    for (const part of chunks(body.seals)) {
      const rows = part.map((seal) => ({
        account_id: account,
        device_id: deviceId,
        seq: seal.seq,
        root: Buffer.from(seal.root, "hex"),
        count: seal.count,
        sealed_at: new Date(seal.sealed_at * 1000),
      }));
      await tx`INSERT INTO seals ${tx(rows)} ON CONFLICT DO NOTHING`;
      const stored = await tx<{ seq: string; root: Buffer }[]>`
        SELECT seq, root FROM seals
        WHERE account_id = ${account} AND device_id = ${deviceId} AND seq = ANY(${part.map((seal) => seal.seq)}::bigint[])`;
      const roots = new Map(stored.map((row) => [Number(row.seq), row.root.toString("hex")]));
      for (const seal of part) {
        if (roots.get(seal.seq) !== seal.root) {
          throw new Conflict("seal_conflict", `Seal ${seal.seq} was already recorded with a different root.`);
        }
      }
    }

    // Days follow the person, not a server in a rack. A device that saw no one doesn't move them,
    // and a machine left on UTC never replaces a real timezone.
    const sawYou = body.hours.some((hour) => hour.projects.some((project) => popcount(project.you) > 0));
    await tx`
      UPDATE accounts SET last_sync_at = now(),
        tz = CASE WHEN tz IS NULL OR ${sawYou && !isUtc(body.tz)} THEN ${body.tz} ELSE tz END
      WHERE id = ${account}`;
  });
}

/** Merged hours that touch the slices in `[from, to)`. Projects are keyed by their database id. */
export async function loadHours(sql: SQL, account: string, from: number, to: number): Promise<MergedHour[]> {
  const first = Math.floor(from / SLICES_PER_HOUR);
  const last = Math.floor((to - 1) / SLICES_PER_HOUR);
  const rows = await sql<Upload[]>`
    SELECT h.hour, d.uid::text AS device, h.project_id::text AS project, p.key = '' AS unnamed, h.you, h.agent
    FROM hours h JOIN devices d ON d.account_id = h.account_id AND d.id = h.device_id
    JOIN projects p ON p.account_id = h.account_id AND p.id = h.project_id
    WHERE h.account_id = ${account} AND h.hour BETWEEN ${first} AND ${last}`;
  return mergeHours(rows);
}

export async function loadProjects(sql: SQL, account: string): Promise<Map<string, Project>> {
  const rows = await sql<Project[]>`SELECT id::text, key, name, published FROM projects WHERE account_id = ${account}`;
  return new Map(rows.map((row) => [row.id, row]));
}

export const projectName = (project: Pick<Project, "key" | "name"> | undefined): string =>
  !project || project.key === "" ? "No project" : project.name || "Untitled";

export const PROFILE_WEEKS = 12;

export interface DayTotals extends Totals {
  day: string;
}

export interface ProfileStats {
  days: DayTotals[];
  /** Newest first. */
  weeks: (DayTotals & { partial: boolean })[];
  projects: ProjectTotals[];
}

/** Daily and weekly totals for the last 12 weeks, ending with the current one. */
export function profileStats(hours: MergedHour[], tz: string, now = today(tz)): ProfileStats {
  const first = addDays(weekStart(now), -7 * (PROFILE_WEEKS - 1));
  const days: DayTotals[] = [];
  const weeks: ProfileStats["weeks"] = [];
  // Each hour is only scanned for the day or two it can touch.
  let cursor = 0;
  for (let i = 0; i < PROFILE_WEEKS * 7; i++) {
    const day = addDays(first, i);
    const from = dayStart(day, tz);
    const to = dayStart(addDays(day, 1), tz);
    while (cursor < hours.length && (hours[cursor]!.hour + 1) * SLICES_PER_HOUR <= from) cursor++;
    let end = cursor;
    while (end < hours.length && hours[end]!.hour * SLICES_PER_HOUR < to) end++;
    const sum = totals(hours.slice(cursor, end), from, to);
    if (day <= now) days.push({ day, ...sum });
    if (i % 7 === 0) weeks.unshift({ day, you: 0, agent: 0, alone: 0, partial: day === weekStart(now) });
    const week = weeks[0]!;
    week.you += sum.you;
    week.agent += sum.agent;
    week.alone += sum.alone;
  }
  const all = projectTotals(hours, dayStart(first, tz), dayStart(addDays(now, 1), tz));
  return { days, weeks, projects: all };
}

/** Remembers public totals for a minute, so a shared link can't make the server recount on every view. */
export class ProfileCache {
  #entries = new Map<string, { until: number; stats: Promise<ProfileStats> }>();

  constructor(private readonly sql: SQL) {}

  get(account: string, tz: string): Promise<ProfileStats> {
    const now = Date.now();
    const entry = this.#entries.get(account);
    if (entry && entry.until > now) return entry.stats;
    const stats = this.#load(account, tz);
    stats.catch(() => this.#entries.delete(account));
    this.#entries.delete(account);
    this.#entries.set(account, { until: now + 60_000, stats });
    if (this.#entries.size > 500) this.#entries.delete(this.#entries.keys().next().value!);
    return stats;
  }

  forget(account: string): void {
    this.#entries.delete(account);
  }

  async #load(account: string, tz: string): Promise<ProfileStats> {
    const day = today(tz);
    const first = addDays(weekStart(day), -7 * (PROFILE_WEEKS - 1));
    const hours = await loadHours(this.sql, account, dayStart(first, tz), dayStart(addDays(day, 1), tz));
    return profileStats(hours, tz, day);
  }
}

/** Everything held about an account, as plain JSON. */
export async function exportAccount(sql: SQL, account: string) {
  const [profile] = await sql`
    SELECT handle, public, subject AS navauth_id, tz AS timezone, age_confirmed_at, last_sync_at, created_at
    FROM accounts WHERE id = ${account}`;
  const devices = await sql`SELECT uid::text AS id, name, last_sync_at FROM devices WHERE account_id = ${account} ORDER BY id`;
  const signIns = await sql`SELECT name, created_at FROM device_tokens WHERE account_id = ${account} ORDER BY id`;
  const projects = await sql`SELECT key, name, published FROM projects WHERE account_id = ${account} ORDER BY id`;
  const hours = await sql<{ you: Buffer; agent: Buffer }[]>`
    SELECT h.hour, h.rules, d.uid::text AS device, p.key AS project, h.you, h.agent
    FROM hours h
    JOIN devices d ON d.account_id = h.account_id AND d.id = h.device_id
    JOIN projects p ON p.account_id = h.account_id AND p.id = h.project_id
    WHERE h.account_id = ${account} ORDER BY h.hour, h.device_id, h.project_id`;
  const seals = await sql`
    SELECT d.uid::text AS device, s.seq::text, encode(s.root, 'hex') AS root, s.count, s.sealed_at, s.received_at
    FROM seals s JOIN devices d ON d.account_id = s.account_id AND d.id = s.device_id
    WHERE s.account_id = ${account} ORDER BY s.device_id, s.seq`;
  const text = (mask: Buffer) => (mask.length === MASK_BYTES ? mask.toString("base64") : Buffer.alloc(MASK_BYTES).toString("base64"));
  return {
    format: "ionic-web-export-1",
    note: "you and agent are base64 masks of 360 ten-second slices per hour, least significant bit first. hour is Unix seconds / 3600.",
    account: profile,
    devices,
    signed_in_devices: signIns,
    projects,
    hours: hours.map((row) => ({ ...row, you: text(row.you), agent: text(row.agent) })),
    seals,
  };
}

export async function deleteAccount(sql: SQL, account: string): Promise<void> {
  await sql.begin(async (tx) => {
    // The two big tables first, so the cascades below find nothing left to scan.
    await tx`DELETE FROM hours WHERE account_id = ${account}`;
    await tx`DELETE FROM seals WHERE account_id = ${account}`;
    await tx`DELETE FROM accounts WHERE id = ${account}`;
  });
}
