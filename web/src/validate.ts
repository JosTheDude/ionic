import { validTimeZone } from "./days.ts";
import { decodeMask } from "./masks.ts";
import { cleanName } from "./security.ts";
import type { SyncBody } from "./store.ts";

/** Turns untrusted JSON into typed values, or says exactly what is wrong. */
export class Invalid extends Error {
  constructor(
    message: string,
    readonly code = "invalid_request",
  ) {
    super(message);
  }
}

export const MAX_HOURS = 200;
const MAX_NAME = 255;
const UUID = /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/;
const HEX64 = /^[0-9a-f]{64}$/;

const isObject = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null && !Array.isArray(value);

function object(value: unknown, at: string): Record<string, unknown> {
  if (!isObject(value)) throw new Invalid(`${at} must be an object.`);
  return value;
}

function list(value: unknown, at: string, max = Infinity): unknown[] {
  if (!Array.isArray(value)) throw new Invalid(`${at} must be a list.`);
  if (value.length > max) throw new Invalid(`${at} can hold at most ${max} items.`);
  return value;
}

function integer(value: unknown, at: string, min: number, max: number): number {
  if (typeof value !== "number" || !Number.isInteger(value) || value < min || value > max) {
    throw new Invalid(`${at} must be a whole number from ${min} to ${max}.`);
  }
  return value;
}

function name(value: unknown, at: string): string {
  if (typeof value !== "string" || value.length > MAX_NAME) throw new Invalid(`${at} must be text of at most ${MAX_NAME} characters.`);
  return cleanName(value);
}

export function deviceName(value: unknown, at = "device_name"): string {
  const text = name(value, at);
  if (!text) throw new Invalid(`${at} must not be empty.`);
  return text;
}

export function deviceCode(body: unknown): string {
  const code = object(body, "The body").device_code;
  if (typeof code !== "string" || code.length > 128) throw new Invalid("device_code must be text.");
  return code;
}

export const startRequest = (body: unknown): string => deviceName(object(body, "The body").device_name);

export function syncBody(input: unknown, nowHour = Math.floor(Date.now() / 3_600_000)): SyncBody {
  const body = object(input, "The body");
  const device = object(body.device, "device");
  if (typeof device.id !== "string" || !UUID.test(device.id.toLowerCase())) throw new Invalid("device.id must be a UUID.");
  if (!validTimeZone(body.tz)) throw new Invalid("tz must be an IANA timezone, such as Europe/London.");

  const seenHours = new Set<number>();
  const hours = list(body.hours, "hours", MAX_HOURS).map((item, i) => {
    const at = `hours[${i}]`;
    const row = object(item, at);
    const hour = integer(row.hour, `${at}.hour`, 0, 2_000_000);
    if (hour > nowHour + 1) throw new Invalid(`${at}.hour is in the future. Check this computer's clock.`, "hour_in_future");
    if (seenHours.has(hour)) throw new Invalid(`${at}.hour appears twice.`);
    seenHours.add(hour);

    const seenKeys = new Set<string>();
    const projects = list(row.projects, `${at}.projects`, 360).map((entry, j) => {
      const where = `${at}.projects[${j}]`;
      const project = object(entry, where);
      const key = project.key;
      if (typeof key !== "string" || (key !== "" && !HEX64.test(key))) {
        throw new Invalid(`${where}.key must be 64 lowercase hex characters, or empty.`);
      }
      if (seenKeys.has(key)) throw new Invalid(`${where}.key appears twice.`);
      seenKeys.add(key);
      const you = decodeMask(project.you);
      const agent = decodeMask(project.agent);
      if (!you || !agent) throw new Invalid(`${where} needs you and agent as 45 bytes of base64.`);
      return { key, name: key === "" ? "" : name(project.name, `${where}.name`), you, agent };
    });
    return { hour, rules: integer(row.rules, `${at}.rules`, 0, 32_767), projects };
  });

  const seals = list(body.seals, "seals").map((item, i) => {
    const at = `seals[${i}]`;
    const seal = object(item, at);
    if (typeof seal.root !== "string" || !HEX64.test(seal.root)) throw new Invalid(`${at}.root must be 64 lowercase hex characters.`);
    return {
      seq: integer(seal.seq, `${at}.seq`, 0, Number.MAX_SAFE_INTEGER),
      root: seal.root,
      count: integer(seal.count, `${at}.count`, 0, 2_147_483_647),
      sealed_at: integer(seal.sealed_at, `${at}.sealed_at`, 0, 4_102_444_800),
    };
  });

  return { device: { id: device.id.toLowerCase(), name: deviceName(device.name, "device.name") }, tz: body.tz, hours, seals };
}

/** Lowercase letters, digits and inner dashes, 2 to 39 characters. Returns null if it can't be a handle. */
export function readHandle(value: string): string | null {
  const handle = value.trim().toLowerCase();
  return /^[a-z0-9][a-z0-9-]{0,37}[a-z0-9]$/.test(handle) ? handle : null;
}

export const RESERVED_HANDLES = new Set(["ionic", "admin", "administrator", "support", "help", "security", "staff", "official", "moderator"]);
