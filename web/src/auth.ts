import { createHash } from "node:crypto";
import type { Config } from "./config.ts";
import { newSecret } from "./security.ts";

/** GitHub sign-in: state, PKCE and no scopes. The access token is used once and never stored. */

export interface GitHubUser {
  id: number;
  login: string;
}

export function beginGitHub(config: Config) {
  const state = newSecret();
  const verifier = newSecret();
  const query = new URLSearchParams({
    client_id: config.github!.id,
    redirect_uri: `${config.appUrl}/oauth/github/callback`,
    state,
    code_challenge: createHash("sha256").update(verifier).digest("base64url"),
    code_challenge_method: "S256",
  });
  return { state, verifier, url: `https://github.com/login/oauth/authorize?${query}` };
}

export async function finishGitHub(config: Config, code: string, verifier: string, request: typeof fetch): Promise<GitHubUser> {
  const signal = AbortSignal.timeout(10_000);
  const answer = await request("https://github.com/login/oauth/access_token", {
    method: "POST",
    headers: { Accept: "application/json" },
    body: new URLSearchParams({
      client_id: config.github!.id,
      client_secret: config.github!.secret,
      code,
      redirect_uri: `${config.appUrl}/oauth/github/callback`,
      code_verifier: verifier,
    }),
    signal,
  });
  const grant = (await answer.json()) as { access_token?: unknown; error?: unknown };
  if (typeof grant.access_token !== "string") throw new Error(`GitHub refused the code: ${String(grant.error)}`);

  const reply = await request("https://api.github.com/user", {
    headers: { Authorization: `Bearer ${grant.access_token}`, Accept: "application/vnd.github+json", "User-Agent": "ionic-web" },
    signal,
  });
  const user = (await reply.json()) as { id?: unknown; login?: unknown };
  if (!reply.ok || typeof user.id !== "number" || !Number.isSafeInteger(user.id) || user.id <= 0 || typeof user.login !== "string") {
    throw new Error(`GitHub did not return a user (${reply.status})`);
  }
  return { id: user.id, login: user.login };
}

/** A stable negative id for a development account, so it can never collide with GitHub. */
export const devId = (name: string): number => -createHash("sha256").update(name).digest().readUIntBE(0, 6) - 1;
