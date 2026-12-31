import type { Config } from "../config.ts";
import { duration } from "../days.ts";
import { page, type Viewer } from "../layout.tsx";
import { totals } from "../merge.ts";
import { exampleDay } from "../sample.ts";
import { DayTimeline, SliceSheet, Swatch } from "../timeline.tsx";

export const CopyIcon = () => (
  <svg class="icon" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
    <rect x="5.75" y="5.75" width="7.5" height="7.5" rx="1.5" />
    <path d="M3.5 10.25h-.25a1.5 1.5 0 0 1-1.5-1.5v-5.5a1.5 1.5 0 0 1 1.5-1.5h5.5a1.5 1.5 0 0 1 1.5 1.5v.25" />
  </svg>
);

export const Command = ({ text, prompt = "$" }: { text: string; prompt?: string }) => (
  <div class="command">
    <code tabindex={0}>
      <span class="prompt" aria-hidden="true">
        {prompt}{" "}
      </span>
      {text}
    </code>
    <button type="button" class="copy" data-copy={text} hidden>
      <CopyIcon />
      <span data-copy-label>Copy</span>
    </button>
  </div>
);

/** Radio buttons, so the choice works with the keyboard and without scripts. */
export const Install = ({ appUrl }: { appUrl: string }) => (
  <fieldset class="install">
    <legend class="sr">Your system</legend>
    <div class="segments">
      <label>
        <input type="radio" name="system" value="unix" checked />
        <span>macOS and Linux</span>
      </label>
      <label>
        <input type="radio" name="system" value="windows" />
        <span>Windows</span>
      </label>
    </div>
    <div class="for-unix">
      <Command text={`curl -fsSL ${appUrl}/install.sh | sh`} />
    </div>
    <div class="for-windows">
      <Command text={`irm ${appUrl}/install.ps1 | iex`} prompt=">" />
    </div>
  </fieldset>
);

const STATES: { name: string; swatch: string; rule: string; counts: string }[] = [
  {
    name: "Working",
    swatch: "working",
    rule: "You used the keyboard or mouse, with gaps of up to 60 seconds filled in.",
    counts: "Your time",
  },
  {
    name: "Reviewing",
    swatch: "reviewing",
    rule: "An agent has replied and you were active in the last 2 minutes. Capped by the length of the reply, 10 minutes at most.",
    counts: "Your time",
  },
  {
    name: "Unclear",
    swatch: "unclear",
    rule: "An app is open in front of you and no agent is running, but there is too little input to tell.",
    counts: "Only if you confirm it",
  },
  { name: "Agent alone", swatch: "alone", rule: "An agent is running and you are not active. Watching it counts here.", counts: "Agent time" },
  { name: "Away", swatch: "away", rule: "No input, and no agent running.", counts: "Not counted" },
];

const StateSwatch = ({ kind }: { kind: string }) => (
  <svg class={`state ${kind}`} width="56" height="24" aria-hidden="true">
    <rect x="0.5" y="0.5" width="55" height="23" fill={kind === "alone" ? "url(#dither)" : kind === "reviewing" ? "url(#dither-dense)" : undefined} />
  </svg>
);

export function landing(config: Config, viewer: Viewer | null) {
  const example = exampleDay();
  const sum = totals(example.hours, example.from, example.to);
  return page({
    title: "Ionic: time tracking for people who work with AI agents",
    description: "See what you worked on, and what your AI agents did without you. Free and open source.",
    config,
    viewer,
    index: true,
    opening: (
      <section class="hero">
        <canvas class="sky-field" data-field aria-hidden="true"></canvas>
        <div class="wrap">
          <h1>See what you worked on, and what your agents did without you.</h1>
          <p class="lead">
            Ionic is a free command-line time tracker for people who work with AI agents. It runs in the background, counts each of your
            minutes once, and keeps agent time separate.
          </p>
          <Install appUrl={config.appUrl} />
          <p class="small">Works with Claude Code and Codex for now. No account needed.</p>
          <button type="button" class="pause" data-field-pause hidden>
            Pause
          </button>
        </div>
      </section>
    ),
    children: (
      <>
        <section class="example" aria-labelledby="example-title">
          <div class="card">
            <div class="card-head">
              <h2 id="example-title">An example day</h2>
              <p class="legend">
                <span>
                  <Swatch lane="you" />
                  Your time <strong>{duration(sum.you)}</strong>
                </span>
                <span>
                  <Swatch lane="agent" />
                  Agent time <strong>{duration(sum.agent)}</strong>, {duration(sum.alone)} without you
                </span>
              </p>
            </div>
            <DayTimeline {...example} animate />
          </div>
        </section>

        <section class="card slices" aria-labelledby="slices">
          <div class="card-head">
            <h2 id="slices">The same day, slice by slice</h2>
            <p class="quiet small">One row is an hour. 360 slices across, 10 seconds each.</p>
          </div>
          <SliceSheet {...example} />
        </section>

        <section class="split" aria-labelledby="counting">
          <div class="split-head">
            <h2 id="counting">How counting works</h2>
            <p>
              Ionic cuts the day into 10-second slices and gives each one a state. If several fit, the one highest in this list wins. When it
              isn't sure, it doesn't count.
            </p>
          </div>
          <ul class="states">
            {STATES.map((state) => (
              <li>
                <StateSwatch kind={state.swatch} />
                <div>
                  <h3>{state.name}</h3>
                  <p>{state.rule}</p>
                </div>
                <span class="counts">{state.counts}</span>
              </li>
            ))}
          </ul>
          <p class="split-note">
            Three agents and two computers still make one minute of your time. Scheduled jobs and background agents never add to it, and you
            can correct any block.
          </p>
        </section>

        <section class="split" aria-labelledby="privacy">
          <div class="split-head">
            <h2 id="privacy">What leaves your computer</h2>
            <p>Nothing, unless you sign in. An account is for merging computers and for a page you can share.</p>
          </div>
          <div class="pair">
            <div>
              <h3>Stays on your computer</h3>
              <ul class="plain">
                <li>Which app was in front, and when there was input</li>
                <li>When agents started and finished</li>
                <li>Folder paths</li>
                <li>Your corrections</li>
              </ul>
            </div>
            <div>
              <h3>Uploaded if you sign in</h3>
              <ul class="plain">
                <li>Which 10-second slices counted, for you and for agents</li>
                <li>Project names, private until you publish one</li>
                <li>Device names and your timezone</li>
                <li>One hash per hour, called a seal</li>
              </ul>
            </div>
            <div class="wide-cell">
              <h3>Never recorded</h3>
              <p>
                Which keys you press, prompts, replies, code, file names, window titles, URLs or screenshots. Prompts and replies are measured
                for length, then dropped.
              </p>
            </div>
          </div>
          <p class="split-note">
            Uploaded slices do show the server when you were working. That is what it takes to merge two computers without counting a minute
            twice.
          </p>
        </section>

        <section class="split" aria-labelledby="remote">
          <div class="split-head">
            <h2 id="remote">Agents on another machine</h2>
            <p>
              If your agents run on a server, your laptop sees you and the server sees them. Pair the two over the SSH access you already have,
              and Ionic puts both on one day.
            </p>
          </div>
          <div class="split-body">
            <Command text="ionic remote add my-server" />
            <p class="quiet">
              Install Ionic on both, then run this on your laptop. It needs no account and opens no port. Use the host name you would give{" "}
              <code>ssh</code>.
            </p>
          </div>
        </section>

        <section class="split" aria-labelledby="source">
          <div class="split-head">
            <h2 id="source">Free and open source</h2>
          </div>
          <div class="split-body">
            <p>
              The command-line tool and this website are both under the AGPLv3. You can read how every minute is counted, change it, and run
              your own server.
            </p>
            <p>
              <a href={config.sourceUrl}>Read the source</a>
            </p>
          </div>
        </section>
      </>
    ),
  });
}
