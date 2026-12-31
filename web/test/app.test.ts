import type { SQL } from "bun";
import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { loadConfig } from "../src/config.ts";
import { sha256 } from "../src/security.ts";
import { applySync, loadHours } from "../src/store.ts";
import { popcount } from "../src/masks.ts";
import { totals } from "../src/merge.ts";
import { api, type App, bits, Browser, fakeNavauth, type FakeOptions, ISSUER, key, LAPTOP, makeApp, ORIGIN, SERVER, syncOf, testDatabase } from "./helpers.ts";

let sql: SQL;
let app: App;
beforeAll(async () => {
  sql = await testDatabase();
  app = makeApp(sql);
});
afterAll(() => sql.close());

const HOUR = Math.floor(Date.now() / 3_600_000) - 1;
const accountId = async (handle: string) => (await sql`SELECT id::text FROM accounts WHERE handle = ${handle}`)[0].id as string;
const user = (name: string, isPublic = true, on: App = app) => new Browser(on).join(name, isPublic);

describe("configuration", () => {
  test("public addresses require production and dev login binds locally", () => {
    expect(() => loadConfig({APP_URL:"https://public.example", DATABASE_URL:"x"})).toThrow("production");
    expect(() => loadConfig({APP_URL:ORIGIN,HOST:"0.0.0.0",DEV_LOGIN:"1",DATABASE_URL:"x"})).toThrow("DEV_LOGIN");
  });
  const production = {
    NODE_ENV: "production",
    APP_URL: "https://ionic.barnav.pizza",
    DATABASE_URL: "x",
    NAVAUTH_CLIENT_ID: "a",
    NAVAUTH_CLIENT_SECRET: "b",
  };
  test("development sign-in can't exist in production", async () => {
    expect(() => loadConfig({ ...production, DEV_LOGIN: "1" })).toThrow("DEV_LOGIN");
    expect(() => loadConfig({ ...production, NODE_ENV: undefined, DEV_LOGIN: "1" })).toThrow("local address");
    const live = makeApp(sql, { ...production, DEV_LOGIN: "" });
    const browser = new Browser(live, { ip: "1.1.1.1" }, "https://ionic.barnav.pizza");
    expect((await browser.post("/auth/dev", { name: "sneaky" })).status).toBe(404);
    expect(await browser.text("/login")).not.toContain("/auth/dev");
  });
  test("production needs https and Navauth keys", () => {
    expect(() => loadConfig({ ...production, APP_URL: "http://ionic.example" })).toThrow("https");
    expect(() => loadConfig({ ...production, NAVAUTH_CLIENT_SECRET: "" })).toThrow("NAVAUTH");
    expect(() => loadConfig({ ...production, NAVAUTH_ISSUER: "http://127.0.0.1:1" })).toThrow("https");
  });
});

describe("pages", () => {
  test("public pages answer with a strict policy", async () => {
    for (const path of ["/", "/login"]) {
      const response = await app.request(path);
      expect(response.status).toBe(200);
      const policy = response.headers.get("Content-Security-Policy")!;
      expect(policy).toContain("default-src 'none'");
      expect(policy).not.toContain("unsafe");
      const html = await response.text();
      expect(html).not.toMatch(/\sstyle="|<script>|\son\w+="/);
    }
  });
  test("health, assets, errors", async () => {
    expect(await (await app.request("/healthz")).json()).toEqual({ ok: true });
    const css = /href="(\/assets\/app\.css[^"]+)"/.exec(await (await app.request("/")).text())![1]!;
    const file = await app.request(css);
    expect(file.headers.get("Cache-Control")).toContain("immutable");
    for (const path of ["/assets/..%2f..%2fpackage.json", "/assets/nope", "/nope"]) expect((await app.request(path)).status).toBe(404);
    expect((await api(app, "GET", "/api/nope")).body.error.code).toBe("not_found");
  });
  test("installer downloads redirect only to known file names", async () => {
    const ok = await app.request("/releases/latest/ionic-x86_64-unknown-linux-musl.tar.gz");
    expect(ok.status).toBe(302);
    expect(ok.headers.get("Location")).toEndWith("/releases/latest/download/ionic-x86_64-unknown-linux-musl.tar.gz");
    expect((await app.request("/releases/latest/SHA256SUMS")).status).toBe(302);
    for (const bad of ["..%2f..%2fevil", "ionic.exe", "ionic-a.tar.gz%0d%0aX:1"]) {
      expect((await app.request(`/releases/latest/${bad}`)).status).toBe(404);
    }
  });

  test("signed-out visitors are sent to sign in", async () => {
    for (const path of ["/app", "/settings", "/settings/export", "/welcome"]) {
      const response = await app.request(path);
      expect([response.status, response.headers.get("Location")]).toEqual([303, "/login"]);
    }
    expect((await app.request("/app/events")).status).toBe(401);
  });
});

describe("Navauth sign-in", () => {
  const signedIn = (browser: Browser) => browser.cookies.has("ionic_session");

  test("uses state, nonce and PKCE, and keeps no token", async () => {
    const navauth = await fakeNavauth({ sub: "person-1", name: "Octo-Cat" });
    const browser = new Browser(makeApp(sql, {}, navauth.request));
    const away = new URL((await browser.get("/oauth/navauth")).headers.get("Location")!);
    expect(away.origin + away.pathname).toBe(`${ISSUER}/authorize`);
    expect(away.searchParams.get("code_challenge_method")).toBe("S256");
    expect(away.searchParams.get("scope")).toBe("openid profile");
    expect(away.searchParams.get("redirect_uri")).toBe(`${ORIGIN}/oauth/navauth/callback`);

    const back = await browser.get(navauth.answer(away));
    expect(back.headers.get("Location")).toBe("/welcome");
    const cookie = back.headers.getSetCookie().find((line) => line.startsWith("ionic_session"))!;
    expect(cookie).toContain("HttpOnly");
    expect(cookie).toContain("SameSite=Lax");

    const [grant] = navauth.grants;
    expect(sha256(grant!.body.get("code_verifier")!).toString("base64url")).toBe(away.searchParams.get("code_challenge")!);
    expect(grant!.authorization).toBe(`Basic ${btoa("client:secret")}`);
    expect(await browser.text("/welcome")).toContain('value="octo-cat"');

    const [session] = await sql`SELECT token_hash FROM sessions s JOIN accounts a ON a.id = s.account_id WHERE a.subject = 'person-1'`;
    expect(session.token_hash.equals(sha256(browser.cookies.get("ionic_session")!))).toBe(true);

    await browser.post("/welcome", { handle: "octo-cat", age: "1" });
    expect((await sql`SELECT suggested_handle FROM accounts WHERE subject = 'person-1'`)[0].suggested_handle).toBeNull();
    // The same person comes back to the same account.
    const again = new Browser(makeApp(sql, {}, navauth.request));
    expect((await again.get(await navauth.visit(again))).headers.get("Location")).toBe("/app");
  });

  test("refuses a callback this browser did not start, or that Navauth did not send", async () => {
    const navauth = await fakeNavauth({ sub: "person-2" });
    const browser = new Browser(makeApp(sql, {}, navauth.request));
    const callback = "/oauth/navauth/callback?code=abc&state=made-up";
    expect((await browser.get(`${callback}&iss=${ISSUER}`)).status).toBe(400);
    await browser.get("/oauth/navauth");
    expect((await browser.get(`${callback}&iss=${ISSUER}`)).status).toBe(400);
    for (const iss of [null, "https://evil.example"]) {
      const answer = new URL(await navauth.visit(browser), ORIGIN);
      if (iss) answer.searchParams.set("iss", iss);
      else answer.searchParams.delete("iss");
      expect((await browser.get(answer.pathname + answer.search)).status).toBe(400);
    }
    expect(navauth.grants).toEqual([]);
  });

  test("an answer works once", async () => {
    const navauth = await fakeNavauth({ sub: "person-3" });
    const browser = new Browser(makeApp(sql, {}, navauth.request));
    const answer = await navauth.visit(browser);
    expect((await browser.get(answer)).status).toBe(303);
    expect((await browser.get(answer)).status).toBe(400);
    expect(navauth.grants).toHaveLength(1);
  });

  test("changing your mind goes back to the sign-in page", async () => {
    const navauth = await fakeNavauth({ sub: "person-4" });
    const browser = new Browser(makeApp(sql, {}, navauth.request));
    const answer = (await navauth.visit(browser)).replace(/code=[^&]+/, "error=access_denied");
    expect((await browser.get(answer)).headers.get("Location")).toBe("/login");
    expect(signedIn(browser)).toBe(false);
  });

  test("a stray callback does not cancel a sign-in under way", async () => {
    const navauth = await fakeNavauth({ sub: "person-7" });
    const browser = new Browser(makeApp(sql, {}, navauth.request));
    const answer = await navauth.visit(browser);
    expect((await browser.get(`/oauth/navauth/callback?code=x&state=junk&iss=${ISSUER}`)).status).toBe(400);
    expect((await browser.get(answer)).headers.get("Location")).toBe("/welcome");
  });

  test("a made-up cookie never reaches Navauth", async () => {
    const navauth = await fakeNavauth({ sub: "person-8" });
    const browser = new Browser(makeApp(sql, {}, navauth.request));
    for (const cookie of ["s.n.v", "s.n.v.x"]) {
      browser.cookies.set("ionic_oauth", cookie);
      expect((await browser.get(`/oauth/navauth/callback?code=x&state=s&iss=${ISSUER}`)).status).toBe(400);
    }
    expect(navauth.grants).toEqual([]);
  });

  test("says so when Navauth is busy, refuses, or answers nonsense", async () => {
    const answers: [number, FakeOptions, string?][] = [
      [503, { token: () => new Response("slow down", { status: 429 }) }],
      [502, { token: () => new Response("secrettoken=abc") }],
      [502, {}, "error=invalid_scope"],
    ];
    for (const [status, options, error] of answers) {
      const navauth = await fakeNavauth({ sub: "person-9" }, options);
      const browser = new Browser(makeApp(sql, {}, navauth.request));
      const answer = await navauth.visit(browser);
      expect((await browser.get(error ? answer.replace(/code=[^&]+/, error) : answer)).status).toBe(status);
      expect(signedIn(browser)).toBe(false);
    }
  });

  const past = Math.floor(Date.now() / 1000) - 7200;
  const bad: [string, Record<string, unknown>, FakeOptions?][] = [
    ["another issuer", { iss: "https://evil.example" }],
    ["another app", { aud: "someone-else" }],
    ["another app in azp", { azp: "someone-else" }],
    ["several apps and no azp", { aud: ["client", "someone-else"] }],
    ["the wrong nonce", { nonce: "made-up" }],
    ["no nonce", { nonce: undefined }],
    ["no subject", { sub: undefined }],
    ["a development subject", { sub: "dev:demo" }],
    ["an expired token", { iat: past, exp: past + 60 }],
    ["an old token", { iat: past }],
    ["a key Navauth does not publish", {}, { strangeKey: true }],
    ["an unsigned token", {}, { unsigned: true }],
    ["a token endpoint elsewhere", {}, { discovery: { token_endpoint: "https://evil.example/token" } }],
    ["discovery for another issuer", {}, { discovery: { issuer: "https://evil.example" } }],
  ];
  for (const [name, claims, options] of bad) {
    test(`signs nobody in for ${name}`, async () => {
      const navauth = await fakeNavauth({ sub: "person-5", ...claims }, options);
      const browser = new Browser(makeApp(sql, {}, navauth.request));
      const start = await browser.get("/oauth/navauth");
      const end = start.status === 303 ? await browser.get(navauth.answer(new URL(start.headers.get("Location")!))) : start;
      expect(end.status).toBe(502);
      expect(signedIn(browser)).toBe(false);
      expect(await sql`SELECT 1 FROM accounts WHERE subject = 'person-5'`).toHaveLength(0);
    });
  }

  test("production cookies are Secure and host-only", async () => {
    const origin = "https://ionic.barnav.pizza";
    const navauth = await fakeNavauth({ sub: "person-6" });
    const browser = new Browser(makeApp(sql, { NODE_ENV: "production", APP_URL: origin, DEV_LOGIN: "" }, navauth.request), {}, origin);
    const back = await browser.get(await navauth.visit(browser));
    const cookie = back.headers.getSetCookie().find((line) => line.startsWith("__Host-ionic_session"))!;
    expect(cookie).toContain("Secure");
    expect(back.headers.get("Strict-Transport-Security")).toBeTruthy();
  });
});

describe("sign-up", () => {
  test("nothing is public before the form is finished", async () => {
    const browser = new Browser(app);
    await browser.post("/auth/dev", { name: "newbie" });
    expect((await app.request("/@newbie")).status).toBe(404);
    expect((await browser.get("/app")).headers.get("Location")).toBe("/welcome");
    const page = await browser.text("/welcome");
    expect(page).toMatch(/name="public"[^>]*checked/);
    expect(page).toContain("What anyone can see");
    expect((await browser.post("/welcome", { handle: "newbie", public: "1" })).status).toBe(400);
    expect((await browser.post("/welcome", { handle: "no spaces", age: "1" })).status).toBe(400);
    expect((await browser.post("/welcome", { handle: "Admin", age: "1" })).status).toBe(400);
    expect((await app.request("/@newbie")).status).toBe(404);
    expect((await browser.post("/welcome", { handle: "NewBie", age: "1", public: "1" })).headers.get("Location")).toBe("/app");
    expect((await app.request("/@newbie")).status).toBe(200);
  });
  test("handles are unique", async () => {
    await user("taken");
    const other = new Browser(app);
    await other.post("/auth/dev", { name: "other" });
    const answer = await other.post("/welcome", { handle: "taken", age: "1" });
    expect(answer.status).toBe(400);
    expect(await answer.text()).toContain("That handle is taken.");
  });
  test("cancelling removes the unfinished account", async () => {
    const browser = new Browser(app);
    await browser.post("/auth/dev", { name: "leaver" });
    await browser.post("/welcome/cancel");
    expect(await sql`SELECT 1 FROM accounts WHERE subject = 'dev:leaver'`).toHaveLength(0);
  });
});

describe("forms", () => {
  test("need the session's token and our own origin", async () => {
    const mallory = await user("mallory");
    const victim = await user("victim");
    const forms: [string, Record<string, string>][] = [
      ["/settings/public", { public: "0" }],
      ["/settings/handle", { handle: "stolen" }],
      ["/settings/delete", { confirm: "victim" }],
      ["/logout", {}],
      ["/link", { code: "BCDF-GHJK", decision: "approve" }],
    ];
    for (const [path, fields] of forms) {
      expect((await victim.post(path, fields, { csrf: "" })).status).toBe(403);
      expect((await victim.post(path, fields, { csrf: await mallory.csrf() })).status).toBe(403);
      expect((await victim.post(path, fields, { origin: "https://evil.example" })).status).toBe(403);
      expect((await victim.post(path, fields, { origin: null })).status).toBe(403);
    }
    expect((await app.request("/@victim")).status).toBe(200);
    expect((await victim.get("/app")).status).toBe(200);
    expect((await new Browser(app).post("/auth/dev", { name: "victim" }, { origin: "https://evil.example" })).status).toBe(403);
  });
  test("signing out ends the session on the server", async () => {
    const browser = await user("signs-out");
    const copy = new Browser(app);
    copy.cookies = new Map(browser.cookies);
    await browser.post("/logout");
    expect((await copy.get("/app")).headers.get("Location")).toBe("/login");
  });
});

describe("connecting a computer", () => {
  test("follows the contract", async () => {
    const browser = await user("linker");
    const started = await api(app, "POST", "/api/device/start", { device_name: "<b>mac</b>" });
    expect(started.status).toBe(200);
    expect(started.body).toMatchObject({ interval: 3, expires_in: 600 });
    const { device_code, user_code, verify_url } = started.body;
    expect(verify_url).toBe(`${ORIGIN}/link?code=${user_code}`);
    expect(await api(app, "POST", "/api/device/poll", { device_code })).toEqual({ status: 202, body: { status: "pending" } });

    // Opening the page shows the request but approves nothing.
    const page = await browser.text(`/link?code=${user_code}`);
    expect(page).toContain("&lt;b&gt;mac&lt;/b&gt;");
    expect(page).toContain(user_code);
    expect((await api(app, "POST", "/api/device/poll", { device_code })).status).toBe(202);

    expect((await browser.post("/link", { code: user_code, decision: "approve" })).status).toBe(200);
    expect((await browser.post("/link", { code: user_code, decision: "approve" })).status).toBe(400);
    const polls = await Promise.all([1, 2, 3].map(() => api(app, "POST", "/api/device/poll", { device_code })));
    expect(polls.map((poll) => poll.status).sort()).toEqual([200, 410, 410]);
    const { token, handle } = polls.find((poll) => poll.status === 200)!.body;
    expect(handle).toBe("linker");
    for (const path of ["/settings", "/link", `/link?code=${user_code}`]) {
      expect(await browser.text(path)).toContain(`ionic login --server ${ORIGIN}`);
    }
    expect(token).toMatch(/^ion_/);
    expect(polls.find((poll) => poll.status === 410)!.body.error.code).toBe("expired");

    expect((await api(app, "GET", "/api/v1/me", undefined, token)).body).toEqual({ handle: "linker", public: true, url: `${ORIGIN}/@linker` });
    const [row] = await sql`SELECT token_hash FROM device_tokens WHERE account_id = ${await accountId("linker")}`;
    expect(row.token_hash.equals(sha256(token))).toBe(true);
    expect((await api(app, "DELETE", "/api/v1/device", undefined, token)).status).toBe(200);
    expect((await api(app, "GET", "/api/v1/me", undefined, token)).status).toBe(401);
  });
  test("declined and expired requests give no token", async () => {
    const browser = await user("decliner");
    const first = (await api(app, "POST", "/api/device/start", { device_name: "a" })).body;
    await browser.post("/link", { code: first.user_code, decision: "deny" });
    expect((await api(app, "POST", "/api/device/poll", { device_code: first.device_code })).status).toBe(410);
    const second = (await api(app, "POST", "/api/device/start", { device_name: "a" })).body;
    await sql`UPDATE device_links SET expires_at = now() - interval '1 second' WHERE user_code = ${second.user_code}`;
    expect((await browser.post("/link", { code: second.user_code, decision: "approve" })).status).toBe(400);
    expect((await api(app, "POST", "/api/device/poll", { device_code: second.device_code })).status).toBe(410);
  });
  test("guessing codes is cut off", async () => {
    const browser = await user("guesser");
    const statuses = [];
    for (let i = 0; i < 12; i++) statuses.push((await browser.get("/link?code=BCDF-GHJK")).status);
    expect(statuses.slice(0, 10).every((status) => status === 400)).toBe(true);
    expect(statuses.slice(10)).toEqual([429, 429]);
  });
  test("starting is limited per address, and a made-up forwarded address doesn't help", async () => {
    const direct = makeApp(sql);
    const start = (on: App, forwarded: string) =>
      on.request("/api/device/start", { method: "POST", body: '{"device_name":"a"}', headers: { "X-Forwarded-For": forwarded } }, { ip: "9.9.9.9" });
    let last = 0;
    for (let i = 0; i < 21; i++) last = (await start(direct, `8.8.8.${i}`)).status;
    expect(last).toBe(429);
    const proxied = makeApp(sql, { TRUST_PROXY: "1" });
    for (let i = 0; i < 21; i++) last = (await start(proxied, `8.8.8.${i}, 7.7.7.7`)).status;
    expect(last).toBe(429);
    expect((await start(proxied, "7.7.7.7, 8.8.8.8")).status).toBe(200);
  });
  test("a signed-out visitor returns to the code after signing in, and nowhere else", async () => {
    const { user_code } = (await api(app, "POST", "/api/device/start", { device_name: "a" })).body;
    const browser = new Browser(app);
    expect((await browser.get(`/link?code=${user_code}`)).headers.get("Location")).toBe("/login");
    await browser.post("/auth/dev", { name: "returns" });
    const done = await browser.post("/welcome", { handle: "returns", age: "1" });
    expect(done.headers.get("Location")).toBe(`/link?code=${user_code}`);
    const odd = new Browser(app);
    await odd.get("/link?code=https://evil.example");
    expect((await odd.post("/auth/dev", { name: "returns" })).headers.get("Location")).toBe("/app");
  });
});

describe("sync", () => {
  const project = (letter: string, you: string, agent = bits()) => ({ key: letter && key(letter), name: letter && `project-${letter}`, you, agent });
  const load = async (handle: string) => {
    const hours = await loadHours(sql, await accountId(handle), (HOUR - 10) * 360, (HOUR + 2) * 360);
    return { hours, sum: totals(hours, 0, 1e9) };
  };

  test("a named project wins overlapping slices even on the less active device", async () => {
    const isolated = makeApp(sql);
    const browser = await user("overlap", true, isolated);
    const laptop = await browser.device("laptop");
    const server = await browser.device("server");
    const one = syncOf(LAPTOP, [{ hour: HOUR, rules: 1, projects: [project("", bits([0, 100]))] }]);
    const two = syncOf(SERVER, [{ hour: HOUR, rules: 1, projects: [project("a", bits([0, 50]))] }]);
    await api(isolated, "PUT", "/api/v1/sync", one, laptop);
    await api(isolated, "PUT", "/api/v1/sync", two, server);
    const { hours } = await load("overlap");
    expect([...hours[0]!.projects.values()].map((lanes) => popcount(lanes.you))).toEqual([50, 50]);
  });

  test("merges two computers, replaces an hour, and clears it", async () => {
    const browser = await user("syncer");
    const laptop = await browser.device("laptop");
    const server = await browser.device("server");
    const one = syncOf(LAPTOP, [{ hour: HOUR, rules: 1, projects: [project("a", bits([0, 200]))] }]);
    const two = syncOf(SERVER, [{ hour: HOUR, rules: 1, projects: [project("b", bits([100, 250]), bits([0, 300]))] }]);
    expect((await api(app, "PUT", "/api/v1/sync", one, laptop)).body).toEqual({ ok: true, hours: 1, seals: 0 });
    await api(app, "PUT", "/api/v1/sync", two, server);
    await api(app, "PUT", "/api/v1/sync", two, server);
    let { hours, sum } = await load("syncer");
    expect(sum).toEqual({ you: 250, agent: 300, alone: 50 });
    expect([...hours[0]!.projects.values()].map((lanes) => totals([{ hour: HOUR, ...lanes, projects: new Map() }], 0, 1e9).you).sort()).toEqual([200, 50]);

    await api(app, "PUT", "/api/v1/sync", syncOf(LAPTOP, [{ hour: HOUR, rules: 1, projects: [project("", bits([0, 10]))] }]), laptop);
    ({ sum } = await load("syncer"));
    expect(sum.you).toBe(160);
    await api(app, "PUT", "/api/v1/sync", syncOf(LAPTOP, [{ hour: HOUR, rules: 1, projects: [] }]), laptop);
    await api(app, "PUT", "/api/v1/sync", syncOf(SERVER, [{ hour: HOUR, rules: 1, projects: [] }]), server);
    expect((await load("syncer")).hours).toEqual([]);
  });

  test("accepts a full request of 200 hours", async () => {
    const token = await (await user("bulk")).device();
    const hours = Array.from({ length: 200 }, (_, i) => ({ hour: HOUR - i, rules: 1, projects: [project("a", bits([0, 10])), project("b", bits([10, 20]))] }));
    expect((await api(app, "PUT", "/api/v1/sync", syncOf(LAPTOP, hours), token)).body.hours).toBe(200);
    expect((await api(app, "PUT", "/api/v1/sync", syncOf(LAPTOP, [...hours, { hour: 1, rules: 1, projects: [] }]), token)).status).toBe(400);
  });

  test("refuses bad input with a clear code", async () => {
    const token = await (await user("bad-input")).device();
    const hour = (change: object, entry: object = {}) => syncOf(LAPTOP, [{ hour: HOUR, rules: 1, projects: [{ ...project("a", bits()), ...entry }], ...change }]);
    const cases: [unknown, string][] = [
      ["{", "invalid_request"],
      [[], "invalid_request"],
      [syncOf("not-a-uuid"), "invalid_request"],
      [syncOf(LAPTOP, [], { tz: "Mars/Base" }), "invalid_request"],
      [syncOf(LAPTOP, [], { seals: [{ seq: 1, root: "zz", count: 1, sealed_at: 1 }] }), "invalid_request"],
      [hour({ hour: HOUR + 5 }), "hour_in_future"],
      [hour({ hour: 1.5 }), "invalid_request"],
      [hour({}, { key: "short" }), "invalid_request"],
      [hour({}, { you: "AAAA" }), "invalid_request"],
      [hour({}, { name: "x".repeat(300) }), "invalid_request"],
      [syncOf(LAPTOP, [{ hour: HOUR, rules: 1, projects: [] }, { hour: HOUR, rules: 1, projects: [] }]), "invalid_request"],
    ];
    for (const [body, code] of cases) {
      const answer = await api(app, "PUT", "/api/v1/sync", body, token);
      expect([answer.status, answer.body.error.code]).toEqual([400, code]);
    }
    expect((await api(app, "PUT", "/api/v1/sync", `"${"x".repeat(2_100_000)}"`, token)).status).toBe(413);
    for (const wrong of [undefined, "ion_nope", `ion_${"A".repeat(43)}`]) {
      expect((await api(app, "PUT", "/api/v1/sync", syncOf(LAPTOP), wrong)).body.error.code).toBe("unauthorized");
    }
  });

  test("seals can be repeated but never changed, and a conflict saves nothing", async () => {
    const token = await (await user("sealer")).device();
    const seal = (seq: number, letter: string) => ({ seq, root: letter.repeat(64), count: 5, sealed_at: HOUR * 3600 });
    const send = (seals: object[], hours: unknown[] = []) => api(app, "PUT", "/api/v1/sync", syncOf(LAPTOP, hours, { seals }), token);
    expect((await send([seal(1, "a"), seal(2, "b")])).body.seals).toBe(2);
    expect((await send([seal(1, "a"), seal(3, "c")])).status).toBe(200);
    const clash = await send([seal(4, "d"), seal(2, "e")], [{ hour: HOUR, rules: 1, projects: [project("a", bits([0, 9]))] }]);
    expect([clash.status, clash.body.error.code]).toEqual([409, "seal_conflict"]);
    expect(await sql`SELECT 1 FROM seals WHERE account_id = ${await accountId("sealer")}`).toHaveLength(3);
    expect((await load("sealer")).hours).toEqual([]);
  });

  test("one sign-in is one computer, and signing in again replaces it", async () => {
    const browser = await user("rebinder");
    const first = await browser.device();
    await api(app, "PUT", "/api/v1/sync", syncOf(LAPTOP), first);
    expect((await api(app, "PUT", "/api/v1/sync", syncOf(SERVER), first)).body.error.code).toBe("device_mismatch");
    const second = await browser.device();
    expect((await api(app, "PUT", "/api/v1/sync", syncOf(LAPTOP), second)).status).toBe(200);
    expect((await api(app, "GET", "/api/v1/me", undefined, first)).status).toBe(401);
  });

  test("days follow the person's timezone, not a server on UTC", async () => {
    const browser = await user("traveller");
    const laptop = await browser.device();
    const server = await browser.device();
    const active = [{ hour: HOUR, rules: 1, projects: [project("a", bits([0, 5]))] }];
    const zone = async () => (await sql`SELECT tz FROM accounts WHERE handle = 'traveller'`)[0].tz;
    await api(app, "PUT", "/api/v1/sync", syncOf(SERVER, active), server);
    expect(await zone()).toBe("UTC");
    await api(app, "PUT", "/api/v1/sync", syncOf(LAPTOP, active, { tz: "Asia/Tokyo" }), laptop);
    await api(app, "PUT", "/api/v1/sync", syncOf(SERVER, active), server);
    await api(app, "PUT", "/api/v1/sync", syncOf(SERVER, [], { tz: "Europe/Paris" }), server);
    expect(await zone()).toBe("Asia/Tokyo");
  });

  test("open dashboards hear about it", async () => {
    const browser = await user("watcher");
    const token = await browser.device();
    const stream = (await browser.get("/app/events")).body!.getReader();
    const read = async () => new TextDecoder().decode((await stream.read()).value);
    expect(await read()).toContain("retry");
    await api(app, "PUT", "/api/v1/sync", syncOf(LAPTOP), token);
    expect(await read()).toContain("event: sync");
    await stream.cancel();
  });
});

describe("privacy", () => {
  const spend = (letter: string, name: string) => ({ hour: HOUR, rules: 1, projects: [{ key: key(letter), name, you: bits([0, 180]), agent: bits() }] });

  test("a private page is the same as a missing one", async () => {
    await user("hidden", false);
    const [hidden, missing] = await Promise.all([app.request("/@hidden"), app.request("/@nobody-here")]);
    expect([hidden.status, missing.status]).toEqual([404, 404]);
    const drop = (headers: Headers) => [...headers].filter(([name]) => name !== "date");
    expect(drop(hidden.headers)).toEqual(drop(missing.headers));
    expect(await hidden.text()).toBe(await missing.text());
  });

  test("projects are named only once published, and hostile names stay text", async () => {
    const browser = await user("owner");
    const token = await browser.device();
    const nasty = '"><img src=x onerror=alert(1)>\u202e';
    await api(app, "PUT", "/api/v1/sync", syncOf(LAPTOP, [spend("a", nasty)]), token);
    expect(await browser.text("/app?view=week")).toContain("&lt;img src=x");
    let page = await (await app.request("/@owner")).text();
    expect(page).toContain("30m");
    expect(page).not.toContain("onerror");

    const settings = await browser.text("/settings");
    expect(settings).not.toContain("<img");
    const project = /name="project" value="(\d+)"/.exec(settings)![1]!;
    await browser.post("/settings/project", { project, published: "1" });
    page = await (await app.request("/@OWNER")).text();
    expect(page).toContain("&quot;&gt;&lt;img src=x onerror=alert(1)&gt;");
    expect(page).not.toContain("\u202e");
    expect(page).not.toContain("<img");

    await browser.post("/settings/public", { public: "0" });
    expect((await app.request("/@owner")).status).toBe(404);
  });

  test("one account can't reach another's rows", async () => {
    const alice = await user("alice");
    const bob = await user("bob");
    const token = await alice.device("alice-laptop");
    await bob.device("bob-laptop");
    await api(app, "PUT", "/api/v1/sync", syncOf(LAPTOP, [spend("c", "alice-secret")]), token);
    const id = await accountId("alice");
    const [project] = await sql`SELECT id::text FROM projects WHERE account_id = ${id}`;
    const [device] = await sql`SELECT id::text FROM device_tokens WHERE account_id = ${id}`;
    expect((await bob.post("/settings/project", { project: project.id, published: "1" })).status).toBe(404);
    expect((await bob.post("/settings/revoke", { device: device.id })).status).toBe(404);
    expect((await api(app, "GET", "/api/v1/me", undefined, token)).status).toBe(200);
    for (const path of ["/app?view=week", "/settings", "/settings/export"]) expect(await bob.text(path)).not.toContain("alice-secret");

    // The same device id and project key in another account are separate rows.
    const other = await bob.device();
    await api(app, "PUT", "/api/v1/sync", syncOf(LAPTOP, [{ hour: HOUR, rules: 1, projects: [] }]), other);
    expect(await sql`SELECT 1 FROM hours WHERE account_id = ${id}`).toHaveLength(1);
  });

  test("signed-in pages are never cached", async () => {
    const browser = await user("cached");
    for (const path of ["/app", "/settings", "/settings/export"]) {
      expect((await browser.get(path)).headers.get("Cache-Control")).toContain("private");
    }
  });
});

describe("settings", () => {
  test("revoking stops a computer and keeps its time", async () => {
    const browser = await user("revoker");
    const token = await browser.device("old-laptop");
    await api(app, "PUT", "/api/v1/sync", syncOf(LAPTOP, [{ hour: HOUR, rules: 1, projects: [{ key: key("a"), name: "kept", you: bits([0, 9]), agent: bits() }] }]), token);
    const device = /name="device" value="(\d+)"/.exec(await browser.text("/settings"))![1]!;
    await browser.post("/settings/revoke", { device });
    expect((await api(app, "PUT", "/api/v1/sync", syncOf(LAPTOP), token)).status).toBe(401);
    expect(await browser.text("/settings")).toContain("Signed out.");
    const data = JSON.parse(await browser.text("/settings/export"));
    expect(data.hours[0]).toMatchObject({ hour: HOUR, device: LAPTOP, project: key("a"), you: bits([0, 9]), agent: bits() });
    expect(data.account.handle).toBe("revoker");
  });
  test("changing the handle moves the page", async () => {
    const browser = await user("before");
    await browser.post("/settings/handle", { handle: "after" });
    expect((await app.request("/@before")).status).toBe(404);
    expect((await app.request("/@after")).status).toBe(200);
  });
  test("deleting needs the handle and removes everything", async () => {
    const browser = await user("goner");
    const token = await browser.device();
    const seals = [{ seq: 1, root: key("a"), count: 1, sealed_at: 1 }];
    await api(app, "PUT", "/api/v1/sync", syncOf(LAPTOP, [{ hour: HOUR, rules: 1, projects: [{ key: key("a"), name: "x", you: bits([0, 9]), agent: bits() }] }], { seals }), token);
    const id = await accountId("goner");
    expect((await browser.post("/settings/delete", { confirm: "nope" })).status).toBe(400);
    expect((await browser.post("/settings/delete", { confirm: "goner" })).status).toBe(200);
    for (const table of ["sessions", "devices", "device_tokens", "device_links", "projects", "hours", "seals"]) {
      expect(await sql`SELECT 1 FROM ${sql(table)} WHERE account_id = ${id}`).toHaveLength(0);
    }
    expect(await sql`SELECT 1 FROM accounts WHERE id = ${id}`).toHaveLength(0);
    expect((await app.request("/@goner")).status).toBe(404);
    expect((await api(app, "GET", "/api/v1/me", undefined, token)).status).toBe(401);
  });
});

test("first run and revoked token during sync", async () => {
  const browser = await user("firststeps");
  const page = await browser.text("/app");
  const id = await accountId("firststeps");
  expect(page).toContain("ionic start");
  expect(page).toContain("ionic login --server " + ORIGIN);
  await expect(applySync(sql, id, "-1", { ...syncOf(LAPTOP), hours: [] })).rejects.toThrow("signed in");
  expect(await sql`SELECT id FROM devices WHERE account_id = ${id}`).toHaveLength(0);
});

test("the development seed prints sign-in instructions without device tokens", async () => {
  const url = new URL(process.env.TEST_DATABASE_URL ?? process.env.DATABASE_URL!);
  url.pathname = "/ionic_test";
  const seed = Bun.spawn([process.execPath, "src/seed.ts"], {
    env: { ...process.env, DATABASE_URL: url.href, NODE_ENV: "development", DEV_LOGIN: "1", APP_URL: ORIGIN, HOST: "127.0.0.1" },
    stdout: "pipe",
    stderr: "pipe",
  });
  const output = await seed.stdout.text() + await seed.stderr.text();
  expect(await seed.exited).toBe(0);
  expect(output.includes("ion_")).toBe(false);
  expect(output.includes("Sign in")).toBe(true);
});
