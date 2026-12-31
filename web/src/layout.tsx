import { html } from "hono/html";
import type { Child } from "hono/jsx";
import { asset } from "./assets.ts";
import type { Config } from "./config.ts";
import { Patterns } from "./timeline.tsx";

export interface Viewer {
  handle: string | null;
  csrf: string;
}

/** A clock ring with a gap, and a hand whose dot has just left through it. */
export const Mark = () => (
  <svg class="mark" width="24" height="24" viewBox="0 0 24 24" aria-hidden="true">
    <path d="M18.18 12.87A7.6 7.6 0 1 1 11.13 5.82M10.6 13.4L13.57 10.43" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" />
    <circle cx="18.80" cy="5.20" r="2.3" fill="currentColor" />
  </svg>
);

export const CsrfField = ({ viewer }: { viewer: Viewer }) => <input type="hidden" name="csrf" value={viewer.csrf} />;

interface Props {
  title: string;
  description?: string;
  config: Config;
  viewer: Viewer | null;
  current?: "app" | "settings";
  /** Let search engines keep the page. */
  index?: boolean;
  /** Full-width opening section, above the column. The header sits on top of it. */
  opening?: Child;
  children?: Child;
}

export function page({ title, description, config, viewer, current, index, opening, children }: Props) {
  const signedIn = viewer?.handle;
  return html`<!DOCTYPE html>${(
    <html lang="en">
      <head>
        <meta charset="utf-8" />
        <meta name="viewport" content="width=device-width, initial-scale=1" />
        <meta name="color-scheme" content="light dark" />
        <title>{title}</title>
        {description && <meta name="description" content={description} />}
        {!index && <meta name="robots" content="noindex" />}
        <link rel="icon" href={asset("favicon.svg")} type="image/svg+xml" />
        <link rel="preload" href={asset("display.woff2")} as="font" type="font/woff2" crossorigin="" />
        <link rel="stylesheet" href={asset("app.css")} />
        <script type="module" src={asset("app.js")}></script>
        {opening && <script type="module" src={asset("field.js")}></script>}
      </head>
      <body class={opening ? "has-opening" : undefined}>
        <a class="skip" href="#main">
          Skip to content
        </a>
        <Patterns />
        <header class="top">
          <div class="wrap">
            <a class="brand" href={signedIn ? "/app" : "/"}>
              <Mark />
              Ionic
            </a>
            <nav aria-label="Main">
              {signedIn ? (
                <>
                  <a href="/app" aria-current={current === "app" ? "page" : undefined}>
                    Dashboard
                  </a>
                  <a href="/settings" aria-current={current === "settings" ? "page" : undefined}>
                    Settings
                  </a>
                </>
              ) : (
                <a href={config.sourceUrl}>Source</a>
              )}
              {viewer ? (
                <form method="post" action="/logout">
                  <CsrfField viewer={viewer} />
                  <button class="link" type="submit">
                    Sign out
                  </button>
                </form>
              ) : (
                <a href="/login">Sign in</a>
              )}
            </nav>
          </div>
        </header>
        <main id="main" tabindex={-1}>
          {opening}
          <div class="column">{children}</div>
        </main>
        <footer class="bottom">
          <div class="wrap">
            <span>Ionic is free software under the AGPLv3.</span>
            <a href={config.sourceUrl}>Source code</a>
          </div>
          {opening && (
            <p class="wordmark" aria-hidden="true">
              ionic
            </p>
          )}
        </footer>
      </body>
    </html>
  )}`;
}
