import type { SQL } from "bun";
import { type Context, Hono } from "hono";
import { bodyLimit } from "hono/body-limit";
import type { Config } from "./config.ts";
import type { AppEnv } from "./app.tsx";
import type { Live } from "./live.ts";
import { newSecret, newUserCode, type RateLimiter, sha256 } from "./security.ts";
import { applySync, Conflict, type ProfileCache } from "./store.ts";
import { deviceCode, Invalid, startRequest, syncBody } from "./validate.ts";

export const LINK_SECONDS = 600;

interface Deps {
  config: Config;
  sql: SQL;
  live: Live;
  profiles: ProfileCache;
  limiter: RateLimiter;
  address: (c: Context<AppEnv>) => string;
}

type Status = 400 | 401 | 404 | 409 | 410 | 413 | 429 | 500;

export const apiError = (c: Context, status: Status, code: string, message: string) => c.json({ error: { code, message } }, status);

const tooMany = (c: Context) => {
  c.header("Retry-After", "60");
  return apiError(c, 429, "rate_limited", "Too many requests. Wait a minute and try again.");
};

async function readJson(c: Context): Promise<unknown> {
  try {
    return await c.req.json();
  } catch {
    throw new Invalid("The body is not valid JSON.");
  }
}

export function api({ config, sql, live, profiles, limiter, address }: Deps) {
  const app = new Hono<AppEnv>();
  const limit = (maxSize: number) => bodyLimit({ maxSize, onError: (c) => apiError(c, 413, "too_large", "The request is too large.") });

  app.use(async (c, next) => {
    await next();
    c.header("Cache-Control", "no-store");
  });

  app.post("/device/start", limit(4096), async (c) => {
    if (!limiter.take(`start:${address(c)}`, 20, 600)) return tooMany(c);
    const name = startRequest(await readJson(c));
    const secret = newSecret();
    for (let attempt = 0; attempt < 5; attempt++) {
      const code = newUserCode();
      const made = await sql`
        INSERT INTO device_links (device_hash, user_code, name, expires_at)
        VALUES (${sha256(secret)}, ${code}, ${name}, now() + ${LINK_SECONDS} * interval '1 second')
        ON CONFLICT (user_code) DO NOTHING RETURNING 1`;
      if (made.length === 0) continue;
      return c.json({
        device_code: secret,
        user_code: code,
        verify_url: `${config.appUrl}/link?code=${code}`,
        interval: 3,
        expires_in: LINK_SECONDS,
      });
    }
    throw new Error("could not find a free user code");
  });

  app.post("/device/poll", limit(4096), async (c) => {
    if (!limiter.take(`poll:${address(c)}`, 120, 60)) return tooMany(c);
    const hash = sha256(deviceCode(await readJson(c)));
    // Deleting the row is what spends the code, so two polls can't both get a token.
    const token = `ion_${newSecret()}`;
    const issued = await sql.begin(async (tx) => {
      const [link] = await tx<{ account_id: string; name: string }[]>`
        DELETE FROM device_links WHERE device_hash = ${hash} AND account_id IS NOT NULL AND expires_at > now()
        RETURNING account_id, name`;
      if (!link) return null;
      await tx`INSERT INTO device_tokens (token_hash, account_id, name) VALUES (${sha256(token)}, ${link.account_id}, ${link.name})`;
      const [account] = await tx<{ handle: string }[]>`SELECT handle FROM accounts WHERE id = ${link.account_id}`;
      return account!.handle;
    });
    if (issued !== null) return c.json({ token, handle: issued });
    const [waiting] = await sql`SELECT 1 FROM device_links WHERE device_hash = ${hash} AND expires_at > now()`;
    if (waiting) return c.json({ status: "pending" }, 202);
    return apiError(c, 410, "expired", "This sign-in request expired, was declined or was already used. Run ionic login again.");
  });

  const signedIn = async (c: Context<AppEnv>, next: () => Promise<void>) => {
    const refused = () => apiError(c, 401, "unauthorized", "This computer is not signed in. Run ionic login.");
    const token = /^Bearer (ion_[\w-]{43})$/.exec(c.req.header("Authorization") ?? "")?.[1];
    const found = token
      ? await sql<{ id: string; account_id: string }[]>`SELECT id, account_id FROM device_tokens WHERE token_hash = ${sha256(token)}`
      : [];
    if (!found[0]) return limiter.take(`bearer:${address(c)}`, 60, 60) ? refused() : tooMany(c);
    if (!limiter.take(`api:${found[0].id}`, 120, 60)) return tooMany(c);
    c.set("token", found[0].id);
    c.set("account", found[0].account_id);
    return next();
  };

  app.get("/v1/me", signedIn, async (c) => {
    const [account] = await sql<{ handle: string; public: boolean }[]>`SELECT handle, public FROM accounts WHERE id = ${c.var.account}`;
    return c.json({ ...account!, url: `${config.appUrl}/@${account!.handle}` });
  });

  app.put("/v1/sync", signedIn, limit(2 * 1024 * 1024), async (c) => {
    const body = syncBody(await readJson(c));
    await applySync(sql, c.var.account, c.var.token, body);
    profiles.forget(c.var.account);
    live.notify(c.var.account);
    return c.json({ ok: true, hours: body.hours.length, seals: body.seals.length });
  });

  app.delete("/v1/device", signedIn, async (c) => {
    await sql`DELETE FROM device_tokens WHERE id = ${c.var.token} AND account_id = ${c.var.account}`;
    live.notify(c.var.account);
    return c.json({ ok: true });
  });

  app.onError((error, c) => {
    if (error instanceof Invalid) return apiError(c, 400, error.code, error.message);
    if (error instanceof Conflict) return apiError(c, error.code === "unauthorized" ? 401 : 409, error.code, error.message);
    console.error("[api] Request failed");
    return apiError(c, 500, "server_error", "Something went wrong here. Try again later.");
  });
  return app;
}
