import { createHash } from "node:crypto";
import { devId } from "./auth.ts";
import { loadConfig } from "./config.ts";
import { addDays, dayStart, nowSlice, today, weekStart } from "./days.ts";
import { connect, migrate } from "./db.ts";
import { inventDay, random, Recorder } from "./sample.ts";
import { newSecret, sha256 } from "./security.ts";
import { applySync, deleteAccount, PROFILE_WEEKS, type SyncBody } from "./store.ts";

/** Development only: one demo account with twelve weeks from a laptop and a server. */

const config = loadConfig();
if (config.production || !config.devLogin) throw new Error("The seed only runs in development, with DEV_LOGIN=1.");

const TZ = "Europe/London";
const LAPTOP = { id: "1c0c7f5e-52a4-4b0e-9d5b-0d5a3c1f7a01", name: "macbook" };
const SERVER = { id: "9e2f4b8a-7d13-4c6f-8a27-5b1e9f3c6d02", name: "build-server" };

const sql = connect(config.databaseUrl, 2);
await migrate(sql);
const [old] = await sql<{ id: string }[]>`SELECT id::text FROM accounts WHERE github_id = ${devId("demo")}`;
if (old) await deleteAccount(sql, old.id);
const [account] = await sql<{ id: string }[]>`
  INSERT INTO accounts (github_id, github_login, handle, public, age_confirmed_at)
  VALUES (${devId("demo")}, 'demo', 'demo', true, now()) RETURNING id::text`;

const record = new Recorder();
const next = random(20);
const present = today(TZ);
const first = addDays(weekStart(present), -7 * (PROFILE_WEEKS - 1));
for (let day = first; day <= present; day = addDays(day, 1)) {
  inventDay(record, day, TZ, next, LAPTOP.id, SERVER.id, Math.min(nowSlice(), dayStart(addDays(day, 1), TZ)));
}

for (const device of [LAPTOP, SERVER]) {
  const hours = new Map<number, SyncBody["hours"][number]>();
  for (const row of record.uploads().filter((upload) => upload.device === device.id)) {
    const hour = hours.get(row.hour) ?? { hour: row.hour, rules: 1, projects: [] };
    const key = row.project && createHash("sha256").update(`git:github.com/demo/${row.project}`).digest("hex");
    hour.projects.push({ key, name: row.project, you: row.you, agent: row.agent });
    hours.set(row.hour, hour);
  }
  const all = [...hours.values()].sort((a, b) => a.hour - b.hour);
  const token = `ion_${newSecret()}`;
  const [made] = await sql<{ id: string }[]>`
    INSERT INTO device_tokens (token_hash, account_id, name) VALUES (${sha256(token)}, ${account!.id}, ${device.name}) RETURNING id::text`;
  await applySync(sql, account!.id, made!.id, {
    device,
    tz: device === LAPTOP ? TZ : "UTC",
    hours: all,
    seals: all.map((hour, i) => ({
      seq: i + 1,
      root: createHash("sha256").update(`${device.id}:${i}`).digest("hex"),
      count: 200 + Math.floor(next() * 300),
      sealed_at: (hour.hour + 1) * 3600,
    })),
  });
}
await sql`UPDATE projects SET published = true WHERE account_id = ${account!.id} AND name = 'beam'`;

console.log(`Seeded @demo. Sign in at ${config.appUrl}/login with the development name "demo".`);
await sql.close();
