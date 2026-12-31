//! The full-screen day view: two lanes on one time axis, then the blocks.

use super::commands::{correct, known_projects, project_named, undo};
use super::report::{self, BlockView, Day, duration};
use super::rules::Graded;
use super::text::{self, clock, printable};
use crate::model::{Kind, Origin, Project, SLICE_SECS, Slice, State};
use crate::store::Store;
use anyhow::Result;
use chrono::{Days, Local, NaiveDate, TimeZone, Timelike};
use ratatui::Frame;
use ratatui::crossterm::event::{
    self, Event as TermEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block as Border, Clear, Paragraph};
use std::time::{Duration, Instant};

const REFRESH: Duration = Duration::from_secs(10);

const STATES: [(char, State); 5] = [
    ('w', State::Working),
    ('r', State::Reviewing),
    ('u', State::Unclear),
    ('a', State::AgentAlone),
    ('y', State::Away),
];

const HELP: &[&str] = &[
    "↑ ↓     choose a block",
    "← →     day before, day after",
    "enter   show the evidence",
    "p       set the project",
    "s       set the state",
    "c       confirm an Unclear block as Working",
    "u       undo the last correction",
    "r       refresh now; it also happens every 10 s",
    "q       quit",
    "",
    "█ Working   ▒ Estimated   ▓ Reviewing",
    "░ Agent alone   · Unclear   blank Away",
    "",
    "Your time is Working, Estimated and Reviewing.",
    "Unclear time is not counted until you confirm it.",
    "Agent time sits beside your time, never in it.",
];

#[derive(Clone, Copy)]
struct Palette {
    you: Style,
    agent: Style,
    quiet: Style,
}

impl Palette {
    fn new(color: bool, truecolor: bool) -> Self {
        if !color {
            return Self {
                you: Style::new(),
                agent: Style::new(),
                quiet: Style::new(),
            };
        }
        let pick = |r, g, b, index| {
            Style::new().fg(if truecolor {
                Color::Rgb(r, g, b)
            } else {
                Color::Indexed(index)
            })
        };
        // Between the light and dark tokens in DESIGN.md: a terminal does not
        // say which background it has.
        Self {
            you: pick(0x5B, 0x74, 0xFF, 63),
            agent: pick(0x86, 0x92, 0xD0, 104),
            quiet: pick(0x80, 0x88, 0x90, 245),
        }
    }

    fn from_env() -> Self {
        let color = std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty());
        let truecolor = std::env::var("COLORTERM").is_ok_and(|v| v == "truecolor" || v == "24bit");
        Self::new(color, truecolor)
    }

    fn state(&self, state: State) -> Style {
        match state {
            State::Working | State::Reviewing => self.you,
            State::AgentAlone => self.agent,
            State::Unclear | State::Away => self.quiet,
        }
    }
}

fn fill(state: State, estimated: bool) -> &'static str {
    match state {
        State::Working if estimated => "▒",
        State::Working => "█",
        State::Reviewing => "▓",
        State::AgentAlone => "░",
        State::Unclear => "·",
        State::Away => " ",
    }
}

enum Popup {
    Help,
    Evidence {
        title: String,
        lines: Vec<String>,
        scroll: usize,
    },
    /// Holds the range it was opened for, so a refresh cannot move the target.
    State {
        range: (Slice, Slice),
        selected: usize,
    },
    Project {
        range: (Slice, Slice),
        typed: String,
        known: Vec<Project>,
        selected: usize,
    },
}

struct App<Tz: TimeZone> {
    store: Store,
    tz: Tz,
    date: NaiveDate,
    now: fn() -> Slice,
    colors: Palette,
    day: Day,
    graded: Graded,
    blocks: Vec<BlockView>,
    selected: usize,
    scroll: usize,
    popup: Option<Popup>,
    message: String,
    done: bool,
}

pub fn run(store: Store, date: NaiveDate) -> Result<()> {
    let mut app = App::new(store, Local, date, super::now, Palette::from_env())?;
    // Also installs a panic hook that puts the terminal back.
    let mut terminal = ratatui::try_init()?;
    let result = events(&mut app, &mut terminal);
    ratatui::restore();
    result
}

fn events(app: &mut App<Local>, terminal: &mut ratatui::DefaultTerminal) -> Result<()> {
    let mut refreshed = Instant::now();
    while !app.done {
        terminal.draw(|f| app.draw(f))?;
        if event::poll(REFRESH.saturating_sub(refreshed.elapsed()))? {
            // Windows also reports key releases.
            if let TermEvent::Key(key) = event::read()?
                && key.kind != KeyEventKind::Release
            {
                // A failed action must not lose the screen the user is on.
                if let Err(e) = app.key(key) {
                    app.message = format!("That did not work: {e}");
                }
            }
        }
        if refreshed.elapsed() >= REFRESH {
            if let Err(e) = app.refresh() {
                app.message = format!("Could not refresh: {e}");
            }
            refreshed = Instant::now();
        }
    }
    Ok(())
}

impl<Tz: TimeZone> App<Tz> {
    fn new(
        store: Store,
        tz: Tz,
        date: NaiveDate,
        now: fn() -> Slice,
        colors: Palette,
    ) -> Result<Self> {
        let (day, graded) = Self::load(&store, &tz, date, now())?;
        let mut app = Self {
            store,
            tz,
            date,
            now,
            colors,
            blocks: text::trim_away(&day.blocks).to_vec(),
            day,
            graded,
            selected: 0,
            scroll: 0,
            popup: None,
            message: String::new(),
            done: false,
        };
        app.select_for_day();
        Ok(app)
    }

    fn load(store: &Store, tz: &Tz, date: NaiveDate, now: Slice) -> Result<(Day, Graded)> {
        let (start, end) = report::day_range(tz, date)?;
        let graded = report::load(store, start, end, now)?;
        Ok((report::day_of(tz, date, &graded), graded))
    }

    fn today(&self) -> NaiveDate {
        let t = chrono::DateTime::from_timestamp((self.now)() * SLICE_SECS, 0).unwrap_or_default();
        t.with_timezone(&self.tz).date_naive()
    }

    /// Today opens on what just happened, other days at the start.
    fn select_for_day(&mut self) {
        self.scroll = 0;
        self.selected = if self.date == self.today() {
            self.blocks.len().saturating_sub(1)
        } else {
            0
        };
    }

    fn refresh(&mut self) -> Result<()> {
        let anchor = self.blocks.get(self.selected).map(|b| b.block.start);
        (self.day, self.graded) = Self::load(&self.store, &self.tz, self.date, (self.now)())?;
        self.blocks = text::trim_away(&self.day.blocks).to_vec();
        if let Some(at) = anchor {
            // Blocks can split, join or move; stay on whichever holds the same moment.
            let i = self.blocks.partition_point(|b| b.block.end <= at);
            self.selected = i.min(self.blocks.len().saturating_sub(1));
        }
        Ok(())
    }

    fn go(&mut self, date: Option<NaiveDate>) -> Result<()> {
        let Some(date) = date else { return Ok(()) };
        if date > self.today() && date > self.date {
            self.message = "That day has not happened yet.".into();
            return Ok(());
        }
        // Load first, so a failure leaves the current day on screen.
        (self.day, self.graded) = Self::load(&self.store, &self.tz, date, (self.now)())?;
        self.date = date;
        self.blocks = text::trim_away(&self.day.blocks).to_vec();
        self.select_for_day();
        Ok(())
    }

    fn range(&self) -> Option<(Slice, Slice)> {
        self.blocks
            .get(self.selected)
            .map(|b| (b.block.start, b.block.end))
    }

    fn apply(
        &mut self,
        range: (Slice, Slice),
        state: Option<State>,
        project: Option<Option<Project>>,
    ) -> Result<()> {
        let what = match (&state, &project) {
            (Some(s), _) => text::state(*s, false).to_string(),
            (_, Some(Some(p))) => printable(&p.name),
            _ => "no project".into(),
        };
        correct(&self.store, range, state, project)?;
        self.refresh()?;
        self.message = format!(
            "{} to {} set to {what}. Press u to undo.",
            clock(&self.tz, range.0),
            clock(&self.tz, range.1)
        );
        Ok(())
    }

    fn key(&mut self, key: KeyEvent) -> Result<()> {
        self.message.clear();
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.done = true;
            return Ok(());
        }
        if let Some(popup) = self.popup.take() {
            return self.popup_key(popup, key);
        }
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.done = true,
            KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                self.selected = (self.selected + 1).min(self.blocks.len().saturating_sub(1));
            }
            KeyCode::PageUp => self.selected = self.selected.saturating_sub(10),
            KeyCode::PageDown => {
                self.selected = (self.selected + 10).min(self.blocks.len().saturating_sub(1))
            }
            KeyCode::Home => self.selected = 0,
            KeyCode::End => self.selected = self.blocks.len().saturating_sub(1),
            KeyCode::Left | KeyCode::Char('h') => {
                self.go(self.date.checked_sub_days(Days::new(1)))?
            }
            KeyCode::Right | KeyCode::Char('l') => {
                self.go(self.date.checked_add_days(Days::new(1)))?
            }
            KeyCode::Char('?') => self.popup = Some(Popup::Help),
            KeyCode::Char('r') => {
                self.refresh()?;
                self.message = "Up to date.".into();
            }
            KeyCode::Char('u') => match undo(&self.store)? {
                Some((start, end)) => {
                    self.refresh()?;
                    let day =
                        chrono::DateTime::from_timestamp(start * SLICE_SECS, 0).unwrap_or_default();
                    self.message = format!(
                        "Undid the correction of {}, {} to {}.",
                        day.with_timezone(&self.tz).date_naive().format("%a %-d %b"),
                        clock(&self.tz, start),
                        clock(&self.tz, end)
                    );
                }
                None => self.message = "There is no correction to undo.".into(),
            },
            KeyCode::Enter | KeyCode::Char('p' | 's' | 'c') => {
                let Some(range) = self.range() else {
                    self.message = "There is no block to change on this day.".into();
                    return Ok(());
                };
                let state = self.blocks[self.selected].block.state;
                match key.code {
                    KeyCode::Char('c') if state == State::Unclear => {
                        self.apply(range, Some(State::Working), None)?
                    }
                    KeyCode::Char('c') => {
                        self.message =
                            "Only Unclear blocks need confirming. Press s to set another state."
                                .into();
                    }
                    KeyCode::Char('s') => {
                        let selected = STATES.iter().position(|s| s.1 == state).unwrap_or(0);
                        self.popup = Some(Popup::State { range, selected });
                    }
                    KeyCode::Char('p') => {
                        let mut known = known_projects(&self.store)?;
                        // An old day can hold projects that are no longer recent.
                        for p in self.day.projects.iter().filter_map(|p| p.project.as_ref()) {
                            if known.iter().all(|k| k.key != p.key) {
                                known.push(p.clone());
                            }
                        }
                        self.popup = Some(Popup::Project {
                            range,
                            typed: String::new(),
                            known,
                            selected: 0,
                        });
                    }
                    _ => {
                        let title = format!(
                            "{} to {}",
                            clock(&self.tz, range.0),
                            clock(&self.tz, range.1)
                        );
                        self.popup = Some(Popup::Evidence {
                            title,
                            lines: self.evidence()?,
                            scroll: 0,
                        });
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Any popup that is not put back here closes.
    fn popup_key(&mut self, popup: Popup, key: KeyEvent) -> Result<()> {
        match popup {
            Popup::Help => {}
            Popup::Evidence {
                title,
                lines,
                scroll,
            } => {
                let last = lines.len().saturating_sub(1);
                let scroll = match key.code {
                    KeyCode::Up | KeyCode::Char('k') => scroll.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => (scroll + 1).min(last),
                    KeyCode::PageUp => scroll.saturating_sub(10),
                    KeyCode::PageDown => (scroll + 10).min(last),
                    _ => return Ok(()),
                };
                self.popup = Some(Popup::Evidence {
                    title,
                    lines,
                    scroll,
                });
            }
            Popup::State { range, selected } => {
                let selected = match key.code {
                    KeyCode::Up => selected.saturating_sub(1),
                    KeyCode::Down => (selected + 1).min(STATES.len() - 1),
                    KeyCode::Enter => return self.apply(range, Some(STATES[selected].1), None),
                    KeyCode::Esc | KeyCode::Char('q') => return Ok(()),
                    KeyCode::Char(c) => match STATES.iter().find(|s| s.0 == c) {
                        Some(s) => return self.apply(range, Some(s.1), None),
                        None => selected,
                    },
                    _ => selected,
                };
                self.popup = Some(Popup::State { range, selected });
            }
            Popup::Project {
                range,
                mut typed,
                known,
                mut selected,
            } => {
                match key.code {
                    KeyCode::Esc => return Ok(()),
                    KeyCode::Up => selected = selected.saturating_sub(1),
                    KeyCode::Down => selected += 1,
                    KeyCode::Backspace => {
                        typed.pop();
                        selected = 0;
                    }
                    KeyCode::Char(c)
                        if !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                    {
                        typed.push(c);
                        selected = 0;
                    }
                    KeyCode::Enter => {
                        let choice = choices(&typed, &known).into_iter().nth(selected);
                        let project = match choice {
                            Some(Choice::Known(p)) => Some(p.clone()),
                            Some(Choice::New(name)) => Some(project_named(&self.store, name)?),
                            Some(Choice::Nothing) => None,
                            None => return Ok(()),
                        };
                        return self.apply(range, None, Some(project));
                    }
                    _ => {}
                }
                let selected = selected.min(choices(&typed, &known).len().saturating_sub(1));
                self.popup = Some(Popup::Project {
                    range,
                    typed,
                    known,
                    selected,
                });
            }
        }
        Ok(())
    }

    fn evidence(&self) -> Result<Vec<String>> {
        let BlockView { block: b, secs, .. } = &self.blocks[self.selected];
        let at = |s: Slice| clock(&self.tz, s);
        let counted = if b.state.is_yours() {
            "counts as your time"
        } else {
            "not counted as your time"
        };
        let mut lines = vec![
            format!(
                "{}, {}, {counted}",
                text::state(b.state, b.estimated),
                duration(*secs)
            ),
            format!("Project: {}", text::project(b.project.as_ref())),
            format!("Why: {}", printable(&b.why)),
            format!("Counting rules: version {}", b.rules),
        ];
        let apps = self.graded.app_secs(b.start, b.end);
        if !apps.is_empty() {
            lines.extend([String::new(), "In front".into()]);
            lines.extend(
                apps.iter()
                    .map(|(app, secs)| format!("  {:>7}  {}", duration(*secs), printable(app))),
            );
        }
        let ms = SLICE_SECS * 1000;
        let mut prompts = Vec::new();
        for e in self.store.events(b.start * ms, b.end * ms)? {
            if let Kind::Prompt {
                project,
                words,
                origin,
                ..
            } = &e.kind
            {
                let origin = match origin {
                    Origin::Typed => "typed",
                    Origin::App => "through an app",
                    Origin::Auto => "automatic, never counted",
                };
                let at = at(crate::model::slice_of(e.ts_ms));
                prompts.push(format!(
                    "  {at}  {}  {words} words, {origin}",
                    text::project(project.as_ref())
                ));
            }
        }
        if !prompts.is_empty() {
            lines.extend([String::new(), "Prompts".into()]);
            lines.append(&mut prompts);
        }
        let turns = self
            .graded
            .turns
            .iter()
            .filter(|t| t.start < b.end && t.end >= b.start);
        let turns: Vec<String> = turns
            .map(|t| {
                let project = text::project(self.graded.project(t.project));
                format!(
                    "  {} to {}  {}  {project}",
                    at(t.start),
                    at(t.end + 1),
                    t.tool()
                )
            })
            .collect();
        if !turns.is_empty() {
            lines.extend([String::new(), "Agents running".into()]);
            lines.extend(turns);
        }
        Ok(lines)
    }

    // ---- Drawing ----

    fn draw(&mut self, f: &mut Frame) {
        let area = f.area();
        if area.width < 20 || area.height < 4 {
            f.render_widget("Too small.", area);
            return;
        }
        let row = |y: u16, h: u16| Rect {
            x: 0,
            y,
            width: area.width,
            height: h.min(area.height.saturating_sub(y)),
        };
        f.render_widget(self.header(area.width as usize), row(0, 1));
        let mut top = 2;
        if area.height >= 14 && area.width >= 50 && !self.blocks.is_empty() {
            f.render_widget(Paragraph::new(self.lanes(area.width as usize)), row(top, 3));
            top += 4;
        }
        let list = row(top, area.height.saturating_sub(top + 2));
        if self.blocks.is_empty() {
            let today = self.date == self.today();
            let note = text::short_activity(&self.day.totals, today, self.day.has_events);
            let text = if let Some(note) = note {
                note
            } else if today {
                "Nothing recorded yet today."
            } else {
                "Nothing recorded on this day."
            };
            let next = if note.is_some() {
                String::new()
            } else {
                "Run `ionic status` to see what is tracked.".into()
            };
            f.render_widget(
                Paragraph::new(vec![
                    Line::from(format!(" {text}")),
                    Line::styled(format!(" {next}"), self.colors.quiet),
                ])
                .wrap(ratatui::widgets::Wrap { trim: true }),
                list,
            );
        } else {
            f.render_widget(
                Paragraph::new(self.list(list.width as usize, list.height as usize)),
                list,
            );
        }
        f.render_widget(self.footer(area.width as usize), row(area.height - 1, 1));
        if let Some(popup) = &self.popup {
            self.draw_popup(f, popup);
        }
    }

    fn header(&self, width: usize) -> Line<'static> {
        let t = &self.day.totals;
        let bold = Modifier::BOLD;
        let left = format!(" Ionic   {}", self.date.format("%a %-d %b"));
        let you = format!("You {}", duration(t.your_secs));
        let mut agents = format!("Agents {}", duration(t.agent_secs));
        let alone = format!(" ({} alone)", duration(t.agent_alone_secs));
        let used = |s: &[&str]| s.iter().map(|s| wide(s)).sum::<usize>();
        if t.agent_alone_secs > 0 && used(&[&left, &you, &agents, &alone]) + 6 <= width {
            agents.push_str(&alone);
        }
        let mut gap = width.saturating_sub(used(&[&left, &you, &agents]) + 5);
        let mut left = left;
        if gap < 2 {
            // The day matters more than the name.
            left = format!(" {}", self.date.format("%-d %b"));
            gap = width
                .saturating_sub(used(&[&left, &you, &agents]) + 5)
                .max(1);
        }
        Line::from(vec![
            Span::styled(left, bold),
            Span::raw(" ".repeat(gap)),
            Span::styled(you, self.colors.you.add_modifier(bold)),
            Span::raw("    "),
            Span::styled(agents, self.colors.agent.add_modifier(bold)),
        ])
    }

    /// The day in two lanes: whoever was there on top, agents below.
    fn lanes(&self, width: usize) -> Vec<Line<'static>> {
        const LABEL: usize = 9;
        const HOUR: Slice = 3600 / SLICE_SECS;
        let cells = width - LABEL - 1;
        let first = self.blocks[0].block.start;
        let last = self.blocks[self.blocks.len() - 1].block.end;
        // Whole local hours; some zones are offset by half of one.
        let local = chrono::DateTime::from_timestamp(first * SLICE_SECS, 0)
            .unwrap_or_default()
            .with_timezone(&self.tz);
        let from = first - (local.minute() as Slice * 60 + local.second() as Slice) / SLICE_SECS;
        let hours = ((last - from + HOUR - 1) / HOUR).max(1);
        let span = hours * HOUR;
        let edge = |cell: usize| from + span * cell as Slice / cells as Slice;

        let mut you = vec![Span::raw(format!(" {:<w$}", "You", w = LABEL - 1))];
        let mut agents = vec![Span::raw(format!(" {:<w$}", "Agents", w = LABEL - 1))];
        for cell in 0..cells {
            let (a, b) = (
                edge(cell).max(self.graded.start),
                edge(cell + 1).min(self.graded.end()),
            );
            let slots = if a < b {
                &self.graded.slots
                    [(a - self.graded.start) as usize..(b - self.graded.start) as usize]
            } else {
                &[]
            };
            // A cell takes its commonest answer, and needs a fifth of the time filled to show one.
            let count = |state, estimated| {
                slots
                    .iter()
                    .filter(|s| s.state == state && s.estimated == estimated)
                    .count()
            };
            let kinds = [
                (State::Working, false),
                (State::Reviewing, false),
                (State::Working, true),
                (State::Unclear, false),
            ];
            let counts = kinds.map(|(s, e)| count(s, e));
            let best = (0..kinds.len())
                .rev()
                .max_by_key(|&i| counts[i])
                .unwrap_or(0);
            you.push(if counts.iter().sum::<usize>() * 5 >= slots.len().max(1) {
                Span::styled(
                    fill(kinds[best].0, kinds[best].1),
                    self.colors.state(kinds[best].0),
                )
            } else {
                Span::raw(" ")
            });
            let running = slots.iter().filter(|s| s.running > 0).count();
            let shown = running * 5 >= slots.len().max(1);
            agents.push(Span::styled(
                if shown { "░" } else { " " },
                self.colors.agent,
            ));
        }

        let mut axis = vec![' '; cells];
        let step = [1, 2, 3, 4, 6, 12]
            .into_iter()
            .find(|s| cells as Slice * s / hours >= 7)
            .unwrap_or(12);
        for hour in (0..hours).step_by(step as usize) {
            let at = (hour * cells as Slice / hours) as usize;
            for (i, c) in clock(&self.tz, from + hour * HOUR).chars().enumerate() {
                if let Some(cell) = axis.get_mut(at + i).filter(|_| at + 5 <= cells) {
                    *cell = c;
                }
            }
        }
        let axis = format!(
            "{}{}",
            " ".repeat(LABEL),
            axis.into_iter().collect::<String>()
        );
        vec![
            you.into(),
            agents.into(),
            Line::styled(axis, self.colors.quiet),
        ]
    }

    fn list(&mut self, width: usize, height: usize) -> Vec<Line<'static>> {
        // Keep the selection in view, moving as little as possible.
        self.scroll = self
            .scroll
            .min(self.selected)
            .max((self.selected + 1).saturating_sub(height));
        self.scroll = self.scroll.min(self.blocks.len().saturating_sub(height));
        let (bar, name) = match width {
            100.. => (12, 18),
            60.. => (6, 10),
            46.. => (4, 10),
            _ => (0, 8),
        };
        let rows = self
            .blocks
            .iter()
            .enumerate()
            .skip(self.scroll)
            .take(height);
        rows.map(|(i, BlockView { block: b, secs, .. })| {
            let style = self.colors.state(b.state);
            let mut spans = vec![
                Span::raw(if i == self.selected { "▸" } else { " " }),
                Span::raw(clock(&self.tz, b.start)),
                Span::raw("  "),
            ];
            if bar > 0 {
                // A full bar is an hour.
                let n = (*secs as usize * bar).div_ceil(3600).clamp(1, bar);
                spans.push(Span::styled(
                    fit(&fill(b.state, b.estimated).repeat(n), bar),
                    style,
                ));
                spans.push(Span::raw("  "));
            }
            spans.extend([
                Span::raw(fit(&text::project(b.project.as_ref()), name)),
                Span::raw("  "),
                Span::styled(fit(text::state(b.state, b.estimated), 11), style),
                Span::raw(format!(" {:>7}", duration(*secs))),
            ]);
            let used: usize = spans.iter().map(Span::width).sum();
            if width >= 60 {
                spans.push(Span::styled(
                    format!("  {}", fit(&printable(&b.why), width - used - 3)),
                    self.colors.quiet,
                ));
            }
            let line = Line::from(spans);
            if i == self.selected {
                line.style(Modifier::BOLD)
            } else {
                line
            }
        })
        .collect()
    }

    fn footer(&self, width: usize) -> Line<'static> {
        if !self.message.is_empty() {
            return Line::raw(fit(&format!(" {}", printable(&self.message)), width));
        }
        let keys = [
            " ↑↓ move   enter evidence   p project   s state   c confirm   ←→ day   ? help",
            " ↑↓ move   enter evidence   p project   s state   ? help",
            " ↑↓ move   ? help   q quit",
            " ? help",
        ];
        let keys = keys.into_iter().find(|k| wide(k) <= width).unwrap_or("");
        Line::styled(keys, self.colors.quiet)
    }

    fn draw_popup(&self, f: &mut Frame, popup: &Popup) {
        let marker = |on: bool| if on { "▸ " } else { "  " };
        let (title, lines, selected, hint) = match popup {
            Popup::Help => (
                "Keys".to_string(),
                HELP.iter().map(|s| Line::raw(*s)).collect::<Vec<_>>(),
                0,
                "any key closes",
            ),
            Popup::Evidence {
                title,
                lines,
                scroll,
            } => (
                title.clone(),
                lines
                    .iter()
                    .skip(*scroll)
                    .map(|l| Line::raw(l.clone()))
                    .collect(),
                0,
                "↑↓ scroll   esc close",
            ),
            Popup::State { selected, .. } => {
                let lines = STATES.iter().enumerate().map(|(i, (key, state))| {
                    let name = text::state(*state, false);
                    Line::from(vec![
                        Span::raw(format!("{}{key}  ", marker(i == *selected))),
                        Span::styled(
                            format!("{}  ", fill(*state, false).repeat(4)),
                            self.colors.state(*state),
                        ),
                        Span::raw(name),
                    ])
                });
                (
                    "Set the state".into(),
                    lines.collect(),
                    *selected,
                    "enter choose   esc cancel",
                )
            }
            Popup::Project {
                typed,
                known,
                selected,
                ..
            } => {
                let mut lines = vec![Line::from(format!("Type a name: {typed}▏")), Line::raw("")];
                lines.extend(choices(typed, known).iter().enumerate().map(|(i, c)| {
                    let name = match c {
                        Choice::Known(p) => printable(&p.name),
                        Choice::New(name) => format!("New project “{name}”"),
                        Choice::Nothing => "No project".into(),
                    };
                    Line::raw(format!("{}{name}", marker(i == *selected)))
                }));
                (
                    "Set the project".into(),
                    lines,
                    selected + 2,
                    "enter choose   esc cancel",
                )
            }
        };
        let screen = f.area();
        let content = lines
            .iter()
            .map(Line::width)
            .max()
            .unwrap_or(0)
            .max(wide(hint))
            .max(wide(&title));
        let width = (content as u16 + 4).clamp(24, 76).min(screen.width);
        let height = (lines.len() as u16 + 2).min(screen.height);
        let area = Rect {
            x: (screen.width - width) / 2,
            y: (screen.height - height) / 2,
            width,
            height,
        };
        let skip = (selected + 1).saturating_sub(height.saturating_sub(2) as usize);
        let frame = Border::bordered()
            .title(format!(" {title} "))
            .title_bottom(format!(" {hint} "))
            .border_style(self.colors.quiet)
            .padding(ratatui::widgets::Padding::horizontal(1));
        f.render_widget(Clear, area);
        f.render_widget(
            Paragraph::new(lines.into_iter().skip(skip).collect::<Vec<_>>()).block(frame),
            area,
        );
    }
}

enum Choice<'a> {
    Known(&'a Project),
    New(&'a str),
    Nothing,
}

/// What the project popup offers: matches, then the typed name, then none.
fn choices<'a>(typed: &'a str, known: &'a [Project]) -> Vec<Choice<'a>> {
    let typed = typed.trim();
    let want = typed.to_lowercase();
    let mut out: Vec<Choice> = known
        .iter()
        .filter(|p| p.name.to_lowercase().contains(&want))
        .map(Choice::Known)
        .collect();
    let exact = known.iter().any(|p| p.name.to_lowercase() == want);
    if !typed.is_empty() && !exact && want != "none" {
        out.push(Choice::New(typed));
    }
    if typed.is_empty() || "no project none".contains(&want) {
        out.push(Choice::Nothing);
    }
    out
}

fn wide(text: &str) -> usize {
    Span::raw(text).width()
}

/// Cuts or pads to exactly `width` columns.
fn fit(text: &str, width: usize) -> String {
    let full = wide(text);
    if full <= width {
        return format!("{text}{}", " ".repeat(width - full));
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = wide(c.encode_utf8(&mut [0; 4]));
        if used + w + 1 > width {
            break;
        }
        out.push(c);
        used += w;
    }
    if width > used {
        out.push('…');
        used += 1;
    }
    out + &" ".repeat(width - used)
}

#[cfg(test)]
mod tests;
