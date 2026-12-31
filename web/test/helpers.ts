import type { SQL } from "bun";
import { type AppEnv, createApp } from "../src/app.tsx";
import { loadConfig } from "../src/config.ts";
import { connect, migrate } from "../src/db.ts";
import { emptyMask, encodeMask, setBit } from "../src/masks.ts";
import { RateLimiter } from "../src/security.ts";

const NAME = "ionic_test";

/** Tests own the `ionic_test` database and never touch the one in DATABASE_URL. */
export async function testDatabase(): Promise<SQL> {
  const url = new URL(process.env.TEST_DATABASE_URL ?? process.env.DATABASE_URL ?? "");
  const admin = connect(url.href, 1);
  await admin.unsafe(`DROP DATABASE IF EXISTS ${NAME} WITH (FORCE)`);
  await admin.unsafe(`CREATE DATABASE ${NAME}`);
  await admin.close();
  url.pathname = `/${NAME}`;
  const sql = connect(url.href, 5);
  await migrate(sql);
  return sql;
}

export const ORIGIN = "http://127.0.0.1:3999";
const BASE = { APP_URL: ORIGIN, DATABASE_URL: "unused", GITHUB_CLIENT_ID: "client", GITHUB_CLIENT_SECRET: "secret" };

export function makeApp(sql: SQL, env: Record<string, string> = {}, request?: typeof fetch) {
  const config = loadConfig({ ...BASE, NODE_ENV: "test", DEV_LOGIN: "1", ...env });
  return createApp({ config, sql, request, limiter: new RateLimiter() });
}
export type App = ReturnType<typeof makeApp>;

/** A tiny browser: keeps cookies and sends forms the way a real one does. */
export class Browser {
  cookies = new Map<string, string>();

  constructor(
    readonly app: App,
    readonly env: AppEnv["Bindings"] = { ip: "10.0.0.1" },
    readonly origin = ORIGIN,
  ) {}

  async send(path: string, init: RequestInit = {}): Promise<Response> {
    const headers = new Headers(init.headers);
    if (this.cookies.size) headers.set("Cookie", [...this.cookies].map(([k, v]) => `${k}=${v}`).join("; "));
    const response = await this.app.request(path, { ...init, headers }, this.env);
    for (const line of response.headers.getSetCookie()) {
      const [pair = ""] = line.split(";");
      const at = pair.indexOf("=");
      if (/max-age=0/i.test(line)) this.cookies.delete(pair.slice(0, at));
      else this.cookies.set(pair.slice(0, at), pair.slice(at + 1));
    }
    return response;
  }

  get = (path: string) => this.send(path);
  text = async (path: string) => (await this.send(path)).text();

  async csrf(): Promise<string> {
    const html = await this.text("/");
    return /name="csrf" value="([^"]+)"/.exec(html)?.[1] ?? "";
  }

  async post(path: string, fields: Record<string, string> = {}, options: { csrf?: string; origin?: string | null } = {}) {
    const body = new URLSearchParams({ csrf: options.csrf ?? (await this.csrf()), ...fields });
    const headers: Record<string, string> = {};
    const origin = options.origin === undefined ? this.origin : options.origin;
    if (origin) headers.Origin = origin;
    return this.send(path, { method: "POST", body, headers });
  }

  /** Signs in and finishes sign-up. */
  async join(name: string, isPublic = true): Promise<this> {
    await this.post("/auth/dev", { name });
    await this.post("/welcome", { handle: name, age: "1", ...(isPublic ? { public: "1" } : {}) });
    return this;
  }

  /** Runs the whole `ionic login` flow and returns the device token. */
  async device(name = "laptop"): Promise<string> {
    const started = await api(this.app, "POST", "/api/device/start", { device_name: name });
    await this.post("/link", { code: started.body.user_code, decision: "approve" });
    return (await api(this.app, "POST", "/api/device/poll", { device_code: started.body.device_code })).body.token;
  }
}

// biome-ignore lint: responses are checked field by field in the tests
export async function api(app: App, method: string, path: string, body?: unknown, token?: string, ip = "10.0.0.2"): Promise<{ status: number; body: any }> {
  const headers: Record<string, string> = { "Content-Type": "application/json" };
  if (token) headers.Authorization = `Bearer ${token}`;
  const init = { method, headers, ...(body === undefined ? {} : { body: typeof body === "string" ? body : JSON.stringify(body) }) };
  const response = await app.request(path, init, { ip });
  return { status: response.status, body: await response.json() };
}

export function bits(...ranges: [number, number][]): string {
  const mask = emptyMask();
  for (const [start, end] of ranges) for (let i = start; i < end; i++) setBit(mask, i);
  return encodeMask(mask);
}

export const LAPTOP = "11111111-1111-4111-8111-111111111111";
export const SERVER = "22222222-2222-4222-8222-222222222222";
export const key = (letter: string) => letter.repeat(64);

export const syncOf = (device: string, hours: unknown[] = [], extra: object = {}) => ({
  device: { id: device, name: device === LAPTOP ? "laptop" : "server" },
  tz: "UTC",
  hours,
  seals: [],
  ...extra,
});
