import { createApp } from "./app.tsx";
import { loadConfig } from "./config.ts";
import { connect, migrate, sweep } from "./db.ts";
import { RateLimiter } from "./security.ts";

const config = loadConfig();
const sql = connect(config.databaseUrl);
await migrate(sql);

const limiter = new RateLimiter();
const app = createApp({ config, sql, limiter });

const server = Bun.serve({
  hostname: config.host,
  port: config.port,
  maxRequestBodySize: 3 * 1024 * 1024,
  fetch: (request, server) =>
    app.fetch(request, { ip: server.requestIP(request)?.address, keepOpen: () => server.timeout(request, 0) }),
});

const chores = setInterval(() => {
  limiter.sweep();
  sweep(sql).catch((error) => console.error("[db] sweep failed:", error));
}, 3_600_000);

console.log(`[web] ${config.appUrl} on ${server.hostname}:${server.port}${config.devLogin ? ", development sign-in on" : ""}`);

for (const signal of ["SIGINT", "SIGTERM"] as const) {
  process.once(signal, async () => {
    clearInterval(chores);
    // Live connections never finish by themselves, so give the rest a moment and then close.
    await Promise.race([server.stop(), Bun.sleep(3000)]);
    await server.stop(true);
    await sql.close({ timeout: 2 });
    process.exit(0);
  });
}
