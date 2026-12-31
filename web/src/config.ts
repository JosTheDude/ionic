export interface Config {
  production: boolean;
  /** Origin only, no trailing slash. */
  appUrl: string;
  host: string;
  port: number;
  databaseUrl: string;
  navauth: { issuer: string; id: string; secret: string } | null;
  trustProxy: boolean;
  devLogin: boolean;
  sourceUrl: string;
}

const LOCAL_HOSTS = new Set(["127.0.0.1", "localhost", "[::1]"]);

export function loadConfig(env: Record<string, string | undefined> = process.env): Config {
  const need = (name: string): string => {
    const value = env[name]?.trim();
    if (!value) throw new Error(`${name} is not set. See web/.env.example.`);
    return value;
  };

  const production = env.NODE_ENV === "production";
  const url = new URL(need("APP_URL"));
  if (url.protocol !== "https:" && url.protocol !== "http:") throw new Error("APP_URL must be an http(s) address.");
  if (production && url.protocol !== "https:") throw new Error("APP_URL must use https in production.");

  // Two locks: never in production, and never on a public address.
  const wantsDevLogin = env.DEV_LOGIN === "1";
  if (wantsDevLogin && production) throw new Error("DEV_LOGIN must not be set in production.");
  if (wantsDevLogin && !LOCAL_HOSTS.has(url.hostname)) throw new Error("DEV_LOGIN needs APP_URL to be a local address.");

  const host = env.HOST?.trim() || "127.0.0.1";
  if (wantsDevLogin && !LOCAL_HOSTS.has(host) && host !== "::1") throw new Error("DEV_LOGIN needs a loopback HOST.");
  if (!production && !LOCAL_HOSTS.has(url.hostname)) throw new Error("Public APP_URL requires NODE_ENV=production.");

  const id = env.NAVAUTH_CLIENT_ID?.trim();
  const secret = env.NAVAUTH_CLIENT_SECRET?.trim();
  if (production && (!id || !secret)) throw new Error("NAVAUTH_CLIENT_ID and NAVAUTH_CLIENT_SECRET are required in production.");
  const issuer = new URL(env.NAVAUTH_ISSUER?.trim() || "https://auth.barnav.pizza");
  if (issuer.protocol !== "https:" && (production || !LOCAL_HOSTS.has(issuer.hostname))) throw new Error("NAVAUTH_ISSUER must use https.");

  const port = Number(env.PORT ?? 3460);
  if (!Number.isInteger(port) || port < 0 || port > 65535) throw new Error("PORT is not a valid port.");

  return {
    production,
    appUrl: url.origin,
    host,
    port,
    databaseUrl: need("DATABASE_URL"),
    navauth: id && secret ? { issuer: issuer.origin, id, secret } : null,
    trustProxy: env.TRUST_PROXY === "1",
    devLogin: wantsDevLogin,
    sourceUrl: new URL(env.SOURCE_URL?.trim() || "https://github.com/JosTheDude/ionic").href.replace(/\/$/, ""),
  };
}
