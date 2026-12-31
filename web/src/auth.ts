import { createHash, createHmac } from "node:crypto";
import { createRemoteJWKSet, customFetch, jwtVerify } from "jose";
import type { Config } from "./config.ts";
import { newSecret, sameText } from "./security.ts";

/**
 * Sign-in through Navauth: OpenID Connect code flow with state, nonce and S256 PKCE.
 * The ID token is checked once. No Navauth token is ever stored.
 */

/** Marks development accounts. A real subject that starts with it is refused, so the two can't collide. */
const DEV_PREFIX = "dev:";
export const devSubject = (name: string): string => DEV_PREFIX + name;

const TIMEOUT_MS = 10_000;
const DISCOVERY_MS = 60 * 60 * 1000;

export interface Person {
  subject: string;
  name: string | null;
}

/** What the browser holds, in an HttpOnly cookie, between leaving and coming back. */
export interface Attempt {
  state: string;
  nonce: string;
  verifier: string;
}

/** Navauth is up but turned us away for now. */
export class Busy extends Error {}

/** The parser's own message can quote the body, which may hold a token, so it is replaced. */
async function readJson(answer: Response): Promise<Record<string, unknown>> {
  const value: unknown = await answer.json().catch(() => null);
  if (typeof value !== "object" || value === null) throw new Error("the answer was not JSON");
  return value as Record<string, unknown>;
}

interface Provider {
  authorize: string;
  token: string;
  keys: ReturnType<typeof createRemoteJWKSet>;
}

export class Navauth {
  #provider: { value: Promise<Provider>; until: number } | undefined;

  constructor(
    readonly settings: NonNullable<Config["navauth"]>,
    readonly appUrl: string,
    readonly request: typeof fetch,
  ) {}

  get callback(): string {
    return `${this.appUrl}/oauth/navauth/callback`;
  }

  /** Signed, so a made-up cookie can't use up the requests Navauth allows this server. */
  pack({ state, nonce, verifier }: Attempt): string {
    const value = [state, nonce, verifier].join(".");
    return `${value}.${this.#seal(value)}`;
  }

  unpack(cookie: string | undefined, givenState: string): Attempt | null {
    const [state, nonce, verifier, seal, extra] = (cookie ?? "").split(".");
    if (!state || !nonce || !verifier || !seal || extra !== undefined) return null;
    if (!sameText(seal, this.#seal([state, nonce, verifier].join("."))) || !sameText(state, givenState)) return null;
    return { state, nonce, verifier };
  }

  #seal(value: string): string {
    return createHmac("sha256", this.settings.secret).update(`ionic sign-in attempt:${value}`).digest("base64url");
  }

  async begin(): Promise<{ attempt: Attempt; url: string }> {
    const { authorize } = await this.#discover();
    const attempt = { state: newSecret(), nonce: newSecret(), verifier: newSecret() };
    const url = new URL(authorize);
    for (const [key, value] of Object.entries({
      response_type: "code",
      client_id: this.settings.id,
      redirect_uri: this.callback,
      scope: "openid profile",
      state: attempt.state,
      nonce: attempt.nonce,
      code_challenge: createHash("sha256").update(attempt.verifier).digest("base64url"),
      code_challenge_method: "S256",
    })) {
      url.searchParams.set(key, value);
    }
    return { attempt, url: url.href };
  }

  async finish(code: string, attempt: Attempt): Promise<Person> {
    const { token, keys } = await this.#discover();
    const { id, secret, issuer } = this.settings;
    const answer = await this.request(token, {
      method: "POST",
      headers: {
        Accept: "application/json",
        // Both halves are form-encoded before base64 (RFC 6749, section 2.3.1).
        Authorization: `Basic ${Buffer.from(`${encodeURIComponent(id)}:${encodeURIComponent(secret)}`).toString("base64")}`,
      },
      body: new URLSearchParams({
        grant_type: "authorization_code",
        code,
        redirect_uri: this.callback,
        code_verifier: attempt.verifier,
      }),
      redirect: "error",
      signal: AbortSignal.timeout(TIMEOUT_MS),
    });
    if (answer.status === 429) throw new Busy("the token endpoint answered 429");
    if (!answer.ok) throw new Error(`the token endpoint answered ${answer.status}`);
    const grant = await readJson(answer);
    if (typeof grant.id_token !== "string") throw new Error("no ID token came back");

    const { payload } = await jwtVerify(grant.id_token, keys, {
      issuer,
      audience: id,
      algorithms: ["EdDSA"],
      requiredClaims: ["sub", "iat", "exp", "nonce"],
      maxTokenAge: "10m",
      clockTolerance: 30,
    });
    if (typeof payload.nonce !== "string" || !sameText(payload.nonce, attempt.nonce)) throw new Error("the nonce does not match");
    // With several audiences, only the party named in azp may use the token.
    if ((Array.isArray(payload.aud) && payload.aud.length > 1) || payload.azp !== undefined) {
      if (payload.azp !== id) throw new Error("the ID token was made for another app");
    }
    const subject = payload.sub;
    if (!subject || subject.length > 255 || subject.startsWith(DEV_PREFIX)) throw new Error("the subject is not usable");
    return { subject, name: typeof payload.name === "string" ? payload.name : null };
  }

  /** Shared by everyone signing in, refreshed hourly, and never remembered when it fails. */
  #discover(): Promise<Provider> {
    if (this.#provider && this.#provider.until > Date.now()) return this.#provider.value;
    const value = this.#fetchProvider();
    const entry = { value, until: Date.now() + DISCOVERY_MS };
    this.#provider = entry;
    value.catch(() => {
      if (this.#provider === entry) this.#provider = undefined;
    });
    return value;
  }

  async #fetchProvider(): Promise<Provider> {
    const { issuer } = this.settings;
    const answer = await this.request(`${issuer}/.well-known/openid-configuration`, {
      headers: { Accept: "application/json" },
      redirect: "error",
      signal: AbortSignal.timeout(TIMEOUT_MS),
    });
    if (!answer.ok) throw new Error(`discovery answered ${answer.status}`);
    const found = await readJson(answer);
    if (found.issuer !== issuer) throw new Error("discovery names another issuer");
    // Navauth serves everything from one origin, so the client secret never goes anywhere else.
    const endpoint = (name: string): string => {
      const url = new URL(String(found[name]));
      if (url.origin !== new URL(issuer).origin) throw new Error(`${name} is on another origin`);
      return url.href;
    };
    return {
      authorize: endpoint("authorization_endpoint"),
      token: endpoint("token_endpoint"),
      keys: createRemoteJWKSet(new URL(endpoint("jwks_uri")), {
        [customFetch]: (url, options) => this.request(url, options),
        timeoutDuration: TIMEOUT_MS,
      }),
    };
  }
}
