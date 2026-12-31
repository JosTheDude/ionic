# Ionic web

The website, dashboard, public pages and sync API for [Ionic](../docs/mvp.md). One Bun server and one Postgres database.

## Run it here

You need Bun 1.4 and a Postgres 18 database.

```sh
bun install
docker run -d --name ionic-dev-pg -m 512m -e POSTGRES_PASSWORD=<password> -p 127.0.0.1:5455:5432 postgres:18-alpine
cp .env.example .env    # use the development block at the bottom
bun run seed            # demo account, twelve weeks from two computers
bun run dev             # http://localhost:3460
```

Sign in at `/login` with the development name `demo`. Any other name makes a new account. Development sign-in needs `DEV_LOGIN=1`, a local `APP_URL` and `NODE_ENV` other than `production`; the server refuses to start with it in production.

| Command | Result |
| --- | --- |
| `bun test` | Unit and integration tests. They recreate a database called `ionic_test` on the same Postgres server |
| `bun run check` | Type check |
| `bun run seed` | Replaces the demo account and prints sign-in instructions |

Migrations in `migrations/` run at start, in name order, once each. Never edit one that has shipped; add another.

## Register Ionic with Navauth

People sign in through [Navauth](https://auth.barnav.pizza), an OpenID Connect provider. An admin registers Ionic there once:

1. Open `/admin` on Navauth and add a confidential app.
2. Redirect URLs: `<APP_URL>/oauth/navauth/callback`, plus `http://localhost:3460/oauth/navauth/callback` for development.
3. Scopes: `openid` and `profile`.
4. Put the values in `.env` as `NAVAUTH_CLIENT_ID` and `NAVAUTH_CLIENT_SECRET`. Set `NAVAUTH_ISSUER` if you run your own Navauth.

Ionic checks the signed ID token, keeps its subject, uses the name once to suggest a handle, and stores no Navauth token. In development, open the site at `localhost`, not `127.0.0.1`.

## Deploy

```sh
cp .env.example .env && chmod 600 .env    # fill in the first block
docker compose up -d --build
curl http://localhost:3460/healthz
```

The app listens on 127.0.0.1 only. Put a TLS proxy in front. For nginx:

```nginx
location / {
    proxy_pass http://127.0.0.1:3460;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    client_max_body_size 3m;
}
location = /app/events {
    proxy_pass http://127.0.0.1:3460;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_buffering off;
    proxy_read_timeout 1h;
}
```

Turn on `gzip` for HTML, CSS and JavaScript. If another proxy such as Cloudflare sits in front of nginx, set up nginx's `real_ip` module, or everyone behind it shares one rate limit.

- **One instance only.** Rate limits and live updates are kept in memory.
- **Back up** with `docker compose exec db pg_dump -U ionic ionic`.
- `public/install.sh` and `public/install.ps1` are served with `__APP_URL__` replaced by `APP_URL`.
