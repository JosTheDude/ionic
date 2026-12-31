# Ionic: design scope, release one

The first build is smaller than this. See [mvp.md](mvp.md) for what it includes.

Ionic is a free, source-available command-line tool that answers two questions about your day: what did you work on, and what did your AI agents do without you? It tracks passively, keeps the evidence on your computer, and can explain every minute it counts.

It is based on "AI time tracker full design – Release one". The core idea is unchanged: **your time** is the headline, and agent time sits beside it, never added in. This version keeps most of that scope and changes the parts below.

## What changed from the original

| Original | Ionic | Why |
| --- | --- | --- |
| Over SSH, the tool sees AI tools only | Your laptop pairs with your servers in release one | If agents run on another machine, one side sees you and the other sees the agent. Neither can produce a correct day alone |
| A prompt means you were there | A prompt counts only if a person probably sent it | Scheduled jobs, background agents and other apps send prompts too |
| Sync sends totals | Sync sends which 10-second slices counted | Two totals can't be merged without double-counting. Two sets of slices can |
| Accuracy means users correct under 10% of blocks | Ionic also asks about random blocks | People only correct mistakes they notice, so corrections alone make the tool look better than it is |
| Profiles are private by default | Local use is private. An account gets a public page showing totals only, with an off switch at sign-up | The bounty asks for public-by-default profiles. Decided 31 December |
| Desktop app next, Hack Club features later | Hack Club submissions next, desktop app after | The bounty counts approved project hours, and a desktop app adds none |
| Cursor is one of three launch tools | Cursor comes last and is the first thing to cut | Pairing matters more, and you can't test Ionic on your own setup without it |

## Who it is for

1. **First:** people who use coding agents every day, often several at once, sometimes on a remote machine.
2. **Next:** Hack Club members submitting projects to programs that need hours they can trust.
3. **Later:** designers, writers and CAD users. App tracking covers them from the start, but release one is not tuned for them.

## Principles

- **Count a person's minute once.** Three agents and two computers still make one minute.
- **When unsure, don't count.** Mark it Unclear and let the person decide.
- **Every block says why.** If Ionic can't explain a block in one line, it can't count it.
- **Text never leaves the adapter.** Prompts, replies, code and file names are measured in memory, then dropped.
- **Rules can change; evidence can't.** Raw events are permanent, and results can always be recalculated.

## How counting works

Ionic splits the day into 10-second slices. Each slice gets one state and at most one project.

| State | Rule | Your time? |
| --- | --- | --- |
| **Working** | Input in the front app, with gaps of up to 60 seconds filled in | Yes |
| **Reviewing** | An agent's reply has arrived, its app is in front, and you gave input in the last 2 minutes. Capped by reply length, 10 minutes at most | Yes |
| **Unclear** | An app is in front and no agent is running, but there is too little input to tell | Only if you confirm it |
| **Agent alone** | An agent is running and you are not active. Watching it scroll counts here | No |
| **Away** | No input for 5 minutes and no agent running | No |

If several rules fit, the highest row wins. The numbers are first guesses. They live in one versioned rules file, and every result records the version that produced it.

### Which project gets the time

1. **Your correction** always wins.
2. **A prompt** assigns time to its session's folder, using the Git repository root.
3. **The active time just before a prompt**, up to 5 minutes, goes to that prompt's project too. You were probably reading or writing for it.
4. **An app rule** you set, such as "Figma belongs to Beam".
5. Otherwise the time is counted with no project, and the day view asks once.

Ionic can't see which terminal tab is in front, because it doesn't read window titles. Rules 2 and 3 work around that. The first build step tests whether they are good enough.

### Did a person send this prompt?

| Evidence | Result |
| --- | --- |
| Input on this or a paired computer just before the prompt | Counts, marked **seen** |
| The tool says it was typed, but no input was visible, such as from a phone | Counts a short estimate from prompt and reply length, marked **estimated** |
| Sent through another app, with no matching input | Unclear |
| Scheduled task, background agent or another session | Never counts |

This matters in practice. Claude Code's documentation says its prompt hook [also fires for scheduled tasks and background agents](https://code.claude.com/docs/en/hooks#userpromptsubmit). In a partial sample of logs on lioness, 847 prompts were marked as coming through an app (`sdk`) and only one as `typed`. The log alone can't say whether a person was behind those 847.

### Agent time

The headline is how long at least one agent was running, so five parallel agents for an hour show as one hour. The detail view shows the sum, 5 hours, and how much of it ran without you.

## What you see

```text
 Ionic   Thu 31 Dec                      You 2h 32m    Agents 1h 36m (45m alone)

 09:10  ████████████  ionic   Working      55m   input in Ghostty, 6 prompts
 10:05  ▓▓▓           ionic   Reviewing    12m   reply in front, scrolling
 10:17  ░░░░░░░░░░    ionic   Agent alone  45m   Claude Code running, no input
 11:02  ····          –       Unclear      18m   Firefox in front, little input
 11:20  ████████████  beam    Working   1h 25m   prompts on lioness, input here

 ↑↓ move   enter evidence   p project   s state   c confirm   ←→ day   ? help
```

- **States differ by fill and label**, not only color, so the view works in monochrome and for color-blind users. It also has a plain mode for screen readers and pipes.
- **Corrections take one key** and can be undone. A correction adds a record; it never edits the evidence.
- **No streaks, rankings or guilt.** The weekly recap compares you only with your own past weeks.
- **Status line:** `ionic 2h 32m · agents 1h 36m`. It reads a cached value, so it never slows a prompt.

### Commands

| Command | Result |
| --- | --- |
| `ionic` | Opens today |
| `ionic week` | Weekly recap |
| `ionic fix` | Corrects a block without opening the day view |
| `ionic check` | Asks about three random blocks and shows your accuracy so far |
| `ionic project` | Assigns apps and folders to projects |
| `ionic remote add <host>` | Pairs a server over SSH |
| `ionic status` | What is tracked, what isn't, and how to fix it |
| `ionic pause 1h` | Stops tracking for a set time |
| `ionic login` | Turns on sync and a profile |
| `ionic share` | Previews a corrected case, then sends it |
| `ionic export` | CSV or JSON |
| `ionic uninstall` | Removes the service and every hook it added; asks before deleting data |

`ion` is a short alias. Every command that prints data supports `--json`. Only `login` needs an account; `share` sends one case without one.

## How it fits together

```text
 front app + input ─┐
 Claude Code ───────┤                     ┌─ day view, commands, status line
 Codex ─────────────┼─► event log ─► rules ┤
 Cursor ────────────┤    (SQLite)         └─ optional sync ─► server ─► profile
 paired servers ────┘
```

One Rust binary holds the service, commands and terminal view. The commands talk to the service over a local socket that only your user can open. The desktop app will use the same one.

### Reading the computer

Ionic checks which app is in front and how long ago the last input was. It never installs a keyboard hook, so it can't see which keys you press. That should also give antivirus tools less to object to.

| System | Plan | Risk |
| --- | --- | --- |
| Windows | Front window's process, time since last input | Antivirus may still flag a new unsigned binary |
| macOS | Front app, time since last input | I found no Apple page confirming this needs no permission. Test it first |
| Linux, X11 | Active window and idle time | Low |
| Linux, Wayland | Varies by desktop. GNOME will probably need a small extension | High. [KDE declined](https://bugs.kde.org/show_bug.cgi?id=502647) the common window protocol, so it needs its own route |

Where the front app can't be read, Ionic falls back to AI tools only, and `ionic status` says so.

### Reading AI tools

Adapters turn each tool's activity into the same few events: session started, prompt sent, agent started, agent finished, lines changed. They hold no counting rules.

| Tool | Live | History | Watch out for |
| --- | --- | --- | --- |
| Claude Code | Hooks, run in the background where allowed | Session logs. The oldest on lioness is 30 days old | `Stop` doesn't fire when you interrupt, so `Interrupt` is needed too |
| Codex | Session logs, which record start and end times | Same logs | Codex [skips new hooks until you trust them](https://developers.openai.com/codex/hooks#review-and-trust-hooks), so hooks are an optional upgrade |
| Cursor | To be researched | To be researched | I couldn't load its hooks documentation |

Session logs are not a stable interface. Each adapter needs sample files per tool version, and an unknown format must show a warning in `ionic status` rather than count wrongly.

### Pairing with a server

`ionic remote add lioness` uses your existing SSH access. Ionic runs on both machines, and your laptop pulls agent events from the server and measures the clock difference. There is no account, open port or Ionic server involved. Your laptop does the counting, because it can see you.

This also covers apps such as T3 Code: the agent log is on the server, and the front app is on your laptop.

## Privacy and trust

| Where | What is there |
| --- | --- |
| Your computer | App names, input timing, agent events, folder paths, corrections |
| Server, if you sign in | Project names, counted slices, daily totals, hourly fingerprints |
| Public page | Name, daily and weekly totals. A project appears only when you publish it |
| Never stored | Keys pressed, prompts, replies, code, file names, window titles, URLs, screenshots |

Counted slices show the server when you were working. That is the cost of merging computers correctly, and the sign-up screen must say it plainly.

**Hourly fingerprints.** For signed-in users, each hour of events becomes one hash. Each event is salted separately, so you can later reveal one project's events and prove they belong to that hour without showing the rest.

A fingerprint proves a record existed at that time and hasn't changed since. It does **not** prove the record was true, because someone can run a modified client. Reviewers need to be told that, and submissions will need other evidence, such as Git history.

**Updates** are signed with both Ed25519 and ML-DSA, and the client requires both. Connections prefer hybrid post-quantum key exchange.

## Limits

- Under 1% CPU and 50 MB of memory in the background, on an old Windows laptop.
- Under 50 ms added to any AI tool action. If the service is down, hooks give up silently.
- Server cost well under the bounty's limit of $500 a month for 15,488 users. Slices take 45 bytes per project-hour, so one small server with Postgres should be enough. Load-test before the pilot.

## Build order

Each step has a test. Don't start the next until it passes.

1. **Capture.** App, input and Claude Code on all three systems. *Passes when* a hand-kept diary of one full day matches within 10%, and the macOS permission and Windows antivirus questions are answered.
2. **Day view, corrections and pairing.** *Passes when* you use it for five working days, including agents on lioness, and agree with the result.
3. **Codex, status line, `ionic check`, recap, then Cursor.** *Passes when* switching tools mid-project keeps one clean timeline.
4. **Accounts, sync, profile and fingerprints.** *Passes when* two computers used at once never double-count.
5. **Installer, updates, uninstall and landing page.** *Passes when* a stranger installs it alone on a clean Windows machine, and uninstalling leaves nothing behind.
6. **Beta, then launch.** *Passes when* 20 people have used it for a week and the top three complaints are fixed.

**If time runs short,** cut Cursor, then the recap, then GNOME Wayland. Never cut corrections, pairing, random checks or fingerprints.

## What waits

| Later | Comes back when |
| --- | --- |
| **Release two:** Hack Club sign-in, Git evidence, submissions and a review page | A pilot program agrees. Start asking during step 1 |
| **Release three:** desktop app with tray icon | Counting holds up in the beta, and signing accounts are paid for |
| Struggle score | There are 200 shared cases from at least 30 people |
| Stuck alerts | Repeat-loop detection proves right on real cases |
| More AI tools | Users ask, starting with the most requested |
| Browser extension and mobile | People keep using the desktop version |

Release one still records what a struggle score would need, such as repeated prompts and failed then fixed runs.

## How we know it works

| Measure | Target |
| --- | --- |
| Random blocks people agree with | 90% |
| Weekly active users | 50 |
| Still running after four weeks | 40% |
| Shared cases | 200, from at least 30 people |

These are starting guesses. Usage and retention can only be measured for beta testers and signed-in users. Ionic won't add hidden telemetry to count the rest.

## The bounty

[The rules](https://hackclub.enterprise.slack.com/archives/C01FXNNF6F2/p1795045121671029?thread_ts=1795045121.671029&cid=C01FXNNF6F2) give $10,000 to the first qualifying tracker used for 1,000 weighted projects.

**The license rules Ionic out for now.** The first requirement is AGPLv3, and Ionic uses FSL-1.1-ALv2 to stop competing services. The copyright holder can release it under the AGPL again to enter, as long as outside contributions allow it.

**Release one does not qualify either.** It still lacks submissions, outside review and Git integration, which are release two. Its live totals also need to meet the "real-time" dashboard rule.

**Ionic's case is better answers:** pairing your laptop with remote agents, a reason for every block, and a published accuracy figure.

**Check your eligibility.** Hack Club contractors can't log work hours on it, and staff who build it during the workday get $5,000 instead.

## Decisions for you

- [x] **Public or private profiles?** *Decided 31 Dec: public totals, with the off switch at sign-up.* I suggested public totals with a clear off switch at sign-up, because the bounty requires it. Users can be 13, so private is the safer choice if you drop the bounty.
- [x] **Is the bounty a goal?** *Decided 31 Dec: an additional goal. A simple, proper SaaS comes first.*
- [ ] **Is the `ionic` command worth the clash?** The [Ionic Framework](https://ionicframework.com/) already has a well-known `ionic` command, with about 74,000 npm downloads a week. The installer never replaces it: it installs ours as `ion` instead. The shared name may still confuse people in search and could raise a trademark question.
- [x] **Domain.** *Decided 31 Dec: `ionic.barnav.pizza`.*
- [ ] **The first 20 beta testers.**
