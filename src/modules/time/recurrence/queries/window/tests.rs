use super::*;
use crate::modules::time::{
    events::EventData,
    recurrence::{
        model::{Ending, Exception, Frequency, Rule, SeriesData},
        schedule::take_construction_count,
    },
};
use rusqlite::Connection;
use serde_json::json;

#[test]
fn time_query_window_reuses_schedule_across_dst_gap_cancelled_and_moved_slots() {
    let event: EventData = serde_json::from_value(json!({
        "title":"Synthetic DST series",
        "time":{"type":"timed","start_at":"2026-03-07T07:30:00.000000000Z","end_at":"2026-03-07T08:30:00.000000000Z","time_zone":"America/New_York"}
    })).unwrap();
    let mut moved = event.clone();
    moved.title = "Moved final slot".into();
    moved.time = EventTime::Timed {
        start_at: "2026-03-07T15:00:00.000000000Z".into(),
        end_at: "2026-03-07T16:00:00.000000000Z".into(),
        time_zone: "America/New_York".into(),
    };
    let series = Series {
        id: "measured-series".into(),
        version: 2,
        deleted: false,
        data: Some(SeriesData {
            event,
            rule: Rule {
                frequency: Frequency::Daily,
                interval: 1,
                weekdays: vec![],
                ending: Ending::Count { count: 5 },
            },
            exceptions: vec![
                Exception {
                    position: 2,
                    cancelled: true,
                    data: None,
                },
                Exception {
                    position: 4,
                    cancelled: false,
                    data: Some(moved),
                },
            ],
        }),
    };
    assert!(series.valid());
    let mut c = Connection::open_in_memory().unwrap();
    c.execute_batch(
        "CREATE TABLE calendar_series(id TEXT,version INTEGER,deleted INTEGER,data TEXT)",
    )
    .unwrap();
    c.execute(
        "INSERT INTO calendar_series VALUES(?1,?2,0,?3)",
        (
            &series.id,
            series.version,
            serde_json::to_string(&series.data).unwrap(),
        ),
    )
    .unwrap();
    let (start, end) = ("2026-03-07", "2026-03-11");
    let (from, until) = (
        "2026-03-07T05:00:00.000000000Z",
        "2026-03-11T04:00:00.000000000Z",
    );
    let upper = dates::instant(until).unwrap();
    let search = Search::new(None).unwrap();
    let data = series.data.as_ref().unwrap();
    take_construction_count();
    // The former window built one schedule to seek, then rebuilt it for each
    // projected position: regular slots 0,1,3 and the moved exception at 4.
    let _seek_schedule = Schedule::new(&data.event, &data.rule).unwrap();
    let mut legacy = Vec::new();
    for position in [0, 1, 3, 4] {
        let rebuilt = Schedule::new(&data.event, &data.rule).unwrap();
        let instance = project_with_schedule(&series, &rebuilt, position, Some(upper))
            .unwrap_or_else(|_| panic!("valid synthetic instance"));
        push_visible(&mut legacy, instance, start, end, from, until, &search)
            .unwrap_or_else(|_| panic!("valid synthetic window"));
    }
    let old_constructions = take_construction_count();
    let tx = c.transaction().unwrap();
    let actual = instances(&tx, start, end, from, until, &search)
        .unwrap_or_else(|_| panic!("valid synthetic window"));
    let new_constructions = take_construction_count();
    assert_eq!(actual, legacy);
    assert_eq!(
        actual
            .iter()
            .map(|v| v["position"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [0, 3, 4]
    );
    assert_eq!(
        actual[1]["data"]["time"]["start_at"],
        "2026-03-10T06:30:00.000000000Z"
    );
    assert_eq!((old_constructions, new_constructions), (5, 1));
    eprintln!(
        "same DST/cancel/move window: Schedule constructions={old_constructions} -> {new_constructions}; identical full output, 3 visible slots"
    );
}
