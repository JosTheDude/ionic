import type { SQL } from "bun";
import { type Context, Hono } from "hono";
import { bodyLimit } from "hono/body-limit";
import { deleteCookie, getCookie, setCookie } from "hono/cookie";
import { api, apiError } from "./api.ts";
import { asset, installScript, serveAsset } from "./assets.ts";
import { Busy, devSubject, Navauth, type Person } from "./auth.ts";
import type { Config } from "./config.ts";
import { addDays, dayStart, parseDay, today, weekStart } from "./days.ts";
import type { Viewer } from "./layout.tsx";
import { Live } from "./live.ts";
import * as account from "./pages/account.tsx";
import { dashboard, LiveRegion, viewRange } from "./pages/dashboard.tsx";
import { landing } from "./pages/landing.tsx";
import { profile } from "./pages/profile.tsx";
import { inventDay, random, Recorder } from "./sample.ts";
import { addressKey, csrfFor, newSecret, RateLimiter, readUserCode, sameText, sha256 } from "./security.ts";
import {
  type Account,
  deleteAccount,
  exportAccount,
  loadHours,
  loadProjects,
  PROFILE_WEEKS,
  ProfileCache,
  profileStats,
  projectName,
} from "./store.ts";
import { mergeHours } from "./merge.ts";
import { readHandle, RESERVED_HANDLES } from "./validate.ts";

interface Session {
  account: Account;
  viewer: Viewer;
  hash: Buffer;
}

export interface AppEnv {
  Bindings: {
    /** Address of the socket, filled in by index.ts. */
    ip?: string;
    /** Lifts the idle timeout for a live connection. */
    keepOpen?: () => void;
  };
  Variables: {
    /** Browser pages. */
    session: Session | null;
    /** API calls: row ids of the device token and its account. */
    token: string;
    account: string;
  };
}

const SESSION_DAYS = 60;
const EXPORTS_PER_HOUR = 10;

const POLICY = [
  "default-src 'none'",
  "script-src 'self'",
  "style-src 'self'",
  "font-src 'self'",
  "img-src 'self'",
  "connect-src 'self'",
  "form-action 'self'",
  "base-uri 'none'",
  "frame-ancestors 'none'",
].join("; ");

const MESSAGES: Record<string, string> = {
  handle: "Handle saved.",
  public: "Your public page is on.",
  private: "Your public page is off.",
  published: "Project published.",
  unpublished: "Project unpublished.",
  revoked: "Computer revoked. It can no longer sync.",
};

/** Made-up numbers for the sign-up preview. */
function exampleProfile() {
  const tz = "UTC";
  const now = today(tz);
  const until = dayStart(addDays(now, 1), tz);
  const record = new Recorder();
  const next = random(7);
  const first = addDays(weekStart(now), -7 * (PROFILE_WEEKS - 1));
  for (let i = 0; addDays(first, i) <= now; i++) inventDay(record, addDays(first, i), tz, next, "laptop", "server", until);
  return profileStats(mergeHours(record.uploads()), tz, now);
}

export interface Deps {
  config: Config;
  sql: SQL;
  /** Replaced in tests, so nothing calls Navauth. */
  request?: typeof fetch;
  limiter?: RateLimiter;
}

export function createApp({ config, sql, request = fetch, limiter = new RateLimiter() }: Deps) {
  const navauth = config.navauth ? new Navauth(config.navauth, config.appUrl, request) : null;
  const live = new Live();
  const profiles = new ProfileCache(sql);
  const app = new Hono<AppEnv>();
  let example: { day: string; stats: ReturnType<typeof exampleProfile> } | undefined;

  // The __Host- prefix makes browsers insist on Secure, Path=/ and no Domain.
  const cookieName = (name: string) => (config.production ? `__Host-ionic_${name}` : `ionic_${name}`);
  const putCookie = (c: Context, name: string, value: string, maxAge: number) =>
    setCookie(c, cookieName(name), value, { httpOnly: true, sameSite: "Lax", secure: config.production, path: "/", maxAge });
  const readCookie = (c: Context, name: string) => getCookie(c, cookieName(name));
  const dropCookie = (c: Context, name: string) => deleteCookie(c, cookieName(name), { path: "/", secure: config.production });

  const address = (c: Context<AppEnv>): string => {
    // The last entry is the one our own proxy added. Earlier ones can be made up.
    const forwarded = config.trustProxy ? c.req.header("X-Forwarded-For")?.split(",").at(-1)?.trim() : undefined;
    return addressKey(forwarded || c.env?.ip || "unknown");
  };

  const problem = (c: Context<AppEnv>, status: 400 | 403 | 404 | 413 | 429 | 500 | 502 | 503, title: string, text: string) =>
    c.html(account.problem(config, c.var.session?.viewer ?? null, title, text), status);
  const notFound = (c: Context<AppEnv>) => problem(c, 404, "Page not found", "There is nothing at this address.");
  const tooMany = (c: Context<AppEnv>) => {
    c.header("Retry-After", "600");
    return problem(c, 429, "Too many attempts", "Wait ten minutes, then try again.");
  };

  app.use(async (c, next) => {
    await next();
    const headers = c.res.headers;
    headers.set("Content-Security-Policy", POLICY);
    headers.set("X-Content-Type-Options", "nosniff");
    // same-origin, not no-referrer: browsers send "Origin: null" on forms otherwise, and we check it.
    headers.set("Referrer-Policy", "same-origin");
    headers.set("Cross-Origin-Opener-Policy", "same-origin");
    headers.set("Cross-Origin-Resource-Policy", "same-origin");
    headers.set("Permissions-Policy", "camera=(), geolocation=(), microphone=()");
    if (config.production) headers.set("Strict-Transport-Security", "max-age=31536000");
    // Every page can differ by session, and private pages must never sit in a shared cache.
    if (!headers.has("Cache-Control")) headers.set("Cache-Control", "private, no-store");
  });

  app.get("/healthz", async (c) => {
    c.header("Cache-Control", "no-store");
    try {
      await sql`SELECT 1`;
      return c.json({ ok: true });
    } catch {
      return c.json({ ok: false }, 503);
    }
  });

  app.get("/assets/:name", (c) => serveAsset(c.req.param("name"), c.req.query("v")) ?? c.text("Not found", 404));
  app.get("/favicon.ico", (c) => c.redirect(asset("favicon.svg"), 302));

  for (const name of ["install.sh", "install.ps1"] as const) {
    app.get(`/${name}`, async (c) => {
      const script = await installScript(name, config.appUrl);
      if (script === null) return c.text("The install script is not available yet.\n", 404);
      return c.text(script, 200, { "Cache-Control": "public, max-age=300" });
    });
  }

  // The installers ask this server, so moving the downloads never breaks an old command.
  app.get("/releases/latest/:file", (c) => {
    const file = c.req.param("file");
    if (!/^(SHA256SUMS|ionic-[a-z0-9_-]+\.(tar\.gz|zip))$/.test(file)) return c.text("Not found\n", 404);
    return c.redirect(`${config.sourceUrl}/releases/latest/download/${file}`, 302);
  });

  app.route("/api", api({ config, sql, live, profiles, limiter, address }));

  // Everything below is for browsers.
  app.use(async (c, next) => {
    c.set("session", null);
    if (c.req.path.startsWith("/api/")) return next();
    const token = readCookie(c, "session");
    if (token && token.length === 43) {
      const hash = sha256(token);
      const [row] = await sql<Account[]>`
        SELECT a.id::text, a.handle, a.suggested_handle, a.public, a.tz, a.last_sync_at
        FROM sessions s JOIN accounts a ON a.id = s.account_id
        WHERE s.token_hash = ${hash} AND s.expires_at > now()`;
      if (row) c.set("session", { account: row, viewer: { handle: row.handle, csrf: csrfFor(token) }, hash });
    }
    return next();
  });

  app.use(bodyLimit({ maxSize: 16 * 1024, onError: (c) => problem(c, 413, "Too much data", "That form was larger than expected.") }));

  // Every form: the request must come from our own pages, and a signed-in one must carry the session's token.
  app.use(async (c, next) => {
    if (c.req.method === "GET" || c.req.method === "HEAD" || c.req.path.startsWith("/api/")) return next();
    const refused = () => problem(c, 403, "This form expired", "Go back, reload the page and try again.");
    if (c.req.header("Origin") !== config.appUrl) return refused();
    const session = c.var.session;
    if (session) {
      const form = await c.req.parseBody();
      if (typeof form.csrf !== "string" || !sameText(form.csrf, session.viewer.csrf)) return refused();
    }
    return next();
  });

  const field = async (c: Context, name: string): Promise<string> => {
    const value = (await c.req.parseBody())[name];
    return typeof value === "string" ? value : "";
  };

  /** Runs a page only for a finished account; everyone else is sent to sign in or to finish. */
  type Page = (c: Context<AppEnv>, session: Session & { account: { handle: string } }) => Response | Promise<Response>;
  const member = (run: Page) => (c: Context<AppEnv>) => {
    const session = c.var.session;
    if (!session) return c.redirect("/login", 303);
    if (!session.account.handle) return c.redirect("/welcome", 303);
    return run(c, session as Session & { account: { handle: string } });
  };

  // ---- Public pages

  app.get("/", (c) => c.html(landing(config, c.var.session?.viewer ?? null)));

  app.get("/:page{@.+}", async (c) => {
    const handle = readHandle(c.req.param("page").slice(1));
    // One query for both cases, so a private page and a missing one can't be told apart.
    const [owner] = handle
      ? await sql<{ id: string; handle: string; tz: string | null }[]>`
          SELECT id::text, handle, tz FROM accounts WHERE handle = ${handle} AND public`
      : [];
    if (!owner) return notFound(c);
    const [stats, projects] = await Promise.all([profiles.get(owner.id, owner.tz ?? "UTC"), loadProjects(sql, owner.id)]);
    const names = new Map([...projects.values()].filter((p) => p.published && p.key !== "").map((p) => [p.id, projectName(p)]));
    return c.html(profile(config, c.var.session?.viewer ?? null, { handle: owner.handle, stats, names }));
  });

  // ---- Signing in

  const afterSignIn = (c: Context<AppEnv>, handle: string | null) => {
    if (!handle) return c.redirect("/welcome", 303);
    const waiting = readUserCode(readCookie(c, "link"));
    dropCookie(c, "link");
    return c.redirect(waiting ? `/link?code=${waiting}` : "/app", 303);
  };

  const signIn = async (c: Context<AppEnv>, subject: string, name: string | null) => {
    const [row] = await sql<{ id: string; handle: string | null }[]>`
      INSERT INTO accounts (subject, suggested_handle) VALUES (${subject}, ${readHandle(name ?? "")})
      ON CONFLICT (subject) DO UPDATE SET subject = excluded.subject
      RETURNING id::text, handle`;
    const token = newSecret();
    // Never reuse a session across sign-ins.
    if (c.var.session) await sql`DELETE FROM sessions WHERE token_hash = ${c.var.session.hash}`;
    await sql`
      INSERT INTO sessions (token_hash, account_id, expires_at)
      VALUES (${sha256(token)}, ${row!.id}, now() + ${SESSION_DAYS} * interval '1 day')`;
    putCookie(c, "session", token, SESSION_DAYS * 86_400);
    return afterSignIn(c, row!.handle);
  };

  const navauthFailed = (c: Context<AppEnv>, error: unknown) => {
    // Only the reason. The code, the tokens and the person never reach the log.
    console.error(`[auth] Navauth sign-in failed: ${error instanceof Error ? error.message : "unknown"}`);
    if (error instanceof Busy) return problem(c, 503, "Sign-in is busy", "A lot of people are signing in. Wait a minute, then try again.");
    return problem(c, 502, "Sign-in didn't work", "Navauth didn't answer as expected, so you were not signed in. Try again in a minute.");
  };

  app.get("/login", (c) => {
    if (c.var.session) return afterSignIn(c, c.var.session.account.handle);
    return c.html(account.login(config, { linking: readUserCode(readCookie(c, "link")) !== null }));
  });

  app.get("/oauth/navauth", async (c) => {
    if (!navauth) return notFound(c);
    if (!limiter.take(`login:${address(c)}`, 30, 600)) return tooMany(c);
    try {
      const { attempt, url } = await navauth.begin();
      putCookie(c, "oauth", navauth.pack(attempt), 600);
      return c.redirect(url, 303);
    } catch (error) {
      return navauthFailed(c, error);
    }
  });

  app.get("/oauth/navauth/callback", async (c) => {
    if (!navauth) return notFound(c);
    if (!limiter.take(`callback:${address(c)}`, 30, 600)) return tooMany(c);
    const attempt = navauth.unpack(readCookie(c, "oauth"), c.req.query("state") ?? "");
    // Navauth always names itself in its answer (RFC 9207), so an answer without it is not one.
    if (!attempt || c.req.query("iss") !== navauth.settings.issuer) {
      return problem(c, 400, "Sign-in expired", "That sign-in was started somewhere else or took too long. Start again from the sign-in page.");
    }
    // Only now: a stray link to this address must not cancel a sign-in that is under way.
    dropCookie(c, "oauth");
    const refusal = c.req.query("error");
    if (refusal === "access_denied") return c.redirect("/login", 303);
    const code = c.req.query("code") ?? "";
    if (refusal || !code || code.length > 1024) {
      return navauthFailed(c, new Error(`refused with ${/^[a-z_]{1,40}$/.test(refusal ?? "") ? refusal : "no usable code"}`));
    }
    let person: Person;
    try {
      person = await navauth.finish(code, attempt);
    } catch (error) {
      return navauthFailed(c, error);
    }
    return signIn(c, person.subject, person.name);
  });

  if (config.devLogin && !config.production) {
    app.post("/auth/dev", async (c) => {
      const name = readHandle(await field(c, "name"));
      if (!name) return problem(c, 400, "Not a usable name", "Use letters, numbers and dashes.");
      return signIn(c, devSubject(name), name);
    });
  }

  app.post("/logout", async (c) => {
    if (c.var.session) await sql`DELETE FROM sessions WHERE token_hash = ${c.var.session.hash}`;
    dropCookie(c, "session");
    return c.redirect("/", 303);
  });

  // ---- First visit

  const isTaken = (error: unknown) => error instanceof Error && (error as { errno?: unknown }).errno === "23505";

  const welcomePage = async (c: Context<AppEnv>, session: Session, form?: { handle: string; isPublic: boolean; error: { field: "handle" | "age"; message: string } }) => {
    let handle = form?.handle;
    if (handle === undefined) {
      handle = readHandle(session.account.suggested_handle ?? "") ?? "";
      const [taken] = await sql`SELECT 1 FROM accounts WHERE handle = ${handle}`;
      if (taken || RESERVED_HANDLES.has(handle)) handle = "";
    }
    const day = today("UTC");
    if (example?.day !== day) example = { day, stats: exampleProfile() };
    return c.html(
      account.welcome({ config, viewer: session.viewer, handle, isPublic: form?.isPublic ?? true, example: example.stats, error: form?.error }),
      form ? 400 : 200,
    );
  };

  app.get("/welcome", (c) => {
    const session = c.var.session;
    if (!session) return c.redirect("/login", 303);
    if (session.account.handle) return c.redirect("/app", 303);
    return welcomePage(c, session);
  });

  app.post("/welcome", async (c) => {
    const session = c.var.session;
    if (!session) return c.redirect("/login", 303);
    if (session.account.handle) return c.redirect("/app", 303);
    const typed = (await field(c, "handle")).slice(0, 64);
    const isPublic = (await field(c, "public")) === "1";
    const again = (name: "handle" | "age", message: string) => welcomePage(c, session, { handle: typed, isPublic, error: { field: name, message } });

    const handle = readHandle(typed);
    if (!handle) return again("handle", HANDLE_RULE);
    if (RESERVED_HANDLES.has(handle)) return again("handle", HANDLE_TAKEN);
    if ((await field(c, "age")) !== "1") return again("age", "You need to be 13 or older to have an account.");
    try {
      await sql`
        UPDATE accounts SET handle = ${handle}, public = ${isPublic}, age_confirmed_at = now(), suggested_handle = NULL
        WHERE id = ${session.account.id} AND handle IS NULL`;
    } catch (error) {
      if (isTaken(error)) return again("handle", HANDLE_TAKEN);
      throw error;
    }
    return afterSignIn(c, handle);
  });

  app.post("/welcome/cancel", async (c) => {
    const session = c.var.session;
    if (session && !session.account.handle) await deleteAccount(sql, session.account.id);
    dropCookie(c, "session");
    return c.redirect("/", 303);
  });

  // ---- Connecting a computer

  app.get("/link", async (c) => {
    const typed = c.req.query("code");
    const code = readUserCode(typed);
    const session = c.var.session;
    if (!session?.account.handle) {
      // Only a well-formed code is remembered, never an address to return to.
      if (code) putCookie(c, "link", code, 600);
      return c.redirect(session ? "/welcome" : "/login", 303);
    }
    const form = (error?: string) => c.html(account.link({ config, viewer: session.viewer, error }), error ? 400 : 200);
    if (!typed) return form();
    if (!limiter.take(`link:${session.account.id}`, 10, 600)) return tooMany(c);
    const [found] = code
      ? await sql<{ name: string }[]>`SELECT name FROM device_links WHERE user_code = ${code} AND account_id IS NULL AND expires_at > now()`
      : [];
    if (!code || !found) return form("That code is wrong, already used or expired.");
    return c.html(account.link({ config, viewer: session.viewer, request: { code, name: found.name } }));
  });

  app.post(
    "/link",
    member(async (c, { account: owner, viewer }) => {
      if (!limiter.take(`link:${owner.id}`, 10, 600)) return tooMany(c);
      const code = readUserCode(await field(c, "code"));
      const decision = await field(c, "decision");
      if (!code || (decision !== "approve" && decision !== "deny")) return problem(c, 400, "That didn't work", "Open the link again and choose.");
      const rows =
        decision === "approve"
          ? await sql`UPDATE device_links SET account_id = ${owner.id} WHERE user_code = ${code} AND account_id IS NULL AND expires_at > now() RETURNING 1`
          : await sql`DELETE FROM device_links WHERE user_code = ${code} AND account_id IS NULL AND expires_at > now() RETURNING 1`;
      if (rows.length === 0) {
        const error = "That code was already used or has expired.";
        return c.html(account.link({ config, viewer, error }), 400);
      }
      return c.html(account.link({ config, viewer, done: decision === "approve" ? "approved" : "denied" }));
    }),
  );

  // ---- Dashboard

  app.get(
    "/app",
    member(async (c, { account: owner, viewer }) => {
      const tz = owner.tz ?? "UTC";
      const view = c.req.query("view") === "week" ? "week" : "day";
      const present = today(tz);
      const asked = parseDay(c.req.query("day")) ?? present;
      const day = asked > present ? present : asked;
      const { from, to } = viewRange(view, day, tz);
      const [hours, projects, [devices]] = await Promise.all([
        loadHours(sql, owner.id, from, to),
        loadProjects(sql, owner.id),
        sql<{ any: boolean }[]>`
          SELECT EXISTS (SELECT 1 FROM device_tokens WHERE account_id = ${owner.id})
              OR EXISTS (SELECT 1 FROM devices WHERE account_id = ${owner.id}) AS any`,
      ]);
      const names = new Map([...projects.values()].filter((p) => p.key !== "").map((p) => [p.id, projectName(p)]));
      const props = { config, viewer, view, day, tz, hours, names, lastSync: owner.last_sync_at, hasDevices: devices!.any } as const;
      return c.html(c.req.query("part") === "live" ? <LiveRegion {...props} /> : dashboard(props));
    }),
  );

  app.get("/app/events", (c) => {
    const session = c.var.session;
    if (!session?.account.handle) return c.body(null, 401);
    let stop = () => {};
    const encoder = new TextEncoder();
    const body = new ReadableStream<Uint8Array>({
      start(stream) {
        const send = (text: string) => {
          try {
            stream.enqueue(encoder.encode(text));
          } catch {
            stop();
          }
        };
        const leave = live.subscribe(session.account.id, () => send("event: sync\ndata: 1\n\n"));
        if (!leave) {
          stream.close();
          return;
        }
        const ping = setInterval(() => send(": still here\n\n"), 20_000);
        // Ending now and then makes the browser reconnect, which checks the session again.
        const end = setTimeout(() => {
          stop();
          stream.close();
        }, 10 * 60_000);
        stop = () => {
          leave();
          clearInterval(ping);
          clearTimeout(end);
        };
        send("retry: 3000\n\n");
      },
      cancel: () => stop(),
    });
    c.env?.keepOpen?.();
    return c.body(body, 200, { "Content-Type": "text/event-stream", "X-Accel-Buffering": "no" });
  });

  // ---- Settings

  const settingsPage = async (c: Context<AppEnv>, session: Session & { account: { handle: string } }, error?: account.SettingsProps["error"], typed?: string) => {
    const { account: owner, viewer } = session;
    const [stats, projects, devices, [seals]] = await Promise.all([
      profiles.get(owner.id, owner.tz ?? "UTC"),
      loadProjects(sql, owner.id),
      sql<account.SettingsProps["devices"]>`
        SELECT t.id::text AS token, COALESCE(d.name, t.name) AS name, d.last_sync_at, t.created_at
        FROM device_tokens t FULL JOIN devices d ON d.id = t.device_id
        WHERE COALESCE(t.account_id, d.account_id) = ${owner.id}
        ORDER BY t.id IS NULL, name`,
      sql<{ count: string; latest: Date | null }[]>`SELECT count(*) AS count, max(received_at) AS latest FROM seals WHERE account_id = ${owner.id}`,
    ]);
    const spent = new Map(stats.projects.map((row) => [row.project, row]));
    const rows = [...projects.values()]
      .filter((project) => project.key !== "")
      .map((project) => ({ ...project, you: spent.get(project.id)?.you ?? 0, agent: spent.get(project.id)?.agent ?? 0 }))
      .sort((a, b) => b.you - a.you || b.agent - a.agent || a.name.localeCompare(b.name));
    return c.html(
      account.settings({
        config,
        viewer,
        handle: typed ?? owner.handle,
        isPublic: owner.public,
        projects: rows,
        devices,
        seals: { count: Number(seals!.count), latest: seals!.latest },
        message: error ? undefined : MESSAGES[c.req.query("saved") ?? ""],
        error,
      }),
      error ? 400 : 200,
    );
  };

  app.get("/settings", member((c, session) => settingsPage(c, session)));

  app.post(
    "/settings/handle",
    member(async (c, session) => {
      if (!limiter.take(`handle:${session.account.id}`, 10, 3600)) return tooMany(c);
      const handle = readHandle(await field(c, "handle"));
      if (!handle) return settingsPage(c, session, { field: "handle", message: HANDLE_RULE });
      if (RESERVED_HANDLES.has(handle)) return settingsPage(c, session, { field: "handle", message: HANDLE_TAKEN });
      try {
        await sql`UPDATE accounts SET handle = ${handle} WHERE id = ${session.account.id}`;
      } catch (error) {
        if (isTaken(error)) return settingsPage(c, session, { field: "handle", message: HANDLE_TAKEN });
        throw error;
      }
      return c.redirect("/settings?saved=handle", 303);
    }),
  );

  app.post(
    "/settings/public",
    member(async (c, { account: owner }) => {
      const on = (await field(c, "public")) === "1";
      await sql`UPDATE accounts SET public = ${on} WHERE id = ${owner.id}`;
      return c.redirect(`/settings?saved=${on ? "public" : "private"}`, 303);
    }),
  );

  app.post(
    "/settings/project",
    member(async (c, { account: owner }) => {
      const project = await field(c, "project");
      const on = (await field(c, "published")) === "1";
      if (!/^\d{1,18}$/.test(project)) return notFound(c);
      const rows = await sql`
        UPDATE projects SET published = ${on} WHERE id = ${project} AND account_id = ${owner.id} AND key <> '' RETURNING 1`;
      if (rows.length === 0) return notFound(c);
      return c.redirect(`/settings?saved=${on ? "published" : "unpublished"}`, 303);
    }),
  );

  app.post(
    "/settings/revoke",
    member(async (c, { account: owner }) => {
      const device = await field(c, "device");
      if (!/^\d{1,18}$/.test(device)) return notFound(c);
      const rows = await sql`DELETE FROM device_tokens WHERE id = ${device} AND account_id = ${owner.id} RETURNING 1`;
      if (rows.length === 0) return notFound(c);
      return c.redirect("/settings?saved=revoked", 303);
    }),
  );

  app.get(
    "/settings/export",
    member(async (c, { account: owner }) => {
      if (!limiter.take(`export:${owner.id}`, EXPORTS_PER_HOUR, 3600)) return tooMany(c);
      c.header("Content-Disposition", `attachment; filename="ionic-${owner.handle}-${today("UTC")}.json"`);
      return c.json(await exportAccount(sql, owner.id));
    }),
  );

  app.post(
    "/settings/delete",
    member(async (c, session) => {
      if ((await field(c, "confirm")).trim().toLowerCase() !== session.account.handle) {
        return settingsPage(c, session, { field: "delete", message: "That isn't your handle, so nothing was deleted." });
      }
      await deleteAccount(sql, session.account.id);
      profiles.forget(session.account.id);
      dropCookie(c, "session");
      return c.html(account.problem(config, null, "Account deleted", "Everything this server held about you is gone. Data on your own computers was not touched."));
    }),
  );

  app.notFound((c) => (c.req.path.startsWith("/api/") ? apiError(c, 404, "not_found", "There is no such endpoint.") : notFound(c)));

  app.onError((_error, c) => {
    console.error("[web] Request failed");
    return problem(c, 500, "Something went wrong", "The problem is on this side and has been logged. Try again in a minute.");
  });

  return app;
}

const HANDLE_RULE = "Use 2 to 39 letters, numbers or dashes, starting and ending with a letter or number.";
const HANDLE_TAKEN = "That handle is taken.";
