import { createHash, randomBytes, timingSafeEqual } from "node:crypto";

export const sha256 = (text: string): Buffer => createHash("sha256").update(text).digest();

/** 256 random bits. Only its SHA-256 is ever stored. */
export const newSecret = (): string => randomBytes(32).toString("base64url");

export const sameText = (a: string, b: string): boolean => timingSafeEqual(sha256(a), sha256(b));

/** The form token for a session. One-way, so a leaked form can't reveal the cookie. */
export const csrfFor = (session: string): string => createHash("sha256").update(`csrf:${session}`).digest("base64url");

// No vowels or look-alikes, so codes are easy to read out and never spell a word.
const CODE_LETTERS = "BCDFGHJKLMNPQRSTVWXZ";

export function newUserCode(): string {
  let code = "";
  while (code.length < 8) {
    const byte = randomBytes(1)[0]!;
    if (byte < 240) code += CODE_LETTERS[byte % 20];
  }
  return `${code.slice(0, 4)}-${code.slice(4)}`;
}

/** Accepts a code however it was typed. Returns `XXXX-XXXX` or null. */
export function readUserCode(text: string | undefined): string | null {
  const code = (text ?? "").slice(0, 32).toUpperCase().replace(/[\s-]/g, "");
  return code.length === 8 && [...code].every((c) => CODE_LETTERS.includes(c)) ? `${code.slice(0, 4)}-${code.slice(4)}` : null;
}

/** Removes control characters and text-direction overrides from names other people chose. */
export const cleanName = (text: string): string =>
  text
    .toWellFormed()
    .replace(/[\p{Cc}\u2028\u2029\u200e\u200f\u202a-\u202e\u2066-\u2069]/gu, "")
    .trim();

/** Fixed-window limiter in memory. One server instance is assumed. */
export class RateLimiter {
  #hits = new Map<string, { count: number; until: number }>();

  /** Counts one attempt. Returns false once `max` in `seconds` is passed. */
  take(key: string, max: number, seconds: number): boolean {
    const now = Date.now();
    const hit = this.#hits.get(key);
    if (hit && hit.until > now) return ++hit.count <= max;
    if (this.#hits.size > 50_000) this.sweep(now);
    this.#hits.set(key, { count: 1, until: now + seconds * 1000 });
    return true;
  }

  sweep(now = Date.now()): void {
    for (const [key, hit] of this.#hits) if (hit.until <= now) this.#hits.delete(key);
  }
}

/** One key per IPv4 address or IPv6 /64, which is what one customer usually gets. */
export function addressKey(address: string): string {
  const mapped = address.replace(/^::ffff:(?=\d+\.)/i, "");
  if (!mapped.includes(":")) return mapped;
  const [head = "", tail] = mapped.split("::");
  const left = head ? head.split(":") : [];
  const right = tail ? tail.split(":") : [];
  const full = tail === undefined ? left : [...left, ...Array(Math.max(0, 8 - left.length - right.length)).fill("0"), ...right];
  return full.slice(0, 4).join(":").toLowerCase();
}
