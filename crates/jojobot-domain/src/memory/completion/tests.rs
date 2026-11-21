use super::super::{filter, readiness};
use super::*;

fn bag(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

/// **Finished is one thing on every kind that can finish**: a project holding
/// `done` and a promise holding `ended` are both met, and each one's open pair
/// is not.
#[test]
fn a_done_project_and_an_ended_promise_are_both_met() {
    let none = bag(&[]);
    let kept = bag(&[("promised_by", "2026-12-01"), ("ended", "delivered")]);
    let open = bag(&[("promised_by", "2026-12-01")]);
    assert!(is_met("project", &bag(&[("status", "done")]), &none));
    assert!(!is_met("project", &bag(&[("status", "now")]), &none));
    assert!(is_met("promise", &kept, &none));
    assert!(!is_met("promise", &open, &none));
}

/// **An unmapped status and a thing nothing can finish are told apart** from an
/// open one, and the instance's own mapping of a word finishes a project.
#[test]
fn unmapped_and_never_are_told_apart_from_open() {
    let none = bag(&[]);
    let odd = bag(&[("status", "parked")]);
    assert_eq!(
        completion("project", &odd, &none),
        Completion::UnmappedStatus("parked".into())
    );
    assert!(is_met(
        "project",
        &odd,
        &bag(&[("status_word/parked", "done")])
    ));
    assert_eq!(completion("person", &none, &none), Completion::Never);
    assert_eq!(
        completion("trip", &bag(&[("status", "done")]), &none),
        Completion::Never
    );
}

struct Held(BTreeMap<String, (&'static str, BTreeMap<String, String>)>);

impl filter::Lookup for Held {
    fn thing(&self, handle: &str) -> Option<filter::Subject<'_>> {
        self.0.get(handle).map(|(kind, fields)| filter::Subject {
            kind,
            fields,
            archived: false,
        })
    }
    fn instance(&self) -> &BTreeMap<String, String> {
        static NONE: BTreeMap<String, String> = BTreeMap::new();
        &NONE
    }
}

/// **Readiness reads the one predicate**: work depending on a done project and
/// an ended promise is ready; on an unmapped project it is blocked and says so;
/// on a person it is blocked and says it can never finish.
#[test]
fn readiness_reads_the_same_predicate_on_any_kind() {
    let world = Held(BTreeMap::from([
        (
            "project:atlas".into(),
            ("project", bag(&[("status", "done")])),
        ),
        (
            "promise:return-the-wrench".into(),
            (
                "promise",
                bag(&[("promised_by", "2026-12-01"), ("ended", "delivered")]),
            ),
        ),
        (
            "project:atlas-two".into(),
            ("project", bag(&[("status", "parked")])),
        ),
        ("person:homer".into(), ("person", bag(&[]))),
    ]));
    let ready = bag(&[("depends_on", "project:atlas, promise:return-the-wrench")]);
    let subject = |fields| filter::Subject {
        kind: "work",
        fields,
        archived: false,
    };
    assert!(readiness::is_ready(&subject(&ready), &world));
    let odd = bag(&[("depends_on", "project:atlas-two")]);
    assert_eq!(
        readiness::blocked_by(&subject(&odd), &world),
        vec![readiness::Blocker::Dependency {
            handle: "project:atlas-two".into(),
            why: readiness::Why::UnmappedStatus
        }]
    );
    let person = bag(&[("depends_on", "person:homer")]);
    assert_eq!(
        readiness::blocked_by(&subject(&person), &world),
        vec![readiness::Blocker::Dependency {
            handle: "person:homer".into(),
            why: readiness::Why::Never
        }]
    );
}

/// **An ended thing is finished and stops being due, even when its status maps to
/// nothing**: work holding an unmapped status AND the ending word of its
/// carrier is met by the ending, the finished filter holds, work that depends on
/// it is ready, and the due-move clears its derived due day (the written
/// `runs_out` stays).
#[test]
fn an_ended_thing_with_an_unmapped_status_is_finished_and_stops_being_due() {
    let none = bag(&[]);
    let before = bag(&[("status", "parked"), ("runs_out", "2026-12-01")]);
    let ended = bag(&[
        ("status", "parked"),
        ("runs_out", "2026-12-01"),
        ("ended", "kept"),
    ]);
    assert_eq!(
        completion("work", &before, &none),
        Completion::UnmappedStatus("parked".into())
    );
    assert_eq!(completion("work", &ended, &none), Completion::Met);
    let world = Held(BTreeMap::from([(
        "work:phi".into(),
        ("work", ended.clone()),
    )]));
    let subject = |fields| filter::Subject {
        kind: "work",
        fields,
        archived: false,
    };
    assert!(filter::Filter::Finished.holds_in(&subject(&ended), &world));
    assert!(!filter::Filter::Finished.holds_in(&subject(&before), &world));
    let needs = bag(&[("depends_on", "work:phi")]);
    assert!(readiness::is_ready(&subject(&needs), &world));
    let shipped = crate::attention::shipped();
    let carriers: Vec<&dyn crate::attention::Carrier> = shipped.iter().map(AsRef::as_ref).collect();
    let day: jiff::civil::Date = "2026-12-01".parse().expect("a day");
    let moved = crate::attention::moved_due_moment_as(
        "work",
        &carriers,
        Some(day),
        &before,
        &ended,
        &none,
        "2026-11-21".parse().expect("a day"),
    );
    assert_eq!(moved, crate::attention::DueMove::Cleared);
}
