import { SQL } from "bun";
import { readdir } from "node:fs/promises";

const MIGRATIONS = new URL("../migrations/", import.meta.url).pathname;

export const connect = (url: string, max = 10): SQL => new SQL(url, { max, connectionTimeout: 10 });

/** Applies every migration that has not run yet, in file-name order. */
export async function migrate(sql: SQL): Promise<void> {
  const files = (await readdir(MIGRATIONS)).filter((name) => name.endsWith(".sql")).sort();
  await sql.begin(async (tx) => {
    await tx`SELECT pg_advisory_xact_lock(7281)`;
    await tx`CREATE TABLE IF NOT EXISTS schema_migrations (name text PRIMARY KEY, applied_at timestamptz NOT NULL DEFAULT now())`;
    const done = new Set((await tx<{ name: string }[]>`SELECT name FROM schema_migrations`).map((row) => row.name));
    for (const name of files) {
      if (done.has(name)) continue;
      await tx.unsafe(await Bun.file(MIGRATIONS + name).text()).simple();
      await tx`INSERT INTO schema_migrations (name) VALUES (${name})`;
      console.log(`[db] applied ${name}`);
    }
  });
}

/** Clears things that only matter for a while. Runs hourly. */
export async function sweep(sql: SQL): Promise<void> {
  await sql`DELETE FROM sessions WHERE expires_at < now()`;
  await sql`DELETE FROM device_links WHERE expires_at < now()`;
  await sql`DELETE FROM accounts WHERE handle IS NULL AND created_at < now() - interval '7 days'`;
}
