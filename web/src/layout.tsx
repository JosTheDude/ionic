import { html } from "hono/html";
import type { Child } from "hono/jsx";
import { asset } from "./assets.ts";
import type { Config } from "./config.ts";
import { Patterns } from "./timeline.tsx";

export interface Viewer {
  handle: string | null;
  csrf: string;
}

/** The name. Its two i's carry the two charges: plus for you, minus for agents. */
export const Wordmark = ({ class: name = "" }: { class?: string }) => (
  <svg class={`wordmark ${name}`} viewBox="1.2 15.2 264.6 86.3" role="img" aria-label="Ionic">
    <path d="M5.2 100V48.6H24.6V100ZM64.2 101.2Q57.3 101.2 51 99.5Q44.7 97.7 39.8 94.3Q34.8 90.9 31.9 85.9Q29.1 80.9 29.1 74.3Q29.1 65.5 33.8 59.5Q38.4 53.5 46.4 50.5Q54.4 47.4 64.2 47.4Q74 47.4 82 50.5Q89.9 53.5 94.6 59.5Q99.2 65.5 99.2 74.3Q99.2 80.9 96.3 85.9Q93.5 90.9 88.6 94.3Q83.6 97.7 77.3 99.5Q71 101.2 64.2 101.2ZM64.2 88Q71.2 88 75.5 84.3Q79.7 80.7 79.7 74.8V73.8Q79.7 67.8 75.5 64.2Q71.2 60.6 64.2 60.6Q57.2 60.6 52.9 64.2Q48.6 67.8 48.6 73.8V74.8Q48.6 80.7 52.9 84.3Q57.2 88 64.2 88ZM103.7 100V48.6H122.8V53.5Q129.2 47.4 141.6 47.4Q145.7 47.4 150 48.3Q154.3 49.2 157.9 51.4Q161.5 53.7 163.8 57.6Q166 61.6 166 67.6V100H146.6V69.6Q146.6 65 143.4 63Q140.2 60.9 134.9 60.9Q129.6 60.9 126.4 63Q123.2 65 123.1 69.6V100ZM172.4 100V48.6H191.8V100ZM231 101.2Q224.3 101.2 218.1 99.5Q211.9 97.7 206.9 94.3Q202 90.9 199.1 85.9Q196.2 80.9 196.2 74.3Q196.2 65.5 200.9 59.5Q205.6 53.5 213.6 50.5Q221.5 47.4 231 47.4Q238.6 47.4 245.3 49.5Q252.1 51.5 256.9 55.8Q261.6 60.2 263.1 67.1L245.1 69Q243.6 65.2 240.1 62.9Q236.5 60.6 230.9 60.6Q223.9 60.6 219.8 64.2Q215.7 67.9 215.7 73.8V74.8Q215.7 80.6 219.8 84.3Q223.9 88 230.9 88Q236.5 88 240.1 85.7Q243.6 83.4 245.1 79.6L263.1 81.5Q261.6 88.4 256.9 92.8Q252.1 97.1 245.3 99.2Q238.6 101.2 231 101.2Z" fill="currentColor" />
    <path class="plus" d="M1.2 24.4h27.4v9.0h-27.4zM10.4 15.2h9v27.4h-9z" />
    <path class="minus" d="M168.4 24.4h27.4v9.0h-27.4z" />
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
        <link rel="preload" href={asset("sans.woff2")} as="font" type="font/woff2" crossorigin="" />
        <link rel="stylesheet" href={asset("app.css")} />
        <script type="module" src={asset("app.js")}></script>
        {opening && <script type="module" src={asset("field.js")}></script>}
      </head>
      <body>
        <a class="skip" href="#main">
          Skip to content
        </a>
        <Patterns />
        <header class="top">
          <div class="wrap">
            <a class="brand" href={signedIn ? "/app" : "/"}>
              <Wordmark />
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
            <span>The source is open to read, under the FSL.</span>
            <a href={config.sourceUrl}>Source code</a>
          </div>
          {opening && (
            <div class="colophon" aria-hidden="true">
              <Wordmark />
            </div>
          )}
        </footer>
      </body>
    </html>
  )}`;
}
