use super::*;
use crate::answer::testkit::*;
use crate::model::Origin;
use chrono::Utc;

fn date(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

#[test]
fn days_are_as_long_as_the_clock_says() {
    let hours = |d: &str| {
        let (start, end) = day_range(&London, date(d)).unwrap();
        (end - start) / 360
    };
    assert_eq!(hours("2026-03-28"), 24);
    assert_eq!(hours("2026-03-29"), 23);
    assert_eq!(hours("2026-10-25"), 25);
    let (_, end) = day_range(&London, date("2026-03-29")).unwrap();
    assert_eq!(
        end,
        day_range(&London, date("2026-03-30")).unwrap().0,
        "days meet without a gap"
    );
}

#[test]
fn skipped_local_times_move_to_the_next_real_one() {
    let at = resolve(&London, "2026-03-29T01:20:00".parse().unwrap()).unwrap();
    assert_eq!(at.to_rfc3339(), "2026-03-29T02:00:00+01:00");
}

#[test]
fn week_covers_a_clock_change() {
    let (_dir, store) = store();
    let now = day_range(&London, date("2026-03-30")).unwrap().0;
    let w = week(&store, &London, date("2026-03-29"), now).unwrap();
    assert_eq!((w.from, w.to), (date("2026-03-23"), date("2026-03-29")));
    assert_eq!(w.days.len(), 7);
}

#[test]
fn totals_come_from_slices_and_never_exceed_the_clock() {
    let (_dir, mut store) = store();
    let mut events: Vec<_> = (0..60).step_by(3).map(input).collect();
    for s in ["a", "b", "c"] {
        events.extend([start(0, s, "p"), end(99, s, 50)]);
    }
    events.push(start(50, "d", "q"));
    events.push(end(120, "d", 0));
    store.add_events(&events).unwrap();
    let g = load(&store, T0, T0 + 200, T0 + 1000).unwrap();
    let t = totals(&g.slots);
    assert_eq!(t.agent_secs, 1210);
    assert_eq!(t.agent_session_secs, 3 * 1000 + 710);
    assert!(t.agent_secs <= 2000 && t.your_secs + t.agent_alone_secs + t.unclear_secs <= 2000);
    let p = projects(&g);
    let agent = |name: &str| {
        p.iter()
            .find(|p| p.project.as_ref().is_some_and(|p| p.name == name))
            .unwrap()
            .agent_secs
    };
    assert_eq!(
        (agent("p"), agent("q")),
        (1000, 710),
        "parallel turns in one project count once"
    );
    assert_eq!(p.iter().map(|p| p.your_secs).sum::<i64>(), t.your_secs);
}

#[test]
fn midnight_is_not_a_seam() {
    let (_dir, mut store) = store();
    let (_, midnight) = day_range(&London, date("2026-05-06")).unwrap();
    let m = midnight - T0;
    // Work, a reply and a prompt all straddle it.
    let mut events: Vec<_> = (m - 30..m + 30).step_by(6).map(input).collect();
    events.extend([
        start(m - 90, "s", "p"),
        end(m - 2, "s", 900),
        prompt(m + 20, "s", "p", 40, Origin::Typed),
    ]);
    events.extend([start(m - 5, "t", "q"), end(m + 40, "t", 10)]);
    store.add_events(&events).unwrap();
    let whole = load(&store, midnight - 100, midnight + 100, T0 + 100_000).unwrap();
    let before = load(&store, midnight - 100, midnight, T0 + 100_000).unwrap();
    let after = load(&store, midnight, midnight + 100, T0 + 100_000).unwrap();
    let see = |g: &Graded| -> Vec<_> {
        g.slots
            .iter()
            .map(|s| (s.state, g.project(s.project).cloned(), s.running))
            .collect()
    };
    assert_eq!([see(&before), see(&after)].concat(), see(&whole));
    assert_eq!(before.slots.last().unwrap().state, State::Working);
}

#[test]
fn last_week_is_cut_at_the_same_point() {
    let (_dir, mut store) = store();
    // T0 is Wednesday 12:00. A week earlier: work before and after noon.
    let last = -7 * 8640;
    store
        .add_events(&[input(last - 100), input(last + 100), input(-10)])
        .unwrap();
    let w = week(&store, &Utc, date("2026-05-06"), T0).unwrap();
    assert_eq!((w.totals.your_secs, w.previous.your_secs), (10, 10));
    let w = week(&store, &Utc, date("2026-05-06"), T0 + 5 * 8640).unwrap();
    assert_eq!(
        w.previous.your_secs, 20,
        "a finished week compares with a whole one"
    );
}

#[test]
fn json_keeps_its_shape() {
    let (_dir, mut store) = store();
    store
        .add_events(&[input(0), input(6), prompt(3, "s", "p", 5, Origin::Typed)])
        .unwrap();
    let day = day(&store, &Utc, date("2026-05-06"), T0 + 6).unwrap();
    let v = serde_json::to_value(&day).unwrap();
    assert_eq!(v["date"], "2026-05-06");
    assert_eq!(v["your_secs"], 70);
    assert_eq!(v["rules"], 2);
    assert_eq!(v["projects"][0]["project"]["name"], "p");
    let block = v["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["state"] == "working")
        .unwrap();
    assert_eq!(block["start_at"], "2026-05-06T12:00:00+00:00");
    assert_eq!(
        (&block["secs"], &block["estimated"], &block["corrected"]),
        (&70.into(), &false.into(), &false.into())
    );
}

#[test]
fn durations_read_well() {
    let all = [0, 40, 60, 3599, 3600, 9120, 360_000].map(duration);
    assert_eq!(
        all,
        ["0m", "40s", "1m", "59m", "1h 00m", "2h 32m", "100h 00m"]
    );
}

#[test]
fn unclear_week_has_activity() {
    let (_dir, mut db) = store();
    db.add_events(&[prompt(50, "s", "p", 30, Origin::App)])
        .unwrap();
    let w = week(&db, &Utc, date("2026-05-06"), T0 + 100).unwrap();
    let out = crate::answer::text::week(&w);
    assert!(!out.contains("Nothing recorded") && !out.contains("Project  Your time"));
}
