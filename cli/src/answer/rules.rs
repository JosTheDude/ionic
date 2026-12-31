//! The counting rules. Pure: the same evidence always gives the same answer.
//! The Counting section of docs/mvp.md is the specification.

use crate::model::{
    Block, Correction, Event, Kind, Origin, Project, SLICE_SECS, Slice, State, slice_of,
};
use std::collections::HashMap;

/// Bump when any constant or rule below changes.
pub const RULES_VERSION: u32 = 2;

const WORKING_GAP: Slice = 60 / SLICE_SECS;
const REVIEW_INPUT_AGE: Slice = 120 / SLICE_SECS;
const REVIEW_BASE_SECS: f64 = 20.0;
const READ_WORDS_PER_SEC: f64 = 4.0;
const REVIEW_CAP_SECS: f64 = 600.0;
const PROMPT_INPUT_NEAR: Slice = 120 / SLICE_SECS;
const TYPE_SECS_PER_WORD: f64 = 1.5;
const ESTIMATE_CAP_SECS: f64 = 300.0;
const UNCLEAR_TO: Slice = 300 / SLICE_SECS;
const BEFORE_PROMPT: Slice = 300 / SLICE_SECS;
const AFTER_PROMPT: Slice = 30 * 60 / SLICE_SECS;
/// The desktop is written at least once a minute, so anything older than this
/// means the computer slept or capture stopped.
const DESKTOP_FRESH: Slice = 90 / SLICE_SECS;
/// No event affects a slice further away than this. It is what lets a day be
/// graded alone and still agree with the week around it.
pub const REACH: Slice = 24 * 3600 / SLICE_SECS;
/// Blocks shorter than this are folded into a neighbour, for display only.
const FLICKER: Slice = 60 / SLICE_SECS;

/// Apps where the front window is probably the session you last prompted.
const PROMPT_APPS: &[&str] = &[
    "alacritty",
    "black box",
    "chatgpt",
    "claude",
    "cmd",
    "codex",
    "console",
    "conhost",
    "cursor",
    "foot",
    "ghostty",
    "gnome terminal",
    "gnome-terminal",
    "gnome-terminal-server",
    "hyper",
    "iterm",
    "iterm2",
    "kgx",
    "kitty",
    "konsole",
    "powershell",
    "ptyxis",
    "pwsh",
    "rio",
    "st",
    "t3 code",
    "t3code",
    "tabby",
    "terminal",
    "terminator",
    "tilix",
    "warp",
    "wezterm",
    "wezterm-gui",
    "windows terminal",
    "windowsterminal",
    "xfce4-terminal",
    "xterm",
];

pub type AppRules = HashMap<String, Project>;

/// App names differ in case and suffix between systems, so rules compare this.
pub fn app_key(app: &str) -> String {
    let app = app.trim().to_lowercase();
    // `com.mitchellh.ghostty` is what Linux reports for some apps.
    let tail = if app.matches('.').count() >= 2 {
        app.rsplit('.').next().unwrap_or(&app)
    } else {
        &app
    };
    tail.trim_end_matches(".exe").to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reason {
    Input,
    Reply,
    Estimate,
    FewInputs,
    AppPrompt,
    Turn,
    Nothing,
    You,
}

/// One graded slice. `project` and `app` index into `Graded`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slot {
    pub state: State,
    pub project: Option<u32>,
    pub estimated: bool,
    pub corrected: bool,
    /// Sessions with a turn running, whatever the state.
    pub running: u32,
    reason: Reason,
    app: Option<u32>,
    tools: u8,
}

/// Slices `start..=end` during which one session's turn ran.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Turn {
    pub start: Slice,
    pub end: Slice,
    pub project: Option<u32>,
    tool: u8,
}

pub struct Graded {
    pub has_events: bool,
    pub start: Slice,
    pub slots: Vec<Slot>,
    pub projects: Vec<Project>,
    pub turns: Vec<Turn>,
    apps: Vec<String>,
    prompts: Vec<Slice>,
}

struct Prompt {
    at: Slice,
    project: Option<u32>,
}

struct Reply {
    at: Slice,
    words: u32,
    /// Slice of the next prompt in the session, which ends the reading.
    until: Slice,
    auto: bool,
}

#[derive(Default)]
struct Session {
    open: Option<(Slice, Option<u32>, u8)>,
    seen: Slice,
    covered: Option<Slice>,
    reply: Option<usize>,
    pending: Vec<usize>,
    prompt: Option<(Slice, bool)>,
}

impl Session {
    fn close(&mut self, at: Slice, turns: &mut Vec<Turn>) {
        let Some((start, project, tool)) = self.open.take() else {
            return;
        };
        // Two turns of one session can share a slice; it still counts once.
        let from = self.covered.map_or(start, |c| start.max(c + 1));
        // Past `REACH` a day graded alone could not see it, so nobody does.
        let end = if at - start < REACH { at } else { self.seen };
        if from <= end {
            turns.push(Turn {
                start: from,
                end,
                project,
                tool,
            });
            self.covered = Some(end);
        }
    }
}

struct Interner<T> {
    items: Vec<T>,
    index: HashMap<String, u32>,
}

impl<T> Interner<T> {
    fn new() -> Self {
        Self {
            items: Vec::new(),
            index: HashMap::new(),
        }
    }
    fn get(&mut self, key: &str, make: impl FnOnce() -> T) -> u32 {
        if let Some(i) = self.index.get(key) {
            return *i;
        }
        let i = self.items.len() as u32;
        self.items.push(make());
        self.index.insert(key.to_string(), i);
        i
    }
}

fn tool_bit(source: &str) -> u8 {
    match source {
        "claude" => 1,
        "codex" => 2,
        _ => 4,
    }
}

/// Events at the same millisecond: a reply ends its turn before the next begins.
fn tie_rank(kind: &Kind) -> u8 {
    match kind {
        Kind::TurnEnd { .. } => 0,
        Kind::Prompt { .. } => 1,
        Kind::TurnStart { .. } => 2,
        _ => 3,
    }
}

fn secs_to_slices(secs: f64) -> Slice {
    (secs / SLICE_SECS as f64).round() as Slice
}

/// Grades `start..end`, stopping after the slice `now` is in. `events` should
/// reach `REACH` either side of the range and may be in any order, from any
/// number of machines.
pub fn grade(
    events: &[Event],
    corrections: &[Correction],
    app_rules: &AppRules,
    start: Slice,
    end: Slice,
    now: Slice,
) -> Graded {
    let end = end.min(now + 1).max(start);
    let len = (end - start) as usize;

    let mut order: Vec<&Event> = events.iter().filter(|e| slice_of(e.ts_ms) <= now).collect();
    order.sort_by(|a, b| {
        (a.ts_ms, tie_rank(&a.kind), &a.uniq).cmp(&(b.ts_ms, tie_rank(&b.kind), &b.uniq))
    });

    let mut projects = Interner::new();
    let mut apps = Interner::new();
    let mut machines: Interner<()> = Interner::new();
    let mut sessions: HashMap<(&str, &str, &str), Session> = HashMap::new();
    // (slice, machine, app, had input)
    let mut desktop: Vec<(Slice, u32, Option<u32>, bool)> = Vec::new();
    let mut inputs: Vec<Slice> = Vec::new();
    let mut prompts: Vec<Prompt> = Vec::new();
    let mut spans: Vec<(Slice, Slice, Origin)> = Vec::new();
    let mut replies: Vec<Reply> = Vec::new();
    let mut turns: Vec<Turn> = Vec::new();

    for e in &order {
        let at = slice_of(e.ts_ms);
        let mut project =
            |p: &Option<Project>| p.as_ref().map(|p| projects.get(&p.key, || p.clone()));
        match &e.kind {
            Kind::Desktop { app, input } => {
                let machine = machines.get(&e.machine, || ());
                let app = (!app.trim().is_empty()).then(|| apps.get(app, || app.clone()));
                desktop.push((at, machine, app, *input));
                if *input && inputs.last() != Some(&at) {
                    inputs.push(at);
                }
            }
            Kind::Prompt {
                session,
                project: p,
                words,
                origin,
            } => {
                let s = sessions
                    .entry((&e.machine, &e.source, session))
                    .or_default();
                for i in s.pending.drain(..) {
                    replies[i].until = at;
                }
                let last = s.reply.map(|i| &replies[i]);
                let mut reply_words = 0;
                let mut gap = Slice::MAX;
                if let Some(reply) = last
                    && at - reply.at < REACH
                {
                    if !reply.auto {
                        reply_words = reply.words;
                    }
                    gap = at - reply.at;
                }
                s.prompt = Some((at, *origin == Origin::Auto));
                if *origin != Origin::Auto {
                    prompts.push(Prompt {
                        at,
                        project: project(p),
                    });
                    let secs = reply_words as f64 / READ_WORDS_PER_SEC
                        + *words as f64 * TYPE_SECS_PER_WORD;
                    let n = gap.min(secs_to_slices(secs.min(ESTIMATE_CAP_SECS)));
                    spans.push((at - n, at, *origin));
                }
            }
            Kind::TurnStart {
                session,
                project: p,
            } => {
                let s = sessions
                    .entry((&e.machine, &e.source, session))
                    .or_default();
                s.close(s.seen, &mut turns);
                s.open = Some((at, project(p), tool_bit(&e.source)));
                s.seen = at;
            }
            // A later prompt is not proof the turn was still running: after a
            // crash it may come hours later. Only these two are.
            Kind::TurnAlive { session } | Kind::Lines { session, .. } => {
                let s = sessions
                    .entry((&e.machine, &e.source, session))
                    .or_default();
                if s.open.is_some_and(|(start, ..)| at - start < REACH) {
                    s.seen = at;
                }
            }
            Kind::TurnEnd {
                session,
                reply_words,
            } => {
                let s = sessions
                    .entry((&e.machine, &e.source, session))
                    .or_default();
                s.close(at, &mut turns);
                let auto = s.prompt.is_some_and(|(p, auto)| auto && at - p < REACH);
                s.pending.push(replies.len());
                s.reply = Some(replies.len());
                replies.push(Reply {
                    at,
                    words: *reply_words,
                    until: Slice::MAX,
                    auto,
                });
            }
        }
    }
    for s in sessions.values_mut() {
        s.close(s.seen, &mut turns);
    }

    let blank = Slot {
        state: State::Away,
        project: None,
        estimated: false,
        corrected: false,
        running: 0,
        reason: Reason::Nothing,
        app: None,
        tools: 0,
    };
    let mut slots = vec![blank; len];
    let clip = |from: Slice, to: Slice| {
        let from = (from.clamp(start, end) - start) as usize;
        let to = (to.clamp(start, end) - start) as usize;
        from..to.max(from)
    };

    // Painting in start order leaves each slice with its newest running turn.
    // Projects break ties so the answer never depends on map order.
    turns.sort_by_key(|t| {
        (
            t.start,
            t.project.map(|p| &projects.items[p as usize].key),
            t.end,
            t.tool,
        )
    });
    turns.retain(|t| t.start < end && t.end >= start);
    let mut turn_project = vec![None; len];
    for t in &turns {
        for i in clip(t.start, t.end + 1) {
            slots[i].running += 1;
            slots[i].tools |= t.tool;
            turn_project[i] = t.project;
        }
    }

    const REVIEW: u8 = 1;
    const TYPED: u8 = 2;
    const APP: u8 = 4;
    let mut marks = vec![0u8; len];
    // Auto prompts never create time, so neither does reading what they caused.
    for r in replies.iter().filter(|r| !r.auto) {
        let secs = (REVIEW_BASE_SECS + r.words as f64 / READ_WORDS_PER_SEC).min(REVIEW_CAP_SECS);
        for i in clip(r.at, r.until.min(r.at + secs_to_slices(secs))) {
            marks[i] |= REVIEW;
        }
    }
    for &(from, at, origin) in &spans {
        let next = inputs.partition_point(|&i| i < at - PROMPT_INPUT_NEAR);
        if inputs
            .get(next)
            .is_some_and(|&i| i <= at + PROMPT_INPUT_NEAR)
        {
            continue;
        }
        for i in clip(from, at) {
            marks[i] |= if origin == Origin::Typed { TYPED } else { APP };
        }
    }

    // `Some` where a correction set that part. Later corrections overwrite.
    let mut set_state: Vec<Option<State>> = vec![None; len];
    let mut set_project: Vec<Option<Option<u32>>> = vec![None; len];
    let mut sorted: Vec<&Correction> = corrections.iter().collect();
    sorted.sort_by_key(|c| c.id);
    for c in sorted {
        let project = c
            .project
            .as_ref()
            .map(|p| p.as_ref().map(|p| projects.get(&p.key, || p.clone())));
        for i in clip(c.start, c.end) {
            if c.state.is_some() {
                set_state[i] = c.state;
            }
            if project.is_some() {
                set_project[i] = project;
            }
        }
    }

    let app_project: Vec<Option<u32>> = apps
        .items
        .iter()
        .map(|a: &String| {
            app_rules
                .get(&app_key(a))
                .map(|p| projects.get(&p.key, || p.clone()))
        })
        .collect();
    let app_prompts: Vec<bool> = apps
        .items
        .iter()
        .map(|a| PROMPT_APPS.contains(&app_key(a).as_str()))
        .collect();

    let mut next_desktop = 0;
    // Per machine: when it was last seen, and what was in front.
    let mut fronts: Vec<(Slice, Option<u32>)> = vec![(Slice::MIN / 2, None); machines.items.len()];
    let mut active: Option<u32> = None;
    let mut last_input: Option<Slice> = None;
    let mut next_input = 0;
    let mut next_prompt = 0;

    for (i, slot) in slots.iter_mut().enumerate() {
        let s = start + i as Slice;
        while let Some(&(at, machine, app, input)) = desktop.get(next_desktop).filter(|d| d.0 <= s)
        {
            fronts[machine as usize] = (at, app);
            if input {
                last_input = Some(at);
            }
            // The person is at the machine that had input last.
            if input || active.is_none() {
                active = Some(machine);
            }
            next_desktop += 1;
        }
        while inputs.get(next_input).is_some_and(|&x| x < s) {
            next_input += 1;
        }
        while prompts.get(next_prompt).is_some_and(|p| p.at < s) {
            next_prompt += 1;
        }

        slot.app = active
            .map(|m| fronts[m as usize])
            .filter(|(seen, _)| s - seen <= DESKTOP_FRESH)
            .and_then(|(_, app)| app);
        let age = last_input.map(|p| s - p);
        let gap = last_input.zip(inputs.get(next_input)).map(|(p, n)| n - p);

        (slot.state, slot.reason) = if gap.is_some_and(|g| g <= WORKING_GAP) {
            (State::Working, Reason::Input)
        } else if marks[i] & REVIEW != 0 && age.is_some_and(|a| a <= REVIEW_INPUT_AGE) {
            (State::Reviewing, Reason::Reply)
        } else if marks[i] & TYPED != 0 {
            (State::Working, Reason::Estimate)
        } else if slot.running == 0 && slot.app.is_some() && age.is_some_and(|a| a <= UNCLEAR_TO) {
            (State::Unclear, Reason::FewInputs)
        } else if marks[i] & APP != 0 {
            (State::Unclear, Reason::AppPrompt)
        } else if slot.running > 0 {
            (State::AgentAlone, Reason::Turn)
        } else {
            (State::Away, Reason::Nothing)
        };
        if let Some(state) = set_state[i] {
            slot.state = state;
            slot.reason = Reason::You;
        }
        slot.estimated = slot.reason == Reason::Estimate;
        slot.corrected = set_state[i].is_some() || set_project[i].is_some();

        slot.project = match (set_project[i], slot.state) {
            (Some(project), _) => project,
            (None, State::Away) => None,
            (None, State::AgentAlone) => turn_project[i],
            (None, _) => {
                let coming = prompts
                    .get(next_prompt)
                    .filter(|p| p.at - s <= BEFORE_PROMPT);
                // Prompts in this very slice count as coming, so look one back.
                let sent = next_prompt
                    .checked_sub(1)
                    .map(|p| &prompts[p])
                    .filter(|p| s - p.at <= AFTER_PROMPT);
                let front = slot.app.map(|a| a as usize);
                coming
                    .and_then(|p| p.project)
                    .or_else(|| {
                        sent.filter(|_| front.is_some_and(|a| app_prompts[a]))
                            .and_then(|p| p.project)
                    })
                    .or_else(|| front.and_then(|a| app_project[a]))
            }
        };
    }

    Graded {
        has_events: order
            .iter()
            .any(|e| (start..end).contains(&slice_of(e.ts_ms))),
        start,
        slots,
        projects: projects.items,
        turns,
        apps: apps.items,
        prompts: prompts.into_iter().map(|p| p.at).collect(),
    }
}

impl Graded {
    pub fn end(&self) -> Slice {
        self.start + self.slots.len() as Slice
    }

    pub fn project(&self, index: Option<u32>) -> Option<&Project> {
        index.map(|i| &self.projects[i as usize])
    }

    /// How long each app was in front, longest first. For the evidence view only.
    pub fn app_secs(&self, start: Slice, end: Slice) -> Vec<(&str, i64)> {
        let mut counts = vec![0; self.apps.len()];
        for s in (start.max(self.start)..end.min(self.end()))
            .map(|s| &self.slots[(s - self.start) as usize])
        {
            if let Some(app) = s.app {
                counts[app as usize] += SLICE_SECS;
            }
        }
        let mut out: Vec<_> = self
            .apps
            .iter()
            .map(String::as_str)
            .zip(counts)
            .filter(|a| a.1 > 0)
            .collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        out
    }

    /// Every run of equal slices, nothing hidden.
    pub fn blocks(&self) -> Vec<Block> {
        self.runs()
            .into_iter()
            .map(|(a, b)| self.block(a, b, a))
            .collect()
    }

    /// Blocks for people to read. Runs under a minute join a neighbour, so
    /// totals must come from `slots`, never from these.
    pub fn display_blocks(&self) -> Vec<Block> {
        let runs = self.runs();
        // Nothing joins across the edge of a correction: what the user set stays
        // visible however short, and only it is marked as theirs.
        let stretches =
            runs.chunk_by(|a, b| self.slots[a.0].corrected == self.slots[b.0].corrected);
        let mut merged: Vec<(usize, usize, usize)> = Vec::new();
        for run in stretches.flat_map(|s| self.fold(s)) {
            match merged.last_mut() {
                Some(last) if self.same(last.2, run.2) => last.1 = run.1,
                _ => merged.push(run),
            }
        }
        merged
            .into_iter()
            .map(|(a, b, like)| self.block(a, b, like))
            .collect()
    }

    /// Folds short runs away. Returns `(from, to, a slot whose answer it takes)`.
    fn fold(&self, runs: &[(usize, usize)]) -> Vec<(usize, usize, usize)> {
        let mut out: Vec<(usize, usize, usize)> = Vec::new();
        let mut short: Vec<(usize, usize)> = Vec::new();
        for &(a, b) in runs {
            if (b - a) as Slice >= FLICKER {
                self.settle(&mut short, &mut out, Some(a));
                out.push((a, b, a));
            } else {
                short.push((a, b));
            }
        }
        self.settle(&mut short, &mut out, None);
        // A short first run had nothing before it to join.
        if out.len() > 1 && ((out[0].1 - out[0].0) as Slice) < FLICKER {
            let first = out.remove(0);
            out[0].0 = first.0;
        }
        out
    }

    /// Several short runs in a row that add up to a minute become a block of
    /// their own, named after whichever answer covers most of it. Between two
    /// blocks that agree they may last a full minute: one key press in a quiet
    /// stretch gives a slice of Working and 50 s of Away.
    fn settle(
        &self,
        short: &mut Vec<(usize, usize)>,
        out: &mut Vec<(usize, usize, usize)>,
        next: Option<usize>,
    ) {
        let (Some(&(from, _)), Some(&(_, to))) = (short.first(), short.last()) else {
            return;
        };
        match out.last_mut() {
            Some(last) if (to - from) as Slice <= self.room(last.2, next) => last.1 = to,
            _ => {
                let mut tally: Vec<(usize, usize)> = Vec::new();
                for &(a, b) in short.iter() {
                    match tally.iter_mut().find(|(like, _)| self.same(*like, a)) {
                        Some((_, n)) => *n += b - a,
                        None => tally.push((a, b - a)),
                    }
                }
                let most = tally.iter().map(|t| t.1).max().unwrap_or(0);
                let like = tally.iter().find(|t| t.1 == most).map_or(from, |t| t.0);
                out.push((from, to, like));
            }
        }
        short.clear();
    }

    fn room(&self, before: usize, after: Option<usize>) -> Slice {
        if after.is_some_and(|after| self.same(before, after)) {
            FLICKER
        } else {
            FLICKER - 1
        }
    }

    fn same(&self, a: usize, b: usize) -> bool {
        let key = |i: usize| {
            let s = &self.slots[i];
            (s.state, s.project, s.estimated, s.corrected)
        };
        key(a) == key(b)
    }

    fn runs(&self) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut from = 0;
        for i in 1..=self.slots.len() {
            if i == self.slots.len() || !self.same(from, i) {
                out.push((from, i));
                from = i;
            }
        }
        out
    }

    fn block(&self, from: usize, to: usize, like: usize) -> Block {
        let s = &self.slots[like];
        Block {
            start: self.start + from as Slice,
            end: self.start + to as Slice,
            state: s.state,
            project: self.project(s.project).cloned(),
            estimated: s.estimated,
            corrected: s.corrected,
            why: self.why(from, to, like),
            rules: RULES_VERSION,
        }
    }

    fn why(&self, from: usize, to: usize, like: usize) -> String {
        let chosen = &self.slots[like];
        let slots = &self.slots[from..to];
        let mut counts = vec![0u32; self.apps.len()];
        for app in slots
            .iter()
            .filter(|s| s.state == chosen.state)
            .filter_map(|s| s.app)
        {
            counts[app as usize] += 1;
        }
        let app = (0..counts.len())
            .rev()
            .max_by_key(|&i| counts[i])
            .filter(|&i| counts[i] > 0);
        let app = app.map_or("an app", |i| self.apps[i].as_str());
        let tools = slots.iter().fold(0, |t, s| t | s.tools);
        let first = self
            .prompts
            .partition_point(|&p| p < self.start + from as Slice);
        let last = self
            .prompts
            .partition_point(|&p| p < self.start + to as Slice);

        let why = match chosen.reason {
            Reason::Input => match last - first {
                0 => format!("input in {app}"),
                1 => format!("input in {app}, 1 prompt"),
                n => format!("input in {app}, {n} prompts"),
            },
            Reason::Reply => format!("a reply had arrived, {app} in front"),
            Reason::Estimate => {
                "typed prompt, no input seen; time estimated from its length".into()
            }
            Reason::FewInputs => format!("{app} in front, little input"),
            Reason::AppPrompt => "prompt sent through another app, no input seen".into(),
            Reason::Turn => format!("{} running, no input", tool_names(tools)),
            Reason::Nothing => "no input, no agent running".into(),
            Reason::You => return "you set this".into(),
        };
        if chosen.corrected {
            format!("{why}; you set the project")
        } else {
            why
        }
    }
}

impl Turn {
    pub fn tool(&self) -> &'static str {
        tool_names(self.tool)
    }
}

fn tool_names(tools: u8) -> &'static str {
    match tools {
        1 => "Claude Code",
        2 => "Codex",
        3 => "Claude Code and Codex",
        _ => "an agent",
    }
}

#[cfg(test)]
mod tests;
