use super::*;
use crate::answer::testkit::*;
use crate::model::Origin::{App, Auto, Typed};
use State::*;

fn grade_at(events: &[Event], fixes: &[Correction], from: Slice, to: Slice) -> Graded {
    grade(
        events,
        fixes,
        &AppRules::new(),
        T0 + from,
        T0 + to,
        T0 + 100_000,
    )
}

/// One letter per slice: W, e(stimated), R, U, A(gent alone), or a dot for Away.
fn picture(g: &Graded) -> String {
    let letter = |s: &Slot| match s.state {
        Working if s.estimated => 'e',
        Working => 'W',
        Reviewing => 'R',
        Unclear => 'U',
        AgentAlone => 'A',
        Away => '.',
    };
    g.slots.iter().map(letter).collect()
}

fn pic(events: &[Event], from: Slice, to: Slice) -> String {
    picture(&grade_at(events, &[], from, to))
}

fn names(g: &Graded) -> Vec<&str> {
    g.slots
        .iter()
        .map(|s| g.project(s.project).map_or("-", |p| p.name.as_str()))
        .collect()
}

/// Keeps the desktop fresh without any input.
fn present(from: Slice, to: Slice, app: &str) -> Vec<Event> {
    (from..to)
        .step_by(6)
        .map(|s| desktop(s, app, false))
        .collect()
}

#[test]
fn working_fills_gaps_up_to_sixty_seconds() {
    assert_eq!(pic(&[input(0), input(6)], -1, 8), ".WWWWWWWU");
    // Seventy seconds apart: only the slices with input count.
    assert_eq!(pic(&[input(0), input(7)], -1, 9), ".WUUUUUUWU");
    assert_eq!(pic(&[input(0)], -1, 2), ".WU", "one input is one slice");
}

#[test]
fn input_from_two_computers_fills_the_same_gap() {
    let mut other = input(6);
    other.machine = "desktop-pc".into();
    assert_eq!(pic(&[input(0), other], 0, 7), "WWWWWWW");
}

#[test]
fn heartbeats_are_not_input() {
    assert_eq!(pic(&present(0, 12, "Ghostty"), 0, 12), "............");
}

#[test]
fn reviewing_lasts_twenty_seconds_plus_reading_time() {
    // 200 words at 4 a second is 50 s, plus 20 s: seven slices.
    assert_eq!(pic(&[input(0), end(1, "s", 200)], 0, 10), "WRRRRRRRUU");
    assert_eq!(pic(&[input(0), end(1, "s", 0)], 0, 5), "WRRUU");
}

#[test]
fn reviewing_needs_input_in_the_last_two_minutes() {
    let g = pic(&[input(0), end(1, "s", 2000)], 0, 15);
    assert_eq!(g, "WRRRRRRRRRRRR..", "slice 12 is 120 s after the input");
    // The input can also come after the reply.
    assert_eq!(pic(&[end(0, "s", 2000), input(3)], 0, 6), "...WRR");
}

#[test]
fn reviewing_stops_at_ten_minutes() {
    // Input every 70 s never fills in as Working, but keeps the reading alive.
    let mut events = vec![end(0, "s", 1_000_000)];
    events.extend((0..80).step_by(7).map(input));
    let g = pic(&events, 0, 80);
    assert!(!g[..60].contains(['.', 'U', 'A']), "{g}");
    assert!(!g[60..].contains('R'), "{g}");
}

#[test]
fn a_new_prompt_ends_reviewing_for_that_session_only() {
    let base = vec![input(0), end(1, "s", 2000)];
    let with = |session| [base.clone(), vec![prompt(4, session, "p", 1, Typed)]].concat();
    assert_eq!(pic(&with("s"), 0, 7), "WRRRUUU");
    assert_eq!(pic(&with("other"), 0, 7), "WRRRRRR");
}

#[test]
fn estimate_covers_the_time_before_a_typed_prompt() {
    // 20 words * 1.5 = 30 s.
    assert_eq!(pic(&[prompt(50, "s", "p", 20, Typed)], 45, 52), "..eee..");
    // Plus reading the last reply: 120 / 4 = 30 s.
    let events = [end(0, "s", 120), prompt(50, "s", "p", 20, Typed)];
    assert_eq!(pic(&events, 42, 52), "..eeeeee..");
    // Never further back than that reply.
    let events = [end(48, "s", 120), prompt(50, "s", "p", 20, Typed)];
    assert_eq!(pic(&events, 45, 52), "...ee..");
    // Another session's reply is not what was being read.
    let events = [end(48, "other", 120), prompt(50, "s", "p", 20, Typed)];
    assert_eq!(pic(&events, 45, 52), "..eee..");
}

#[test]
fn estimate_stops_at_five_minutes() {
    let g = pic(&[prompt(100, "s", "p", 5000, Typed)], 0, 101);
    assert_eq!(g.matches('e').count(), 30);
    assert_eq!(g.rfind('e'), Some(99));
}

#[test]
fn estimate_only_without_input_near_the_prompt() {
    let near = |at| pic(&[input(at), prompt(50, "s", "p", 20, Typed)], 30, 70).contains('e');
    assert!(!near(38), "120 s before");
    assert!(!near(62), "120 s after");
    assert!(near(37), "130 s before");
    assert!(near(63), "130 s after");
}

#[test]
fn an_app_prompt_without_input_is_unclear() {
    assert_eq!(pic(&[prompt(50, "s", "p", 20, App)], 45, 52), "..UUU..");
}

#[test]
fn an_app_prompt_with_input_adds_nothing_but_names_the_project() {
    let g = grade_at(
        &[input(48), input(50), prompt(50, "s", "p", 200, App)],
        &[],
        45,
        52,
    );
    assert_eq!(picture(&g), "...WWWU");
    assert_eq!(names(&g), ["-", "-", "-", "p", "p", "p", "p"]);
}

#[test]
fn auto_prompts_never_create_time() {
    let events = [
        input(0),
        prompt(3, "s", "p", 500, Auto),
        start(3, "s", "p"),
        end(5, "s", 4000),
        prompt(60, "t", "p", 500, Auto),
    ];
    assert_eq!(pic(&events, 0, 61), format!("WUUAAAUUUU{}", ".".repeat(51)));
    // Nor do they claim the time of someone working on something else.
    let g = grade_at(
        &[input(0), input(4), prompt(4, "s", "p", 5, Auto)],
        &[],
        0,
        5,
    );
    assert_eq!(names(&g), ["-"; 5]);
}

#[test]
fn unclear_for_five_minutes_after_input() {
    let events = [vec![input(0)], present(1, 50, "Firefox")].concat();
    assert_eq!(
        pic(&events, 0, 40),
        format!("W{}{}", "U".repeat(30), ".".repeat(9))
    );
}

#[test]
fn unclear_needs_a_fresh_desktop() {
    // Capture stopped: the last thing seen is trusted for 90 s only.
    assert_eq!(pic(&[input(0)], 0, 12), "WUUUUUUUUU..");
    let events = [vec![input(0)], present(1, 12, "")].concat();
    assert_eq!(pic(&events, 0, 12), "W...........", "no app in front");
}

#[test]
fn agents_alone_only_when_nothing_better_fits() {
    let events = [start(0, "s", "p"), end(20, "s", 0), input(3), input(5)];
    // Watching an agent without input is the agent's time, not unclear.
    assert_eq!(pic(&events, 0, 22), "AAAWWWAAAAAAAAAAAAAAA.");
}

#[test]
fn parallel_agents_count_once_but_sum_by_session() {
    let events = [
        start(0, "a", "p"),
        start(2, "b", "q"),
        end(5, "a", 0),
        end(9, "b", 0),
        start(9, "b", "q"),
        end(9, "b", 0),
    ];
    let g = grade_at(&events, &[], 0, 12);
    let running: Vec<u32> = g.slots.iter().map(|s| s.running).collect();
    assert_eq!(
        running,
        [1, 1, 2, 2, 2, 2, 1, 1, 1, 1, 0, 0],
        "a shared slice counts once per session"
    );
    assert_eq!(
        names(&g),
        ["p", "p", "q", "q", "q", "q", "q", "q", "q", "q", "-", "-"],
        "newest running turn"
    );
}

#[test]
fn project_falls_back_when_the_newest_turn_ends() {
    let events = [
        start(0, "a", "p"),
        start(2, "b", "q"),
        end(4, "b", 0),
        end(7, "a", 0),
    ];
    assert_eq!(
        names(&grade_at(&events, &[], 0, 8)),
        ["p", "p", "q", "q", "q", "p", "p", "p"]
    );
}

#[test]
fn an_unended_turn_stops_where_it_was_last_seen() {
    let events = [start(0, "s", "p"), alive(4, "s")];
    assert_eq!(pic(&events, 0, 8), "AAAAA...");
    // A crash, then a new turn: nothing counts in between, even though the
    // prompt that started the new one belongs to the same session.
    let events = [
        start(0, "s", "p"),
        alive(2, "s"),
        prompt(10, "s", "p", 0, Typed),
        start(10, "s", "p"),
        end(11, "s", 0),
    ];
    assert_eq!(pic(&events, 0, 13), "AAA.......AA.");
}

#[test]
fn ends_and_beats_without_a_start_count_nothing() {
    assert_eq!(pic(&[alive(1, "s"), end(5, "s", 0)], 0, 7), ".......");
}

#[test]
fn projects_follow_prompts() {
    let mut events: Vec<Event> = (0..400).step_by(5).map(input).collect();
    events.extend([
        prompt(40, "a", "p", 5, Typed),
        prompt(50, "b", "q", 5, Typed),
    ]);
    let g = grade_at(&events, &[], 0, 400);
    let n = names(&g);
    assert_eq!(
        (n[9], n[10]),
        ("-", "p"),
        "300 s before the prompt, and no more"
    );
    assert_eq!(
        (n[40], n[41]),
        ("p", "q"),
        "a slice belongs to the next prompt, not across the last one"
    );
    assert_eq!(
        (n[230], n[231]),
        ("q", "-"),
        "30 minutes after the last prompt"
    );
}

#[test]
fn after_a_prompt_only_terminals_and_ai_tools_keep_the_project() {
    let rules = AppRules::from([("figma".into(), proj("design"))]);
    let events: Vec<Event> = [
        vec![prompt(0, "s", "p", 5, Typed)],
        (0..10).map(|s| desktop(s, "Ghostty", true)).collect(),
        (10..20).map(|s| desktop(s, "Figma.exe", true)).collect(),
        (20..30).map(|s| desktop(s, "Firefox", true)).collect(),
    ]
    .concat();
    let g = grade(&events, &[], &rules, T0, T0 + 30, T0 + 1000);
    let n = names(&g);
    assert_eq!((n[5], n[15], n[25]), ("p", "design", "-"));
    // The time before a prompt goes to it, whatever is in front.
    let events = [events, vec![prompt(29, "s", "p", 5, Typed)]].concat();
    assert_eq!(
        names(&grade(&events, &[], &rules, T0, T0 + 30, T0 + 1000))[15],
        "p"
    );
}

#[test]
fn app_names_compare_across_systems() {
    for app in ["Ghostty", "ghostty", "com.mitchellh.ghostty", "Ghostty.exe"] {
        assert_eq!(app_key(app), "ghostty");
    }
    assert_eq!(app_key("Windows Terminal"), "windows terminal");
}

#[test]
fn the_newest_correction_wins_part_by_part() {
    let events = [input(0), input(5)];
    let fixes = [
        correction(1, 0, 6, Some(Away), Some(Some(proj("p")))),
        correction(2, 2, 4, Some(Reviewing), None),
        correction(3, 3, 5, None, Some(None)),
    ];
    let g = grade_at(&events, &fixes, 0, 8);
    assert_eq!(picture(&g), "..RR..UU");
    assert_eq!(names(&g), ["p", "p", "p", "-", "-", "p", "-", "-"]);
    assert!(g.slots[..6].iter().all(|s| s.corrected) && !g.slots[6].corrected);
    // Undone corrections are not passed in, so the evidence speaks again.
    assert_eq!(picture(&grade_at(&events, &[], 0, 8)), "WWWWWWUU");
    let mut shuffled = fixes.to_vec();
    shuffled.reverse();
    assert_eq!(grade_at(&events, &shuffled, 0, 8).slots, g.slots);
}

#[test]
fn confirming_unclear_keeps_its_project_and_counts() {
    let events = [prompt(50, "s", "p", 20, App)];
    let g = grade_at(
        &events,
        &[correction(1, 47, 50, Some(Working), None)],
        45,
        52,
    );
    assert_eq!(picture(&g), "..WWW..");
    assert_eq!(names(&g)[2..5], ["p", "p", "p"]);
}

#[test]
fn a_correction_does_not_change_agent_time() {
    let events = [start(0, "s", "p"), end(5, "s", 0)];
    let g = grade_at(&events, &[correction(1, 0, 10, Some(Working), None)], 0, 10);
    assert_eq!(g.slots.iter().filter(|s| s.running > 0).count(), 6);
}

#[test]
fn the_future_is_never_graded() {
    let events = [input(0), input(3), start(0, "s", "p"), alive(50, "s")];
    let fixes = [correction(1, 0, 50, Some(Working), None)];
    let g = grade(&events, &fixes, &AppRules::new(), T0, T0 + 100, T0 + 4);
    assert_eq!(g.slots.len(), 5, "the current slice is the last");
    let g = grade(&events, &fixes, &AppRules::new(), T0 + 50, T0 + 100, T0 + 4);
    assert!(g.slots.is_empty() && g.display_blocks().is_empty() && g.blocks().is_empty());
}

/// A busy, repeatable mess: several sessions, machines, apps and origins.
fn busy(n: u64, span: Slice) -> Vec<Event> {
    let mut seed = 7u64;
    let mut next = |max: u64| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) % max
    };
    (0..n)
        .map(|i| {
            let at = next(span as u64) as Slice;
            let session = format!("s{}", next(12));
            let project = ["p", "q", "r"][next(3) as usize];
            let mut e = match next(20) {
                0 => prompt(
                    at,
                    &session,
                    project,
                    next(80) as u32,
                    [Typed, App, Auto][next(3) as usize],
                ),
                1 | 2 => start(at, &session, project),
                3 | 4 => end(at, &session, next(900) as u32),
                5..=8 => alive(at, &session),
                _ => desktop(
                    at,
                    ["Ghostty", "Firefox", ""][next(3) as usize],
                    next(4) > 0,
                ),
            };
            e.uniq = format!("{i}");
            e.machine = ["laptop", "server"][next(2) as usize].into();
            e
        })
        .collect()
}

#[test]
fn order_does_not_matter() {
    let events = busy(3000, 8640);
    let a = grade_at(&events, &[], 0, 8640);
    let mut other = events.clone();
    other.reverse();
    other.rotate_left(777);
    let b = grade_at(&other, &[], 0, 8640);
    assert_eq!(a.slots, b.slots);
    assert_eq!(a.blocks(), b.blocks());
}

#[test]
fn a_range_graded_alone_agrees_with_the_whole() {
    let events = busy(20_000, 6 * 8640);
    let whole = grade_at(&events, &[], 0, 6 * 8640);
    for day in 0..6 {
        let (from, to) = (day * 8640, (day + 1) * 8640);
        let near: Vec<Event> = events
            .iter()
            .filter(|e| (T0 + from - REACH..T0 + to + REACH).contains(&slice_of(e.ts_ms)))
            .cloned()
            .collect();
        let alone = grade_at(&near, &[], from, to);
        for (i, slot) in alone.slots.iter().enumerate() {
            let same = &whole.slots[from as usize + i];
            let key = |g: &Graded, s: &Slot| {
                (
                    s.state,
                    g.project(s.project).cloned(),
                    s.estimated,
                    s.running,
                )
            };
            assert_eq!(key(&alone, slot), key(&whole, same), "day {day}, slice {i}");
        }
    }
}

#[test]
fn a_turn_across_midnight_is_whole_on_both_sides() {
    // No sign of life for hours in between.
    let events = [start(-1080, "s", "p"), end(720, "s", 0)];
    assert_eq!(pic(&events, -8640, 0).matches('A').count(), 1080);
    assert_eq!(pic(&events, 0, 8640).matches('A').count(), 721);
}

#[test]
fn a_turn_longer_than_a_day_is_not_believed() {
    assert_eq!(
        pic(&[start(0, "s", "p"), end(REACH, "s", 0)], 0, 5),
        "A...."
    );
    assert_eq!(
        pic(&[start(0, "s", "p"), end(REACH - 1, "s", 0)], 0, 5),
        "AAAAA"
    );
}

#[test]
fn display_blocks_hide_flicker_but_cover_everything() {
    // A glance at Figma, which has its own project.
    let app = |s| {
        if (20..23).contains(&s) {
            "Figma"
        } else {
            "Ghostty"
        }
    };
    let events: Vec<Event> = (0..60).map(|s| desktop(s, app(s), true)).collect();
    let rules = AppRules::from([("figma".into(), proj("design"))]);
    let g = grade(&events, &[], &rules, T0, T0 + 60, T0 + 1000);
    assert!(g.blocks().len() > 1);
    let shown = g.display_blocks();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!((shown[0].start, shown[0].end), (T0, T0 + 60));

    // The same between two blocks that agree, with a key press now and then.
    let events: Vec<Event> = (0..60)
        .map(|s| desktop(s, "Firefox", s % 20 == 0))
        .collect();
    let shown = grade_at(&events, &[], 6, 60).display_blocks();
    assert_eq!(
        shown.iter().map(|b| b.state).collect::<Vec<_>>(),
        [Unclear],
        "{shown:?}"
    );

    // A correction stays visible however short it is.
    let events: Vec<Event> = (0..60).map(input).collect();
    let g = grade_at(&events, &[correction(1, 40, 42, Some(Away), None)], 0, 60);
    let shown: Vec<_> = g
        .display_blocks()
        .iter()
        .map(|b| (b.start - T0, b.end - T0, b.corrected))
        .collect();
    assert_eq!(shown, [(0, 40, false), (40, 42, true), (42, 60, false)]);

    // Moving a flickering block to a project must not break it into pieces.
    let mut events: Vec<Event> = (0..60).step_by(11).map(input).collect();
    events.push(end(0, "s", 4000));
    let g = grade_at(
        &events,
        &[correction(1, 0, 60, None, Some(Some(proj("p"))))],
        0,
        60,
    );
    assert!(g.blocks().len() > 5);
    assert_eq!(g.display_blocks().len(), 1);

    let g = grade_at(&busy(3000, 8640), &[], 0, 8640);
    for blocks in [g.blocks(), g.display_blocks()] {
        assert_eq!(
            (blocks[0].start, blocks[blocks.len() - 1].end),
            (T0, T0 + 8640)
        );
        assert!(blocks.windows(2).all(|w| w[0].end == w[1].start));
    }
}

#[test]
fn short_runs_in_a_row_become_their_own_block() {
    // Alternating projects every 30 s for five minutes, after a long absence.
    let mut events = Vec::new();
    for i in 0..10 {
        let app = if i % 2 == 0 { "Figma" } else { "Firefox" };
        events.extend((0..3).map(|s| desktop(100 + i * 3 + s, app, true)));
    }
    let rules = AppRules::from([("figma".into(), proj("design"))]);
    let shown = grade(&events, &[], &rules, T0, T0 + 200, T0 + 1000).display_blocks();
    assert_eq!(shown[1].state, Working, "{shown:?}");
    assert_eq!(shown[1].start, T0 + 100);
}

#[test]
fn every_block_says_why() {
    let why = |events: &[Event], at: usize| {
        let g = grade_at(events, &[], 0, 12);
        g.blocks()
            .into_iter()
            .find(|b| (b.start..b.end).contains(&(T0 + at as Slice)))
            .unwrap()
            .why
    };
    let work = [
        input(0),
        prompt(1, "s", "p", 5, Typed),
        prompt(2, "s", "p", 5, Typed),
        input(4),
    ];
    assert_eq!(why(&work, 1), "input in Ghostty, 2 prompts");
    assert_eq!(why(&[input(0)], 0), "input in Ghostty");
    assert_eq!(
        why(&[start(0, "s", "p"), alive(9, "s")], 3),
        "Claude Code running, no input"
    );
    assert_eq!(
        why(&[input(0), end(1, "s", 200)], 3),
        "a reply had arrived, Ghostty in front"
    );
    assert_eq!(why(&[], 3), "no input, no agent running");
    let g = grade_at(&work, &[correction(1, 0, 5, Some(Away), None)], 0, 5);
    assert_eq!(g.blocks()[0].why, "you set this");
    let g = grade_at(&work, &[correction(1, 0, 5, None, Some(None))], 0, 5);
    assert_eq!(
        g.blocks()[0].why,
        "input in Ghostty, 2 prompts; you set the project"
    );
}

/// Run with `cargo test --release timing -- --ignored --nocapture`.
#[test]
#[ignore]
fn timing() {
    let events = busy(20_000, 8640);
    let from = std::time::Instant::now();
    let g = grade_at(&events, &[], 0, 8640);
    println!("20k events, one day: grade {:?}", from.elapsed());
    let from = std::time::Instant::now();
    println!(
        "{} blocks in {:?}",
        g.display_blocks().len(),
        from.elapsed()
    );
}

#[test]
fn prompt_closes_all_reading_windows() {
    let events = [
        input(0),
        end(1, "s", 1000),
        end(2, "s", 0),
        prompt(3, "s", "x", 1, Typed),
    ];
    assert!(!pic(&events, 4, 9).contains('R'));
}

#[test]
fn automated_reply_cannot_inflate_a_typed_estimate() {
    let events = [
        prompt(0, "s", "x", 1, Auto),
        end(2, "s", 4000),
        prompt(35, "s", "x", 1, Typed),
    ];
    assert!(!pic(&events, 3, 33).contains('e'));
}

#[test]
fn another_machine_cannot_extend_an_unended_turn() {
    let mut other = end(30, "s", 1);
    other.machine = "other".into();
    assert_eq!(pic(&[start(0, "s", "x"), other], 1, 4), "...");
}
