import { createHash } from "node:crypto";

const root = (path: string) => new URL(`../${path}`, import.meta.url).pathname;

/** The only files served from disk, by public name. There is no path to traverse. */
const FILES: Record<string, { path: string; type: string }> = {
  "app.css": { path: root("public/app.css"), type: "text/css; charset=utf-8" },
  "app.js": { path: root("public/app.js"), type: "text/javascript; charset=utf-8" },
  "field.js": { path: root("public/field.js"), type: "text/javascript; charset=utf-8" },
  "favicon.svg": { path: root("public/favicon.svg"), type: "image/svg+xml" },
  "display.woff2": { path: root("node_modules/@fontsource/special-gothic-expanded-one/files/special-gothic-expanded-one-latin-400-normal.woff2"), type: "font/woff2" },
  "sans.woff2": { path: root("node_modules/@fontsource-variable/special-gothic/files/special-gothic-latin-wght-normal.woff2"), type: "font/woff2" },
  "sans-ext.woff2": { path: root("node_modules/@fontsource-variable/special-gothic/files/special-gothic-latin-ext-wght-normal.woff2"), type: "font/woff2" },
  "mono.woff2": { path: root("node_modules/@fontsource-variable/martian-mono/files/martian-mono-latin-wdth-normal.woff2"), type: "font/woff2" },
};

const loaded = new Map<string, { bytes: Uint8Array<ArrayBuffer>; type: string; version: string }>();
// Last, because it names the versions of the fonts it loads.
const names = Object.keys(FILES).sort((a, b) => Number(a === "app.css") - Number(b === "app.css"));
for (const name of names) {
  const file = FILES[name]!;
  let bytes = await Bun.file(file.path).bytes();
  if (name === "app.css") {
    const css = new TextDecoder().decode(bytes).replace(/\/assets\/([\w.-]+)/g, (_, font: string) => asset(font));
    bytes = new TextEncoder().encode(css);
  }
  loaded.set(name, { bytes, type: file.type, version: createHash("sha256").update(bytes).digest("hex").slice(0, 12) });
}

/** Address of an asset. It changes with the content, so browsers can keep it forever. */
export function asset(name: string): string {
  return `/assets/${name}?v=${loaded.get(name)!.version}`;
}

export function serveAsset(name: string, version: string | undefined): Response | null {
  const file = loaded.get(name);
  if (!file) return null;
  const cache = version === file.version ? "public, max-age=31536000, immutable" : "public, max-age=300";
  return new Response(file.bytes, { headers: { "Content-Type": file.type, "Cache-Control": cache } });
}

/** The install scripts, with the address of this server filled in. */
export async function installScript(name: "install.sh" | "install.ps1", appUrl: string): Promise<string | null> {
  const file = Bun.file(root(`public/${name}`));
  if (!(await file.exists())) return null;
  return (await file.text()).replaceAll("__APP_URL__", appUrl);
}
