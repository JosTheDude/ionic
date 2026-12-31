import { SLICES_PER_HOUR } from "../masks.ts";
import { exampleDay } from "../sample.ts";
import { Lanes, Charge } from "../timeline.tsx";
import { Bars } from "./dashboard.tsx";
import type { Child } from "hono/jsx";
import type { Config } from "../config.ts";
import { duration } from "../days.ts";
import { CsrfField, page, type Viewer } from "../layout.tsx";
import type { ProfileStats, Project } from "../store.ts";
import { projectName } from "../store.ts";
import { ProfileBody } from "./profile.tsx";

const Alert = ({ children }: { children: Child }) => (
  <p class="alert" role="alert">
    {children}
  </p>
);

export function login(config: Config, options: { linking: boolean }) {
  return page({
    title: "Sign in to Ionic",
    config,
    viewer: null,
    children: (
      <div class="welcome">
        <h1>Sign in to Ionic</h1>
        <div class="narrow">
          <p>
            {options.linking
              ? "Sign in first, then approve the computer that is waiting."
              : "An account merges your computers into one day and gives you a page to share. Ionic works on your computer without one."}
          </p>
          {config.navauth ? (
            <a class="button primary" href="/oauth/navauth">
              Continue with Navauth
            </a>
          ) : (
            <Alert>Sign-in is not set up on this server.</Alert>
          )}
          <p class="quiet small">
            Navauth is the account service Ionic uses. It has no passwords. Ionic keeps the ID Navauth gives you and never sees your email address.
          </p>
          {config.devLogin && (
            <form method="post" action="/auth/dev" class="stack divided">
              <label for="name">Development sign-in</label>
              <div class="inline">
                <input id="name" name="name" value="demo" maxlength={39} required autocomplete="off" />
                <button class="button" type="submit">
                  Sign in
                </button>
              </div>
              <p class="quiet small">Only on this computer. It is turned off in production.</p>
            </form>
          )}
        </div>
        <figure class="merge-example">
          <figcaption>Example day</figcaption>
          {(["laptop", "server", undefined] as const).map(device => {
            const { hours, from, tz } = exampleDay(device);
            return (
              <div>
                <p>{device === "laptop" ? <><Charge lane="you" /> Laptop</> :
                  device === "server" ? <><Charge lane="agent" /> Server</> : "One day"}</p>
                <Lanes hours={hours} from={from + 9 * SLICES_PER_HOUR} to={from + 18 * SLICES_PER_HOUR} tz={tz}
                  size={device ? "small" : "large"} axis={!device} />
              </div>
            );
          })}
        </figure>
      </div>
    ),
  });
}

export interface WelcomeProps {
  config: Config;
  viewer: Viewer;
  handle: string;
  isPublic: boolean;
  example: ProfileStats;
  error?: { field: "handle" | "age"; message: string };
}

const HandleInput = ({ value, error }: { value: string; error?: string }) => (
  <input
    id="handle"
    name="handle"
    value={value}
    required
    minlength={2}
    maxlength={39}
    pattern="[A-Za-z0-9](?:[A-Za-z0-9\-]*[A-Za-z0-9])?"
    title="Letters, numbers and dashes, starting and ending with a letter or number"
    autocapitalize="none"
    autocomplete="off"
    spellcheck={false}
    data-handle-input
    aria-invalid={error ? "true" : undefined}
    aria-describedby={error ? "handle-help handle-error" : "handle-help"}
  />
);

export const HandleField = ({ value, error, host }: { value: string; error?: string; host: string }) => (
  <div class="field">
    <label for="handle">Handle</label>
    <HandleInput value={value} error={error} />
    <p class="quiet small" id="handle-help">
      Your page is at {host}/@<span data-handle-preview>{value}</span>
    </p>
    {error && (
      <p class="field-error" id="handle-error">
        {error}
      </p>
    )}
  </div>
);

export function welcome({ config, viewer, handle, isPublic, example, error }: WelcomeProps) {
  return page({
    title: "Set up your account, Ionic",
    config,
    viewer,
    children: (
      <div class="welcome">
        <h1>Set up your account</h1>
        <form method="post" action="/welcome" class="stack narrow">
          <CsrfField viewer={viewer} />
          <HandleField value={handle} error={error?.field === "handle" ? error.message : undefined} host={new URL(config.appUrl).host} />
          <label class="check">
            <input type="checkbox" name="public" value="1" role="switch" checked={isPublic} data-public-switch />
            <span>
              Public page
              <span class="quiet small">
                Anyone can see your handle and your daily and weekly totals. Project names stay hidden until you publish them one by one. You
                can turn this off at any time.
              </span>
            </span>
          </label>
          <label class="check">
            <input type="checkbox" name="age" value="1" required aria-describedby={error?.field === "age" ? "age-error" : undefined} />
            <span>
              I am 13 or older
              <span class="quiet small">You need to be to have an account. Ionic works on your computer without one.</span>
            </span>
          </label>
          {error?.field === "age" && (
            <p class="field-error" id="age-error">
              {error.message}
            </p>
          )}
          <div class="inline">
            <button class="button primary" type="submit">
              Create account
            </button>
            <button class="button" type="submit" formaction="/welcome/cancel" formnovalidate>
              Cancel and delete
            </button>
          </div>
          <p class="quiet small">
            Signed-in computers upload which 10-second slices counted, so this server can see when you were working. Other people can't.
          </p>
        </form>
        <section class="preview" aria-labelledby="preview-title" data-public-preview>
          <h2 id="preview-title">
            <span class="when-public">What anyone can see</span>
            <span class="when-private">With the page off, visitors get “page not found”</span>
          </h2>
          <p class="quiet small when-public">Example numbers. Weeks continue below in the same form.</p>
          <div class="frame when-public">
            <ProfileBody handle={handle || "you"} stats={example} names={new Map()} preview />
          </div>
        </section>
      </div>
    ),
  });
}

export interface LinkProps {
  config: Config;
  viewer: Viewer;
  request?: { code: string; name: string };
  error?: string;
  done?: "approved" | "denied";
}

export function link({ config, viewer, request, error, done }: LinkProps) {
  const body = done ? (
    <>
      <h1>{done === "approved" ? "Computer connected" : "Request declined"}</h1>
      <p>
        {done === "approved"
          ? "You can close this page and go back to your terminal. The first sync follows shortly."
          : "That computer was not given access to your account."}
      </p>
      <a class="button" href="/app">
        Open dashboard
      </a>
    </>
  ) : request ? (
    <>
      <h1>Connect this computer?</h1>
      <dl class="facts">
        <div>
          <dt>Computer</dt>
          <dd>{request.name}</dd>
        </div>
        <div>
          <dt>Code</dt>
          <dd class="mono code">{request.code}</dd>
        </div>
        <div>
          <dt>Account</dt>
          <dd>@{viewer.handle}</dd>
        </div>
      </dl>
      <p>
        Approve only if you just ran <code>ionic login</code> and your terminal shows this same code. If someone sent you this link, decline.
      </p>
      <form method="post" action="/link" class="inline">
        <CsrfField viewer={viewer} />
        <input type="hidden" name="code" value={request.code} />
        <button class="button primary" name="decision" value="approve" type="submit">
          Approve
        </button>
        <button class="button" name="decision" value="deny" type="submit">
          Decline
        </button>
      </form>
      <p class="quiet small">It will be able to upload counted time and read your handle. It can't see your other computers' time.</p>
    </>
  ) : (
    <>
      <h1>Connect a computer</h1>
      <p>
        Run <code>ionic login --server {config.appUrl}</code> on it, then enter the code it shows.
      </p>
      {error && <Alert>{error}</Alert>}
      <form method="get" action="/link" class="stack">
        <label for="code">Code</label>
        <div class="inline">
          <input id="code" name="code" class="mono" placeholder="XXXX-XXXX" maxlength={16} required autocapitalize="characters" autocomplete="off" spellcheck={false} />
          <button class="button primary" type="submit">
            Continue
          </button>
        </div>
      </form>
    </>
  );
  return page({ title: "Connect a computer, Ionic", config, viewer, children: <div class="narrow">{body}</div> });
}

export interface SettingsProps {
  config: Config;
  viewer: Viewer;
  handle: string;
  isPublic: boolean;
  projects: (Project & { you: number; agent: number })[];
  devices: { token: string | null; name: string; last_sync_at: Date | null; created_at: Date | null }[];
  seals: { count: number; latest: Date | null };
  message?: string;
  error?: { field: "handle" | "delete"; message: string };
}

const When = ({ at }: { at: Date }) => (
  <time datetime={at.toISOString()} data-ago>
    {at.toISOString().slice(0, 16).replace("T", " ")} UTC
  </time>
);

export function settings({ config, viewer, handle, isPublic, projects, devices, seals, message, error }: SettingsProps) {
  const host = new URL(config.appUrl).host;
  const most = Math.max(1, ...projects.flatMap(project => [project.you, project.agent]));
  return page({
    title: "Settings, Ionic",
    config,
    viewer,
    current: "settings",
    children: (
      <>
        <div class="page-head">
          <h1>Settings</h1>
        </div>
        {message && (
          <p class="notice" role="status">
            {message}
          </p>
        )}

        <section class="split" aria-labelledby="s-handle">
          <div class="split-head">
            <h2 id="s-handle">Handle</h2>
            <p>If you change it, links to your old address stop working and someone else can take it.</p>
          </div>
          <form method="post" action="/settings/handle" class="stack">
            <CsrfField viewer={viewer} />
            <HandleField value={handle} error={error?.field === "handle" ? error.message : undefined} host={host} />
            <div>
              <button class="button" type="submit">
                Save handle
              </button>
            </div>
          </form>
        </section>

        <section class="split" aria-labelledby="s-public">
          <div class="split-head">
            <h2 id="s-public">Public page</h2>
            <p>Shows your handle, daily and weekly totals, and the projects you publish.</p>
          </div>
          <form method="post" action="/settings/public" class="stack">
            <CsrfField viewer={viewer} />
            {isPublic ? (
              <p>
                <strong>On.</strong> Anyone can open <a href={`/@${handle}`}>{`${host}/@${handle}`}</a>
              </p>
            ) : (
              <p>
                <strong>Off.</strong> Visitors get “page not found”, the same as for a handle nobody has.
              </p>
            )}
            <div>
              <button class="button" type="submit" name="public" value={isPublic ? "0" : "1"}>
                {isPublic ? "Turn off" : "Turn on"}
              </button>
            </div>
          </form>
        </section>

        <section class="split" aria-labelledby="s-projects">
          <div class="split-head">
            <h2 id="s-projects">Projects</h2>
            <p>Publishing a project shows its name and both totals for the last 12 weeks on your public page.</p>
          </div>
          {projects.length === 0 ? (
            <p class="quiet">Projects appear here after the first sync.</p>
          ) : (
            <ul class="list">
              {projects.map((project) => (
                <li>
                  <div class="project-times">
                    <span class="item-name">{projectName(project)}</span>
                    <Bars you={project.you / most} agent={project.agent / most} />
                    <span class="quiet small">
                      {project.published ? "Published" : "Private"}, {duration(project.you)} of your time, {duration(project.agent)} of agent time
                    </span>
                  </div>
                  <form method="post" action="/settings/project">
                    <CsrfField viewer={viewer} />
                    <input type="hidden" name="project" value={project.id} />
                    <button
                      class="button"
                      name="published"
                      value={project.published ? "0" : "1"}
                      type="submit"
                      aria-label={`${project.published ? "Unpublish" : "Publish"} ${projectName(project)}`}
                    >
                      {project.published ? "Unpublish" : "Publish"}
                    </button>
                  </form>
                </li>
              ))}
            </ul>
          )}
        </section>

        <section class="split" aria-labelledby="s-devices">
          <div class="split-head">
            <h2 id="s-devices">Computers</h2>
            <p>Revoking one stops it from syncing. Time it already sent stays in your account.</p>
          </div>
          <div class="stack">
            {devices.length > 0 && (
              <ul class="list">
                {devices.map((device) => (
                  <li>
                    <div>
                      <span class="item-name">{device.name}</span>
                      <span class="quiet small">
                        {device.token === null && "Signed out. "}
                        {device.last_sync_at ? (
                          <>
                            Last synced <When at={device.last_sync_at} />
                          </>
                        ) : (
                          "Not synced yet"
                        )}
                      </span>
                    </div>
                    {device.token !== null && (
                      <form method="post" action="/settings/revoke">
                        <CsrfField viewer={viewer} />
                        <input type="hidden" name="device" value={device.token} />
                        <button class="button" type="submit" aria-label={`Revoke ${device.name}`}>
                          Revoke
                        </button>
                      </form>
                    )}
                  </li>
                ))}
              </ul>
            )}
            <p class="quiet">
              To add one, run <code>ionic login --server {config.appUrl}</code> on it.
            </p>
          </div>
        </section>

        <section class="split" aria-labelledby="s-seals">
          <div class="split-head">
            <h2 id="s-seals">Seals</h2>
            <p>One hash per hour of the events on your computer.</p>
          </div>
          <div class="stack">
            <p>
              {seals.latest ? (
                <>
                  <strong>{seals.count.toLocaleString("en-GB")}</strong> {seals.count === 1 ? "seal" : "seals"} recorded. The latest arrived{" "}
                  <When at={seals.latest} />.
                </>
              ) : (
                "No seals yet."
              )}
            </p>
            <p class="quiet">
              A seal proves that a record existed when it arrived here and has not changed since. It does not prove that the record was true,
              because anyone can run a modified copy of Ionic.
            </p>
          </div>
        </section>

        <section class="split" aria-labelledby="s-data">
          <div class="split-head">
            <h2 id="s-data">Your data</h2>
            <p>Everything this server holds about you, as one JSON file.</p>
          </div>
          <div>
            <a class="button" href="/settings/export" download>
              Download my data
            </a>
          </div>
        </section>

        <section class="split" aria-labelledby="s-delete">
          <div class="split-head">
            <h2 id="s-delete">Delete account</h2>
            <p>Removes your page, time, projects, computers and seals from this server straight away. It can't be undone.</p>
          </div>
          <form method="post" action="/settings/delete" class="stack" data-confirm={handle}>
            <CsrfField viewer={viewer} />
            <div class="field">
              <label for="confirm">
                Type <span class="mono">{handle}</span> to confirm
              </label>
              <input
                id="confirm"
                name="confirm"
                required
                autocomplete="off"
                autocapitalize="none"
                spellcheck={false}
                aria-describedby={error?.field === "delete" ? "delete-error" : "delete-help"}
              />
              {error?.field === "delete" && (
                <p class="field-error" id="delete-error">
                  {error.message}
                </p>
              )}
              <p class="quiet small" id="delete-help">
                Data on your own computers is not touched.
              </p>
            </div>
            <div>
              <button class="button" type="submit">
                Delete my account
              </button>
            </div>
          </form>
        </section>
      </>
    ),
  });
}

export const problem = (config: Config, viewer: Viewer | null, title: string, text: string) =>
  page({
    title: `${title}, Ionic`,
    config,
    viewer,
    children: (
      <div class="narrow">
        <h1>{title}</h1>
        <p>{text}</p>
        <a class="button" href={viewer?.handle ? "/app" : "/"}>
          {viewer?.handle ? "Go to dashboard" : "Go to the home page"}
        </a>
      </div>
    ),
  });
