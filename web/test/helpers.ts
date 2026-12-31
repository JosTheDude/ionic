import type { SQL } from "bun";
import { exportJWK, generateKeyPair, SignJWT, UnsecuredJWT } from "jose";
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

export const ISSUER = "https://navauth.test";
export const ORIGIN = "http://127.0.0.1:3999";
const BASE = { APP_URL: ORIGIN, DATABASE_URL: "unused", NAVAUTH_ISSUER: ISSUER, NAVAUTH_CLIENT_ID: "client", NAVAUTH_CLIENT_SECRET: "secret" };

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

export interface FakeOptions {
  strangeKey?: boolean;
  unsigned?: boolean;
  /** What the token endpoint answers instead of a token. */
  token?: () => Response;
  discovery?: Record<string, string>;
}

/** Stands in for Navauth: discovery, keys and a token endpoint that signs whatever claims a test wants. */
export async function fakeNavauth(claims: Record<string, unknown>, options: FakeOptions = {}) {
  const [real, other] = await Promise.all([generateKeyPair("EdDSA"), generateKeyPair("EdDSA")]);
  const jwk = { ...(await exportJWK(real.publicKey)), kid: "k1", alg: "EdDSA" };
  const grants: { body: URLSearchParams; authorization: string | null }[] = [];
  let nonce = "";

  const idToken = async () => {
    const now = Math.floor(Date.now() / 1000);
    const payload = { iss: ISSUER, aud: "client", iat: now, exp: now + 300, nonce, ...claims };
    if (options.unsigned) return new UnsecuredJWT(payload).encode();
    return new SignJWT(payload).setProtectedHeader({ alg: "EdDSA", kid: "k1" }).sign((options.strangeKey ? other : real).privateKey);
  };

  const request = (async (url: string | URL, init?: RequestInit) => {
    switch (String(url)) {
      case `${ISSUER}/.well-known/openid-configuration`:
        return Response.json({
          issuer: ISSUER,
          authorization_endpoint: `${ISSUER}/authorize`,
          token_endpoint: `${ISSUER}/token`,
          jwks_uri: `${ISSUER}/jwks`,
          ...options.discovery,
        });
      case `${ISSUER}/jwks`:
        return Response.json({ keys: [jwk] });
      case `${ISSUER}/token`:
        grants.push({ body: new URLSearchParams(String(init?.body)), authorization: new Headers(init?.headers).get("Authorization") });
        if (options.token) return options.token();
        return Response.json({ access_token: "secret", id_token: await idToken() });
      default:
        throw new Error(`unexpected request to ${String(url)}`);
    }
  }) as typeof fetch;

  /** The path Navauth would send the browser back to. */
  const answer = (away: URL): string => {
    nonce = away.searchParams.get("nonce")!;
    return `/oauth/navauth/callback?${new URLSearchParams({ code: "abc", state: away.searchParams.get("state")!, iss: ISSUER })}`;
  };
  const visit = async (browser: Browser) => answer(new URL((await browser.get("/oauth/navauth")).headers.get("Location")!));
  return { request, grants, answer, visit };
}
