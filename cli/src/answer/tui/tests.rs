use super::*;
use crate::answer::testkit::*;
use chrono::Utc;
use ratatui::{Terminal, backend::TestBackend};

fn later() -> Slice {
    T0 + 3 * 360
}

fn busy_store() -> (tempfile::TempDir, Store) {
    let (dir, mut store) = store();
    let mut events: Vec<_> = (0..120).step_by(3).map(input).collect();
    events.extend([
        start(0, "s", "ionic"),
        prompt(60, "s", "ionic", 10, Origin::Typed),
        end(400, "s", 200),
    ]);
    events.extend((130..160).step_by(5).map(|s| desktop(s, "Firefox", false)));
    events.extend([prompt(700, "t", "beam", 60, Origin::App)]);
    store.add_events(&events).unwrap();
    (dir, store)
}

fn app(store: Store) -> App<Utc> {
    App::new(
        store,
        Utc,
        "2026-05-06".parse().unwrap(),
        later,
        Palette::new(false, false),
    )
    .unwrap()
}

fn screen(app: &mut App<Utc>, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    let buffer = terminal.backend().buffer();
    let rows = buffer.content().chunks(width as usize);
    rows.map(|r| {
        r.iter()
            .map(|c| c.symbol())
            .collect::<String>()
            .trim_end()
            .to_string()
            + "\n"
    })
    .collect()
}

fn press(app: &mut App<Utc>, keys: &str) {
    for c in keys.chars() {
        let code = match c {
            '\n' => KeyCode::Enter,
            '<' => KeyCode::Left,
            '>' => KeyCode::Right,
            '^' => KeyCode::Up,
            'v' => KeyCode::Down,
            c => KeyCode::Char(c),
        };
        app.key(KeyEvent::new(code, KeyModifiers::NONE)).unwrap();
    }
}

#[test]
fn a_day_at_eighty_columns() {
    let (_dir, store) = busy_store();
    let s = screen(&mut app(store), 80, 24);
    assert!(s.starts_with(" Ionic   Wed 6 May"), "{s}");
    for want in [
        "You ",
        "Agents ",
        "alone)",
        "12:00",
        "Working",
        "Agent alone",
        "Unclear",
        "░░",
        "██",
        "input in Ghostty",
        "? help",
    ] {
        assert!(s.contains(want), "{want} missing in\n{s}");
    }
    assert!(
        s.contains("Claude Code running, no input"),
        "the reason fits at 80 columns\n{s}"
    );
}

#[test]
fn any_size_draws() {
    let (_dir, store) = busy_store();
    let mut app = app(store);
    for popup in ["", "?", "\n", "s", "p"] {
        press(&mut app, popup);
        for (w, h) in [
            (1, 1),
            (19, 3),
            (20, 4),
            (24, 6),
            (40, 12),
            (60, 20),
            (80, 24),
            (140, 40),
            (300, 90),
        ] {
            screen(&mut app, w, h);
        }
        app.popup = None;
    }
}

#[test]
fn an_empty_day_says_what_to_do() {
    let (_dir, store) = store();
    let mut app = app(store);
    let s = screen(&mut app, 80, 24);
    assert!(
        s.contains("Nothing recorded yet today.") && s.contains("ionic status"),
        "{s}"
    );
    press(&mut app, "\npscuv^");
    assert!(app.popup.is_none());
    press(&mut app, ">");
    assert!(screen(&mut app, 80, 24).contains("has not happened yet"));
    press(&mut app, "<");
    assert!(screen(&mut app, 80, 24).contains("Tue 5 May"));
}

#[test]
fn confirm_state_project_and_undo() {
    let (_dir, store) = busy_store();
    let mut app = app(store);
    let before = app.day.totals.clone();
    assert_eq!(
        app.blocks[app.selected].block.state,
        State::Unclear,
        "today opens on the latest block"
    );
    press(&mut app, "c");
    assert_eq!(app.day.totals.your_secs, before.your_secs + 90);
    press(&mut app, "c");
    assert!(app.message.contains("Only Unclear"));

    press(&mut app, "pnew thing\n");
    let b = &app.blocks[app.selected].block;
    assert_eq!(b.project.as_ref().unwrap().name, "new thing");
    press(&mut app, "pion\n");
    assert_eq!(
        app.blocks[app.selected].block.project,
        Some(proj("ionic")),
        "picks the known project"
    );
    press(&mut app, "sy");
    assert_eq!(
        app.blocks[app.selected].block.state,
        State::Away,
        "a corrected Away stays listed"
    );

    press(&mut app, "uuuu");
    assert_eq!(app.day.totals, before);
    press(&mut app, "u");
    assert!(app.message.contains("no correction"));
}

#[test]
fn refresh_keeps_the_selection_and_the_popup_target() {
    let (_dir, store) = busy_store();
    let mut app = app(store);
    press(&mut app, "^");
    let at = app.blocks[app.selected].block.clone();
    press(&mut app, "s");
    // Late evidence for the morning adds blocks above.
    app.store
        .add_events(&(-300..-200).step_by(4).map(input).collect::<Vec<_>>())
        .unwrap();
    app.refresh().unwrap();
    assert_eq!(app.blocks[app.selected].block, at);
    press(&mut app, "r");
    let b = &app.blocks[app.selected].block;
    assert_eq!((b.start, b.state), (at.start, State::Reviewing));
}

#[test]
fn a_long_day_scrolls_to_the_selection() {
    let (_dir, mut store) = store();
    let mut events = Vec::new();
    for i in 0..60 {
        events.extend((i * 17..i * 17 + 8).map(|s| desktop(s, "Ghostty", true)));
    }
    store.add_events(&events).unwrap();
    let mut app = app(store);
    assert!(app.blocks.len() > 40, "{}", app.blocks.len());
    for keys in ["", "^^^"] {
        press(&mut app, keys);
        assert!(screen(&mut app, 80, 24).contains('▸'));
    }
    app.selected = 0;
    assert!(screen(&mut app, 80, 24).contains("▸12:00"));
}

#[test]
fn evidence_lists_prompts_apps_and_agents() {
    let (_dir, store) = busy_store();
    let mut app = app(store);
    app.selected = 1;
    press(&mut app, "\n");
    let s = screen(&mut app, 100, 40);
    for want in [
        "Why: input in Ghostty, 1 prompt",
        "In front",
        "10 words, typed",
        "Claude Code  ionic",
        "version 2",
    ] {
        assert!(s.contains(want), "{want} missing in\n{s}");
    }
}

#[test]
fn no_color_means_no_color() {
    let (_dir, store) = busy_store();
    let mut app = app(store);
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    let cells = terminal.backend().buffer().content();
    assert!(
        cells
            .iter()
            .all(|c| c.fg == Color::Reset && c.bg == Color::Reset)
    );
}

#[test]
fn fit_is_exact() {
    assert_eq!(fit("beam", 6), "beam  ");
    assert_eq!(fit("ionic-website", 8), "ionic-w…");
    assert_eq!(wide(&fit("日本語のプロジェクト", 8)), 8);
    assert_eq!(fit("abc", 0), "");
}

#[test]
fn first_input_is_visible() {
    let (_dir, mut db) = store();
    db.add_events(&[input(1080)]).unwrap();
    let mut a = app(db);
    assert!(screen(&mut a, 90, 24).contains("Recording has started"));
    assert!(text::day(&a.day, &Utc).contains("under a minute"));
}

#[cfg(unix)]
#[test]
fn private_database() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, _db) = store();
    assert_eq!(
        dir.path()
            .join("ionic.db")
            .metadata()
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}

#[test]
fn idle_desktop_is_recorded_without_counting_time() {
    let (_dir, mut db) = store();
    db.add_events(&[desktop(1080, "Firefox", false)]).unwrap();
    let mut a = app(db);
    assert!(screen(&mut a, 90, 24).contains("No activity"));
    assert!(text::day(&a.day, &Utc).contains("No activity"));
    let week = report::week(&a.store, &Utc, a.date, later()).unwrap();
    assert!(!text::week(&week).contains("Nothing recorded"));
}
