use super::*;
use crate::answer::testkit::*;
use crate::model::Origin;
use chrono::Utc;
use rand::SeedableRng;
use rand::rngs::StdRng;

const LATER: Slice = T0 + 5000;

fn day() -> NaiveDate {
    "2026-05-06".parse().unwrap()
}

fn secs(store: &Store) -> i64 {
    report::day(store, &Utc, day(), LATER)
        .unwrap()
        .totals
        .your_secs
}

#[test]
fn fix_then_undo() {
    let (_dir, store) = store();
    let said = fix(
        &store,
        &Utc,
        "12:00-12:10",
        Some("Beam".into()),
        Some(State::Working),
        day(),
        LATER,
    )
    .unwrap();
    assert_eq!(
        said,
        "12:00 to 12:10 on Wed 6 May is now Working, project Beam. To undo, open `ionic` and press u.\n"
    );
    assert_eq!(secs(&store), 600);
    fix(
        &store,
        &Utc,
        "12:00-12:05",
        None,
        Some(State::Away),
        day(),
        LATER,
    )
    .unwrap();
    assert_eq!(secs(&store), 300);
    assert_eq!(undo(&store).unwrap(), Some((T0, T0 + 30)));
    assert_eq!(secs(&store), 600);
    assert!(undo(&store).unwrap().is_some());
    assert_eq!(undo(&store).unwrap(), None);
    assert_eq!(secs(&store), 0);
}

#[test]
fn fix_refuses_what_it_cannot_do() {
    let (_dir, store) = store();
    let fix = |range: &str| {
        fix(
            &store,
            &Utc,
            range,
            None,
            Some(State::Away),
            day(),
            T0 + 360,
        )
        .unwrap_err()
        .to_string()
    };
    assert!(fix("lunch").contains("Write it like 10:05-10:17"));
    assert!(fix("12:10-12:00").contains("after the start"));
    assert!(fix("12:10-12:10").contains("after the start"));
    assert!(fix("23:00-24:00").contains("not happened yet"));
    let nothing = super::fix(&store, &Utc, "12:00-12:10", None, None, day(), LATER).unwrap_err();
    assert!(nothing.to_string().contains("--project"));
}

#[test]
fn fix_understands_clock_changes() {
    let range = |r: &str, d: &str| parse_range(&London, r, d.parse().unwrap()).map(|(a, b)| b - a);
    assert_eq!(range("00:00-24:00", "2026-03-29").unwrap(), 23 * 360);
    assert_eq!(
        range("00:30-02:30", "2026-10-25").unwrap(),
        3 * 360,
        "the repeated hour is included"
    );
    assert!(range("01:00-01:30", "2026-10-25").is_err());
    assert!(range("01:30-01:30", "2026-10-25").is_err());
    assert!(range("01:15-02:30", "2026-03-29").is_err());
}

#[test]
fn projects_can_be_named_ruled_and_renamed() {
    let (_dir, mut store) = store();
    let mut e = prompt(0, "s", "beam", 5, Origin::Typed);
    e.ts_ms = crate::answer::now_ms();
    store.add_events(&[e]).unwrap();
    assert_eq!(project_named(&store, "BEAM").unwrap(), proj("beam"));
    assert!(project_named(&store, " none ").is_err() && project_named(&store, "\u{1b}").is_err());

    project(
        &store,
        Some(ProjectCmd::App {
            app: "Figma".into(),
            project: "beam".into(),
        }),
        false,
    )
    .unwrap();
    project(
        &store,
        Some(ProjectCmd::Rename {
            project: "beam".into(),
            name: "Beam 2".into(),
        }),
        false,
    )
    .unwrap();
    let list = project(&store, None, false).unwrap();
    assert!(list.contains("Beam 2") && list.contains("figma"), "{list}");
    assert_eq!(
        known_projects(&store).unwrap().len(),
        1,
        "a rename does not make a second project"
    );

    project(
        &store,
        Some(ProjectCmd::App {
            app: "Zed".into(),
            project: "Other".into(),
        }),
        false,
    )
    .unwrap();
    let clash = project(
        &store,
        Some(ProjectCmd::Rename {
            project: "other".into(),
            name: "beam 2".into(),
        }),
        false,
    );
    assert!(clash.unwrap_err().to_string().contains("already"));

    project(
        &store,
        Some(ProjectCmd::Remove {
            app: "FIGMA".into(),
        }),
        false,
    )
    .unwrap();
    assert!(
        project(
            &store,
            Some(ProjectCmd::Remove {
                app: "Figma".into()
            }),
            false
        )
        .is_err()
    );
}

fn run_check(store: &Store, answers: &str) -> String {
    let mut out = Vec::new();
    check(
        store,
        &Utc,
        LATER,
        &mut StdRng::seed_from_u64(1),
        &mut answers.as_bytes(),
        &mut out,
    )
    .unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn check_records_answers_and_offers_a_correction() {
    let (_dir, mut store) = store();
    store
        .add_events(&(0..60).step_by(5).map(input).collect::<Vec<_>>())
        .unwrap();
    store.add_events(&[desktop(56, "", false)]).unwrap();
    let said = run_check(&store, "what\nn\nr\nBeam\n");
    assert!(
        said.contains("Type y, n or s.") && said.contains("Corrected."),
        "{said}"
    );
    assert!(
        said.contains("0 of 1 blocks, 0%") && said.contains("rough figure"),
        "{said}"
    );
    let day = report::day(&store, &Utc, day(), LATER).unwrap();
    let b = &day.blocks.iter().find(|b| b.block.corrected).unwrap().block;
    assert_eq!(
        (b.state, b.project.as_ref().unwrap().name.as_str()),
        (State::Reviewing, "Beam")
    );
    assert!(
        run_check(&store, "").contains("nothing new to check"),
        "never asks twice"
    );
}

#[test]
fn check_survives_the_end_of_input_and_skips() {
    let (_dir, mut store) = store();
    store
        .add_events(&(0..60).step_by(5).map(input).collect::<Vec<_>>())
        .unwrap();
    store.add_events(&[desktop(56, "", false)]).unwrap();
    run_check(&store, "");
    assert!(run_check(&store, "s\n").contains("No answers yet"));
    assert!(run_check(&store, "y\n").contains("1 of 1 blocks, 100%"));
}

#[test]
fn longer_blocks_are_checked_more_often() {
    let block = |start, end| {
        let block = crate::model::Block {
            start,
            end,
            state: State::Working,
            project: None,
            estimated: false,
            corrected: false,
            why: String::new(),
            rules: 1,
        };
        report::view(&Utc, block)
    };
    let mut rng = StdRng::seed_from_u64(3);
    let long = (0..2000)
        .filter(|_| pick(&mut rng, vec![block(0, 90), block(100, 110)], 1)[0].secs == 900)
        .count();
    assert!((1700..1900).contains(&long), "{long} of 2000");
    assert_eq!(
        pick(&mut rng, vec![block(0, 90), block(100, 110)], 3).len(),
        2,
        "never the same block twice"
    );
}

#[test]
fn export_adds_up_and_disarms_formulas() {
    let (_dir, mut store) = store();
    let mut evil = prompt(3, "s", "x", 5, Origin::Typed);
    if let crate::model::Kind::Prompt {
        project: Some(p), ..
    } = &mut evil.kind
    {
        p.name = "=HYPERLINK(\"http://x\",\"a, b\")".into();
    }
    store.add_events(&[input(0), input(6), evil]).unwrap();
    let csv = export(&store, &Utc, Format::Csv, None, day(), LATER).unwrap();
    let mut rows = csv::Reader::from_reader(csv.as_bytes());
    let row = rows.records().next().unwrap().unwrap();
    assert_eq!(&row[4], "'=HYPERLINK(\"http://x\",\"a, b\")");
    assert_eq!((&row[2], &row[3]), ("70", "working"));

    let json: serde_json::Value =
        serde_json::from_str(&export(&store, &Utc, Format::Json, None, day(), LATER).unwrap())
            .unwrap();
    let working = json
        .as_array()
        .unwrap()
        .iter()
        .filter(|b| b["state"] == "working");
    assert_eq!(
        working.map(|b| b["secs"].as_i64().unwrap()).sum::<i64>(),
        secs(&store)
    );
    for cell in ["+1", "-1", "@x", "\t=1", " =1"] {
        assert!(text::csv_cell(cell).starts_with('\''), "{cell:?}");
    }
    assert_eq!(text::csv_cell("beam-2"), "beam-2");
}

#[test]
fn export_includes_early_corrections_without_legacy_paths() {
    let (_dir, mut db) = store();
    db.add_events(&[input(0)]).unwrap();
    let project = Project {
        key: "path:m:/private-marker/beam".into(),
        name: "beam".into(),
    };
    db.add_correction(
        T0 - 8640,
        T0 - 8630,
        Some(State::Working),
        Some(Some(project)),
    )
    .unwrap();
    let json = export(&db, &Utc, Format::Json, None, day(), LATER).unwrap();
    assert!(json.contains("beam"));
    assert!(!json.contains("private-marker"));
    assert!(project_named(&db, r"C:\private-marker\beam").is_err());
}
