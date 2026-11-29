mod support;
use support::{
    bare_recall, by_view, listed_object, no_follow, of_nothing, of_records, recall_json,
};

use super::*;
use crate::harness::*;
use crate::memory::RenameEntityArgs;
use crate::memory::archive_entity::ArchiveEntityArgs;
use crate::memory::testing::*;
use crate::session::testing::{seeded_amend, seeded_journal, seeded_journal_entry, seeded_wrap};

use jojobot_domain::memory::Boot;
use jojobot_domain::memory::search::RankedPage;
use jojobot_domain::teaching::testing::InMemoryTeachings;

/// A fresh, empty store, shared across a setup handler and a test handler
/// so both see the same entities — the shape the search-routed path needs
/// proving against: a store real writes landed in, and a search port
/// configured separately from it.
fn shared_memory() -> crate::harness::Served {
    crate::harness::Served::bare()
}

/// A handler over a given store and a given search port — the two halves
/// [`shared_memory`] and a caller-configured [`SpySearch`] let a test hold
/// apart, where [`handler`] fixes both.
fn handler_on(memory: crate::harness::Served, search: Arc<SpySearch>) -> Jojobot {
    crate::harness::handler_on_searching(&memory, search)
}

/// **The real entity a setup pass captured**, read back off the shared
/// store rather than hand-built — so the `Hit` a configured [`SpySearch`]
/// answers with is the thing that was actually written, not a guess at
/// its shape.
async fn captured(memory: &crate::harness::Served, id: &str) -> Entity {
    memory
        .reads
        .list_entities(None)
        .await
        .expect("list ok")
        .into_iter()
        .find(|e| e.id.as_str() == id)
        .unwrap_or_else(|| panic!("{id} was not captured"))
}

/// 🚨 **`near`'s `clock: "happened_at"` reaches the day a thing happened,
/// through the served surface** — not just the domain arithmetic
/// [`graph::tests`] already proves.
///
/// One claim, recorded on one day and carrying a `happened_at` far from
/// it. Both halves, on the SAME claim: a window around the day it
/// happened finds it, and a window around the day it was recorded does
/// not — the positive half proves the clock reaches its own field
/// through `parse_clock` and `NearArgs`, not merely that nothing
/// crashed.
#[tokio::test]
async fn nears_happened_at_clock_reaches_the_served_surface() {
    let jojobot = crate::harness::handler();
    let sid = writing_as(&jojobot);
    ensure(&jojobot, "person:milhouse").await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sid: Some(sid.clone()),
            recorded_at: Some("2026-08-16".into()),
            happened_at: Some("2027-06-01".into()),
            ..capture_args("person:milhouse", "booked the trip for next June")
        },
    )
    .await;

    let near_the_event = recall_json(
        &jojobot,
        RecallArgs {
            sid: Some(sid.clone()),
            near: Some(NearArgs {
                day: Some("2027-06-04".into()),
                within_days: Some(7),
                clock: Some("happened_at".into()),
            }),
            ..recall_args("person:milhouse")
        },
    )
    .await
    .to_string();
    assert!(
        near_the_event.contains("booked the trip"),
        "a window around the day the claim HAPPENED did not find it: {near_the_event}",
    );

    let near_the_recording = recall_json(
        &jojobot,
        RecallArgs {
            sid: Some(sid),
            near: Some(NearArgs {
                day: Some("2026-08-18".into()),
                within_days: Some(7),
                clock: Some("happened_at".into()),
            }),
            ..recall_args("person:milhouse")
        },
    )
    .await
    .to_string();
    assert!(
        !near_the_recording.contains("booked the trip"),
        "a window around the day the claim was RECORDED found it on the happened-at clock, \
             so this clock is reading the wrong field: {near_the_recording}",
    );
}

/// **A carrier the read has never seen appears in the same answer, and the
/// read does not change.**
///
/// This is the only thing that tells a general read from one that looks
/// general. The shape alone proves nothing: a read that asks a list it
/// built itself has exactly the same code as one that asks a list it was
/// given, and only a carrier from outside can say which it is.
///
/// **The stub lives here and nowhere else.** Nothing in the software ships
/// it, nothing registers it, and the read has no branch for its kind — it
/// is handed to the handler and turns up in the answer.
///
/// **Found by its interface's key, never by a kind — the case that proves
/// the point.** `Pledges` claims no kind at all: there is nothing left on
/// `Carrier` to claim one with. A `person`, a kind its own code never
/// names, still turns up the moment it carries the key — proving the read
/// is genuinely structural and not a kind check wearing a new name.
/// Paired with the negative: a thing carrying NONE of the key, whatever
/// its kind, stays out — or this passes against a read that keeps
/// everything.
#[tokio::test]
async fn a_carrier_the_read_never_heard_of_answers_in_the_same_read() {
    /// A promise falls due on the day it says it does. Two lines of
    /// arithmetic that share nothing with a loop's, and no kind at all —
    /// `Carrier` has nowhere left to put one.
    struct Pledges;

    impl attention::Carrier for Pledges {
        fn interface(&self) -> jojobot_domain::memory::types::DeclaredType {
            jojobot_domain::memory::types::DeclaredType::new(
                "promises",
                vec![jojobot_domain::memory::types::Field::new(
                    "promised_for",
                    jojobot_domain::memory::types::ValueType::Date,
                )],
            )
        }

        fn due(&self, fields: &std::collections::BTreeMap<String, String>) -> attention::Due {
            match fields.get("promised_for").map(|held| held.trim().parse()) {
                Some(Ok(day)) => attention::Due::On(day),
                Some(Err(_)) => attention::Due::Unreadable,
                None => attention::Due::Never,
            }
        }
    }

    let mut carriers = attention::shipped();
    carriers.push(Box::new(Pledges));
    let jojobot = crate::harness::handler_indexed_with_carriers(carriers);
    let sid = writing_as(&jojobot);

    // One owed and one not — the whole answer turns on the carrier's own
    // arithmetic, which the read has never read.
    for (slug, promised_for) in [("phi", "2026-08-01"), ("sigma", "2026-09-30")] {
        ensure(&jojobot, &format!("work:{slug}")).await;
        capture_ok(
            &jojobot,
            CaptureArgs {
                sid: Some(sid.clone()),
                sets: Some(
                    [("promised_for".to_string(), promised_for.to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..capture_args(&format!("work:{slug}"), "a promise")
            },
        )
        .await;
    }
    // A DIFFERENT kind, carrying the same key and owed the same way — the
    // carrier's own code never says "person", and it is found anyway.
    ensure(&jojobot, "person:beta").await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sid: Some(sid.clone()),
            sets: Some(
                [("promised_for".to_string(), "2026-08-01".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("person:beta", "a person can promise something too")
        },
    )
    .await;
    // And a thing carrying none of the key at all, whatever it is.
    ensure(&jojobot, "person:alpha").await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sid: Some(sid.clone()),
            ..capture_args("person:alpha", "a person is never late")
        },
    )
    .await;

    let owed = recall_json(
        &jojobot,
        RecallArgs {
            sid: Some(sid),
            // **One selection reaching every kind**, which is what
            // makes this the SAME answer rather than two reads
            // compared.
            fields: Some(vec![KeyFilterArgs {
                key: Some("promised_for".into()),
                value: None,
                compare: None,
                scope: None,
            }]),
            overdue: Some(OverdueArgs {
                as_of: Some("2026-08-19".into()),
            }),
            ..of_nothing()
        },
    )
    .await;
    let said = owed.to_string();
    assert!(
        said.contains("work:phi"),
        "the stub carrier's own due moment reached the answer: {said}",
    );
    assert!(
        !said.contains("work:sigma"),
        "…and its arithmetic decided, rather than everything of that kind coming back: {said}",
    );
    assert!(
        said.contains("person:beta"),
        "found by the key it carries, over a kind the carrier's own code never names: {said}",
    );
    assert!(
        !said.contains("person:alpha"),
        "carrying none of any carrier's key owes nothing, whatever its kind: {said}",
    );
}

/// **A read can ask who backs each value it is about to act on.**
///
/// Two writes to one key — a guess, then the user's own word — and the
/// answer names the certainty of the one that WON. **The loser's is not
/// reported**, which is what stops this passing against a build that hands
/// back whichever claim it met first.
#[tokio::test]
async fn a_read_can_ask_who_backs_the_value_it_is_about_to_act_on() {
    let jojobot = handler();
    let sid = writing_as(&jojobot);
    async fn wrote(jojobot: &Jojobot, sid: &str, content: &str, rent: &str, testimony: bool) {
        capture_ok(
            jojobot,
            CaptureArgs {
                sid: Some(sid.to_string()),
                provenance: Some(if testimony { "testimony" } else { "inference" }.into()),
                sets: Some(
                    [("rent".to_string(), rent.to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..capture_args("person:alpha", content)
            },
        )
        .await;
    }
    wrote(
        &jojobot,
        &sid,
        "worked it out from the listing",
        "900",
        false,
    )
    .await;
    wrote(&jojobot, &sid, "their own word about the rent", "950", true).await;

    let read = jojobot
        .recall(Parameters(RecallArgs {
            sid: Some(sid.clone()),
            backing: Some(true),
            facts: None,
            ..recall_args("person:alpha")
        }))
        .await
        .expect("the read answers");
    let object = json_of(&read)["objects"][0].clone();
    assert_eq!(
        object["fields"]["rent"], "950",
        "the newest write is not the value: {object}"
    );
    assert_eq!(
        object["fields_backing"]["rent"]["provenance"], "testimony",
        "the value the user stated reads as a guess: {object}",
    );

    // **The answer that asked does not also carry the pointer**, which is
    // what stops the check below passing against a build that names the
    // call on every answer whether or not it left anything out.
    assert!(
        object["fields_backing_note"].is_null(),
        "the answer carrying the backing also tells the caller how to get it: {object}",
    );

    // **A read that did not ask carries no backing — and says so.** A value
    // arriving bare would otherwise read as one nobody stands behind, which
    // is a different answer from one nobody asked about.
    let plain = jojobot
        .recall(Parameters(RecallArgs {
            sid: Some(sid),
            facts: None,
            ..recall_args("person:alpha")
        }))
        .await
        .expect("the read answers");
    let object = json_of(&plain)["objects"][0].clone();
    assert!(
        object["fields_backing"].is_null(),
        "a read that asked for no backing was given some anyway: {object}",
    );
    assert!(
        object["fields_backing_note"]
            .as_str()
            .is_some_and(|note| note.contains("backing")),
        "the answer leaves the backing out and does not say it exists: {object}",
    );
}

/// 🚨 **The caveat rides the value it is about.**
///
/// A record may say why its value is what it is — that a date was
/// approximated, what a number counts, what the operator hedged. **Read the
/// THING and the values come back folded, and that sentence was one hop
/// away with nothing pointing at it**: the page a person actually looks at
/// was the one place the caveat was missing, and a value with a caveat read
/// as flat fact.
///
/// **Paired, and the pair is the whole case.** A value whose record carries
/// a note carries it here; a value whose record carries none carries no key
/// at all. ⛔️ **The positive alone passes against a build that always emits
/// the field**, and an empty string would be worse than the absence — a
/// reader cannot tell it from a note somebody wrote saying nothing.
#[tokio::test]
async fn a_value_whose_record_says_why_carries_that_note_and_one_with_none_carries_no_key() {
    let jojobot = handler();
    let sid = writing_as(&jojobot);
    async fn wrote(jojobot: &Jojobot, sid: &str, key: &str, value: &str, why: Option<&str>) {
        capture_ok(
            jojobot,
            CaptureArgs {
                sid: Some(sid.to_string()),
                provenance: Some("testimony".into()),
                details: why.map(str::to_string),
                sets: Some([(key.to_string(), value.to_string())].into_iter().collect()),
                ..capture_args("person:alpha", &format!("what the {key} is"))
            },
        )
        .await;
    }
    wrote(
        &jojobot,
        &sid,
        "moved_in",
        "2026-08-15",
        Some("exact day not given, approximated as mid-summer"),
    )
    .await;
    wrote(&jojobot, &sid, "rent", "950", None).await;

    let read = jojobot
        .recall(Parameters(RecallArgs {
            sid: Some(sid),
            backing: Some(true),
            facts: None,
            ..recall_args("person:alpha")
        }))
        .await
        .expect("the read answers");
    let object = json_of(&read)["objects"][0].clone();
    let backing = object["fields_backing"].clone();
    let notes = object["fields_backing_notes"].clone();

    let moved_in = backing["moved_in"]["claim"].as_str().expect("a claim");
    assert!(
        notes[moved_in]
            .as_str()
            .is_some_and(|note| note.contains("approximated")),
        "the value reads as flat fact and what its record says about it is not here: \
             {object}",
    );
    let rent = backing["rent"]["claim"].as_str().expect("a claim");
    assert!(
        notes[rent].is_null() && backing["rent"]["note"].is_null(),
        "a value whose record says nothing carries a note anyway: {object}",
    );
}

/// **Two runs in two zones disagree about whether a reading has gone
/// stale, and both are right.**
///
/// Whether a claim has passed the day its writer said it stays good is a
/// question about a DAY, and which day it is belongs to the run asking.
/// The marker read a clock in UTC, so a run west of it was told a claim was
/// stale while its own calendar still said the day had not arrived.
///
/// **One stored claim, read twice.** The day it stays good is the one the
/// eastern run has already passed and the western one has not, so the two
/// answers must differ — **and the pair is what proves it: a build reading
/// one clock answers both reads the same, whichever clock it reads.**
#[tokio::test]
async fn two_runs_in_two_zones_disagree_about_a_stale_reading() {
    let jojobot = handler();
    make_bot(&jojobot, "otto").await;
    ensure(&jojobot, "person:alpha").await;

    // Twenty-six hours apart, the widest the map goes, so their days never
    // coincide. Both answer `new`: a bot may have several runs at once,
    // which is what lets one case hold two of them in two zones.
    let behind = booted_in(&jojobot, "otto", "Etc/GMT+12", Some("new")).await;
    let ahead = booted_in(&jojobot, "otto", "Pacific/Kiritimati", Some("new")).await;

    // The claim stays good until the day it is in the EASTERN run — which
    // that run has reached and the western one has not.
    let day_in = |zone: &str| {
        jiff::Timestamp::now()
            .to_zoned(jiff::tz::TimeZone::get(zone).expect("a zone"))
            .date()
    };
    let stays_good_until = day_in("Etc/GMT+12");
    capture_ok(
        &jojobot,
        CaptureArgs {
            sid: Some(behind.clone()),
            stale_after: Some(stays_good_until.to_string()),
            ..capture_args("person:alpha", "the rent is 900 a month")
        },
    )
    .await;
    assert_ne!(
        day_in("Etc/GMT+12"),
        day_in("Pacific/Kiritimati"),
        "the two zones share a day, so this case can prove nothing today",
    );

    let read_by = async |sid: &str| {
        let read = jojobot
            .recall(Parameters(RecallArgs {
                sid: Some(sid.to_string()),
                ..recall_args("person:alpha")
            }))
            .await
            .expect("the read answers");
        json_of(&read)["objects"][0]["facts"][0]["stale"].clone()
    };

    assert!(
        read_by(&ahead).await == serde_json::json!(true),
        "the run whose day is past the one the claim stays good for reads it as fresh",
    );
    assert!(
        read_by(&behind).await.is_null(),
        "the run whose day has not reached it yet is told the reading has gone stale",
    );
}

/// **A claim past the day somebody set says so when it is read.**
///
/// It is not false and nothing here says it is: it is unverified, and a
/// reader is told to confirm it before acting. **Nothing fires** — no
/// sweep, no reminder; the claim says it when somebody looks.
///
/// Three claims, because the negative alone proves nothing: one past its
/// day, one still inside it, and one nobody set a day on. ⚠️ **The second
/// and third are what stop this passing on a build that marks everything
/// stale, and on one that reads absence as staleness.**
#[tokio::test]
async fn a_claim_past_the_day_it_stays_good_says_so_and_the_others_read_clean() {
    let jojobot = handler();
    let sid = writing_as(&jojobot);
    async fn claim(jojobot: &Jojobot, sid: &str, content: &str, stale_after: Option<&str>) {
        capture_ok(
            jojobot,
            CaptureArgs {
                sid: Some(sid.to_string()),
                stale_after: stale_after.map(str::to_string),
                ..capture_args("person:alpha", content)
            },
        )
        .await;
    }
    claim(
        &jojobot,
        &sid,
        "the rent is 900 a month",
        Some("2020-01-01"),
    )
    .await;
    claim(
        &jojobot,
        &sid,
        "the lease runs to the summer",
        Some("2099-01-01"),
    )
    .await;
    claim(&jojobot, &sid, "she keeps a spare key under the pot", None).await;

    let read = jojobot
        .recall(Parameters(RecallArgs {
            sid: Some(sid.clone()),
            ..recall_args("person:alpha")
        }))
        .await
        .expect("the read answers");
    let facts = json_of(&read)["objects"][0]["facts"].clone();
    let of_claim = |needle: &str| {
        facts
            .as_array()
            .expect("the records")
            .iter()
            .find(|fact| fact["content"].as_str().is_some_and(|c| c.contains(needle)))
            .unwrap_or_else(|| panic!("no record saying {needle}: {facts}"))
            .clone()
    };

    let stale = of_claim("rent");
    assert!(
        stale["stale"] == serde_json::json!(true) && stale["stale_note"].is_string(),
        "a claim past its day does not say so: {stale}",
    );
    assert_eq!(
        stale["stale_after"], "2020-01-01",
        "the day itself does not come back: {stale}",
    );

    let fresh = of_claim("lease");
    assert!(
        fresh["stale"].is_null(),
        "a claim inside its window is reported as wanting a look: {fresh}",
    );
    assert_eq!(fresh["stale_after"], "2099-01-01");

    // **Absence is not staleness.** Most claims never need looking at
    // again, and a build that read a missing day as a passed one would make
    // every record in the store suspect.
    let ordinary = of_claim("spare key");
    assert!(
        ordinary["stale"].is_null(),
        "a claim nobody set a day on is reported as wanting a look: {ordinary}",
    );
    assert!(
        ordinary["stale_after"].is_null(),
        "a claim nobody set a day on came back carrying one: {ordinary}",
    );
}

/// **The values a key already holds, so a caller picks one instead of
/// inventing a spelling.**
///
/// A dynamic enum rather than a constraint: the answer says what is
/// recorded and how much of it, and **a value nobody has used is still
/// written**. The second half of this case is what stops the first from
/// being satisfied by a build that turned the list into a rule.
///
/// **It also cannot be satisfied by a build that ignores the store.** The
/// colour written half way through is invented here, so a hardcoded list
/// cannot contain it, and the counts change between the two reads.
#[tokio::test]
async fn recall_says_which_values_a_key_already_holds_and_refuses_no_new_one() {
    let jojobot = handler();
    let sid = writing_as(&jojobot);
    async fn paint(jojobot: &Jojobot, sid: &str, handle: &str, colour: &str) {
        capture_ok(
            jojobot,
            CaptureArgs {
                sid: Some(sid.to_string()),
                sets: Some(
                    [("colour".to_string(), colour.to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..capture_args(handle, "what colour it is")
            },
        )
        .await;
    }
    async fn asking(jojobot: &Jojobot, sid: &str, key: &str) -> serde_json::Value {
        let answered = jojobot
            .recall(Parameters(RecallArgs {
                kind: Some("thing".into()),
                values: Some(key.to_string()),
                sid: Some(sid.to_string()),
                // The selection is the kind, not one handle: the values in
                // use are asked of every thing, which is the question a
                // caller picking a colour is asking.
                subject: None,
                facts: None,
                ..recall_args("thing:kettle")
            }))
            .await
            .expect("a read of what is in use is an answer");
        json_of(&answered)
    }
    paint(&jojobot, &sid, "thing:kettle", "dark green").await;
    paint(&jojobot, &sid, "thing:jukebox", "dark green").await;
    paint(&jojobot, &sid, "thing:floor-pump", "amber").await;

    let body = asking(&jojobot, &sid, "colour").await;
    let values = &body["values"];
    assert_eq!(values["key"], "colour", "the answer names the key: {body}");
    assert_eq!(
        values["in_use"],
        serde_json::json!([
            {"value": "dark green", "things": 2},
            {"value": "amber", "things": 1},
        ]),
        "the values in use, most used first, each with how many things hold it: {body}"
    );
    assert_eq!(values["distinct"], 2, "how many values exist: {body}");

    // **The half that matters: a value nobody has used is written.** This
    // is a read of what is recorded, never a rule about what may be.
    let invented = "chartreuse";
    paint(&jojobot, &sid, "thing:bar-tape", invented).await;
    let after = asking(&jojobot, &sid, "colour").await;
    assert_eq!(
        after["values"]["distinct"], 3,
        "the new value is in use now: {after}"
    );
    assert!(
        after["values"]["in_use"]
            .as_array()
            .expect("the values in use")
            .iter()
            .any(|v| v["value"] == invented && v["things"] == 1),
        "a value that was in no list is recorded and comes back: {after}"
    );

    // **A key nobody has written is an answer.** Nothing is there to pick
    // from, and that is a fact about the store rather than a refusal.
    let unused = asking(&jojobot, &sid, "smell").await;
    assert_ne!(
        unused["status"], "blocked",
        "an unused key is no refusal: {unused}"
    );
    assert_eq!(
        unused["values"]["in_use"],
        serde_json::json!([]),
        "an unused key comes back with nothing in use: {unused}"
    );
    assert_eq!(unused["values"]["distinct"], 0, "and says so: {unused}");
}

/// A rhythm under something, holding a whole schedule.
async fn a_rhythm(jojobot: &Jojobot, handle: &str, cadence: &str, counts_from: &str) {
    ensure(jojobot, "thing:kettle").await;
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some("thing:kettle".into()),
            ..add_args("rhythm", handle, handle)
        }))
        .await
        .expect("add ok");
    capture_ok(
        jojobot,
        CaptureArgs {
            sets: Some(
                [
                    ("cadence_days".to_string(), cadence.to_string()),
                    ("advances_from".to_string(), "due_date".to_string()),
                    ("counts_from".to_string(), counts_from.to_string()),
                ]
                .into_iter()
                .collect(),
            ),
            ..capture_args(&format!("rhythm:{handle}"), "the loop, set up")
        },
    )
    .await;
}

/// Which handles an answer came back with, in order.
fn handles(body: &serde_json::Value) -> Vec<String> {
    body["objects"]
        .as_array()
        .expect("an answer carries objects")
        .iter()
        .map(|o| {
            o["id"]
                .as_str()
                .expect("an object has a handle")
                .to_string()
        })
        .collect()
}

/// 🚨 **A read answers in the day the run states, not the day the server
/// is having.**
///
/// Rule 222 does not distinguish a read from a write: a read that resolves
/// today off the clock is the server assuming a frame. A session working
/// through last March asking what has gone quiet is handed a WRONG ANSWER,
/// and nothing later contradicts it — where a wrongly dated write at least
/// leaves a record somebody can find.
///
/// The loop here fell due six days after the day the run states, so it has
/// gone quiet on the clock and has NOT gone quiet in March. **Both halves
/// against one store**: a run that stated no day still gets the clock, or
/// this becomes a change that breaks every caller that never stated one.
#[tokio::test]
async fn a_read_answers_in_the_day_the_run_states() {
    let jojobot = handler();
    make_bot(&jojobot, "otto").await;
    a_rhythm(&jojobot, "descale", "7", "2026-03-14").await;

    let acting = sid_of(&json_of(
        &jojobot
            .start_here(Parameters(OrientArgs {
                agent: None,
                request_id: None,
                compacted: None,
                claim: None,
                bot: Some("otto".into()),
                today: Some("2026-03-15".into()),
                resume: Some("new".into()),
                brief: Some(true),
                timezone: None,
                skill: None,
                section: None,
                sid: None,
                ask_for_code: None,
                challenge: None,
                code: None,
                offer_code: None,
            }))
            .await
            .expect("the boot call is ok"),
    ))
    .expect("a boot that states a day hands back a handle");

    let in_march = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("rhythm".into()),
            overdue: Some(OverdueArgs { as_of: None }),
            sid: Some(acting.clone()),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        in_march["overdue_as_of"], "2026-03-15",
        "the read was taken as of the server's day: {in_march}"
    );
    assert!(
        handles(&in_march).is_empty(),
        "the loop falls due on the twenty-first and this run is on the fifteenth: {in_march}"
    );

    // ⚠️ **A run that stated no day still gets the clock**, and the loop
    // that had not gone quiet in March has gone quiet by now. Without this
    // half the case passes on a build that answers nothing to anybody.
    let now = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("rhythm".into()),
            overdue: Some(OverdueArgs { as_of: None }),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        handles(&now),
        vec!["rhythm:descale".to_string()],
        "a run that stated no day is answered on the clock: {now}"
    );

    // **And a day the call names still wins over the run's.** A run working
    // through a period asks about other days, exactly as it writes about
    // them.
    let named = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("rhythm".into()),
            overdue: Some(OverdueArgs {
                as_of: Some("2026-03-30".into()),
            }),
            sid: Some(acting),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(named["overdue_as_of"], "2026-03-30");
    assert_eq!(handles(&named), vec!["rhythm:descale".to_string()]);
}

/// 🚨 **The owed read orders what it found, oldest due first — "which has
/// gone quiet longest" answered by the order alone, not by a caller
/// re-sorting a bag of dates it was never given.**
///
/// `descale` is named ahead of `polish` alphabetically and falls due
/// LATER; `polish` falls due first. A read that merely filtered and left
/// the scan's own order standing would show `descale` first — this case
/// only passes if something actually orders by how overdue each one is.
///
/// **And it states the distance, not only the order.** An order a caller
/// cannot check is one they have to trust — polish fell due on 2026-01-08
/// and descale on 2026-03-08, 144 and 85 days respectively before
/// 2026-06-01, computed independently of `Due::staleness`'s own sort key
/// so this cannot pass on a build that orders correctly but reports the
/// wrong number.
#[tokio::test]
async fn the_owed_read_orders_the_longest_quiet_first() {
    let jojobot = handler();
    make_bot(&jojobot, "otto").await;
    a_rhythm(&jojobot, "polish", "7", "2026-01-01").await;
    a_rhythm(&jojobot, "descale", "7", "2026-03-01").await;

    let found = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("rhythm".into()),
            overdue: Some(OverdueArgs {
                as_of: Some("2026-06-01".into()),
            }),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        handles(&found),
        vec!["rhythm:polish".to_string(), "rhythm:descale".to_string()],
        "polish fell due in January and descale in March, so polish has gone quiet longer \
             and belongs first: {found}",
    );
    assert_eq!(
        found["objects"][0]["overdue_by_days"], 144,
        "polish fell due on 2026-01-08, 144 days before the day asked about: {found}",
    );
    assert_eq!(
        found["objects"][1]["overdue_by_days"], 85,
        "descale fell due on 2026-03-08, 85 days before the day asked about: {found}",
    );

    // The paired negative: a read that asks no overdue question states no
    // distance either, on the same objects.
    let unfiltered = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("rhythm".into()),
            ..of_nothing()
        },
    )
    .await;
    assert!(
        unfiltered["objects"]
            .as_array()
            .expect("objects")
            .iter()
            .all(|o| o.get("overdue_by_days").is_none()),
        "no overdue question was asked, so no distance is answered: {unfiltered}",
    );
}

/// **A loop whose schedule cannot be read has no distance, and it still
/// sorts first.**
///
/// `Due::staleness` already puts `Unreadable` ahead of every dated one —
/// loud, because nothing here can say exactly how late it is, so it does
/// not hide behind a number that can be measured. That domain rule had no
/// case proving it through the served surface, only the unit test on
/// `Due::staleness` itself; this is the served one, and it is what tells a
/// caller whether the position is a domain guarantee or an accident of
/// this one store's scan order.
#[tokio::test]
async fn an_unreadable_schedule_sorts_first_and_carries_no_distance() {
    let (jojobot, served) = crate::harness::handler_staged();
    a_rhythm(&jojobot, "descale", "7", "2026-08-01").await;
    ensure(&jojobot, "thing:kettle").await;
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some("thing:kettle".into()),
            ..add_args("rhythm", "half-made", "Half Made")
        }))
        .await
        .expect("add ok");
    // A loop made before the schedule was checked at the making: no verb
    // writes this any more, so it is staged the way it arose.
    served.fields_past_the_guard("rhythm:half-made", &[("advances_from", "due_date")]);

    let found = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("rhythm".into()),
            overdue: Some(OverdueArgs {
                as_of: Some("2026-09-01".into()),
            }),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        handles(&found),
        vec!["rhythm:half-made".to_string(), "rhythm:descale".to_string()],
        "the unreadable one sorts first, ahead of the dated one it would otherwise trail if \
             sorted by anything measurable: {found}",
    );
    assert!(
        found["objects"][0]["overdue_by_days"].is_null(),
        "nothing can say how late the unreadable one is, so its distance is null rather \
             than a guess: {found}",
    );
    assert_eq!(
        found["objects"][1]["overdue_by_days"], 24,
        "descale fell due on 2026-08-08, 24 days before the day asked about: {found}",
    );
}

/// **Which rhythms have gone quiet, as of a date the caller names.**
///
/// Two loops on different cadences and one date: the answer is the
/// difference between them. Asserted with the loop that is NOT overdue in
/// the same store, because an answer that returns everything is
/// indistinguishable from one that returns the right things.
///
/// The date is an argument, so the same store gives a different answer for
/// a later day — which is what makes *what is overdue as of next Friday* a
/// question this can be asked, and what stops the case rotting when the
/// calendar moves.
#[tokio::test]
async fn recall_says_which_rhythms_have_gone_quiet_as_of_a_date() {
    let jojobot = handler();
    a_rhythm(&jojobot, "descale", "7", "2026-08-01").await;
    a_rhythm(&jojobot, "deep-clean", "90", "2026-08-01").await;

    let quiet = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("rhythm".into()),
            overdue: Some(OverdueArgs {
                as_of: Some("2026-08-10".into()),
            }),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        handles(&quiet),
        vec!["rhythm:descale".to_string()],
        "the weekly loop fell due on the eighth and the quarterly one has not: {quiet}",
    );
    assert_eq!(
        quiet["overdue_as_of"], "2026-08-10",
        "the answer says which day it was asked about: {quiet}",
    );

    // The same store, a later day: the quarterly one has fallen due too.
    // Without this the case passes on a build that keeps whatever it likes.
    let later = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("rhythm".into()),
            overdue: Some(OverdueArgs {
                as_of: Some("2026-11-01".into()),
            }),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        handles(&later),
        // Oldest due first: descale fell due on the eighth of August,
        // deep-clean not until the end of October — descale has gone
        // quiet longer and sorts ahead of it.
        vec![
            "rhythm:descale".to_string(),
            "rhythm:deep-clean".to_string()
        ],
        "both loops have gone quiet by November: {later}",
    );

    // And the positive the filter rests on: without it the read is the
    // ordinary one and both come back whatever the date.
    let all = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("rhythm".into()),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        handles(&all).len(),
        2,
        "an unfiltered read keeps both: {all}"
    );
    assert_eq!(
        all["overdue_as_of"],
        serde_json::Value::Null,
        "and it names no date, because it asked about none: {all}",
    );
}

/// 🚨 **The overdue filter accounts for what it dropped.** Without this,
/// "not in this list" collapses "not due yet" into the same silence as
/// "the loop was never opened" or "nothing here carries a schedule" — the
/// same absence `near_unplaced` and `withheld` exist to stop a caller
/// mistaking for nothing having changed.
#[tokio::test]
async fn the_overdue_filter_says_how_many_it_dropped() {
    let jojobot = handler();
    a_rhythm(&jojobot, "descale", "7", "2026-08-01").await;
    a_rhythm(&jojobot, "deep-clean", "90", "2026-08-01").await;

    let quiet = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("rhythm".into()),
            overdue: Some(OverdueArgs {
                as_of: Some("2026-08-10".into()),
            }),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        handles(&quiet),
        vec!["rhythm:descale".to_string()],
        "the weekly loop is overdue and the quarterly one is not: {quiet}",
    );
    assert_eq!(
        quiet["overdue_excluded"], 1,
        "one rhythm was dropped by the filter and the count says how many: {quiet}",
    );

    // The positive the count rests on: a read that asked no overdue
    // question carries none, not a zero — there was no filter to report on.
    let all = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("rhythm".into()),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        all["overdue_excluded"],
        serde_json::Value::Null,
        "an unfiltered read names no count, because it dropped nothing and asked nothing: {all}",
    );
}

/// 🚨 **A browse that names no handle honours archived state.** The
/// direct door — naming the handle — stays open regardless, proved by
/// `an_archived_entitys_own_handle_still_returns_it_whole_with_its_reason`
/// in `list_entities.rs`: that case is untouched by this one and must
/// keep passing.
#[tokio::test]
async fn a_browse_with_no_handle_named_excludes_what_is_archived() {
    let jojobot = handler();
    ensure(&jojobot, "person:bart").await;
    ensure(&jojobot, "person:milhouse").await;
    jojobot
        .writes
        .archive_entity(&EntityId("person:bart".into()), "a mistaken write", None)
        .await
        .expect("archive_entity ok");

    let body = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("person".into()),
            ..of_nothing()
        },
    )
    .await;
    let ids: Vec<&str> = body["objects"]
        .as_array()
        .expect("an answer carries objects")
        .iter()
        .map(|o| o["id"].as_str().expect("an object has a handle"))
        .collect();
    assert!(
        !ids.contains(&"person:bart"),
        "an archived entity crossed a kind browse that named no handle: {body}",
    );
    assert!(
        ids.contains(&"person:milhouse"),
        "a live entity is missing from the same browse: {body}",
    );
}

/// 🚨 **The count `list_entities` already carries, on `recall`'s own
/// browse.** The exclusion above and this count are two different
/// fixes, and only one of them used to reach `recall` — a caller could
/// tell an archived entity was gone from the objects list but never how
/// many, so "only one exists" and "one was hidden" read alike.
#[tokio::test]
async fn a_browse_with_no_handle_named_reports_how_many_archival_excluded() {
    let jojobot = handler();
    ensure(&jojobot, "person:bart").await;
    ensure(&jojobot, "person:milhouse").await;
    jojobot
        .writes
        .archive_entity(&EntityId("person:bart".into()), "a mistaken write", None)
        .await
        .expect("archive_entity ok");

    let body = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("person".into()),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        body["archived_excluded"], 1,
        "one archived person did not count against a kind browse: {body}",
    );
}

/// 🚨 **A thing folded into another is out of `recall`'s kind browse and
/// counted, and the survivor is in.** The browse and `list_entities` hold one
/// rule: a folded thing is not a thing any more, and the direct door by its
/// handle still answers it.
#[tokio::test]
async fn a_kind_browse_leaves_out_a_merged_away_entity_and_counts_it() {
    let jojobot = handler();
    ensure(&jojobot, "person:bart").await;
    ensure(&jojobot, "person:milhouse").await;
    let landed = json_of(
        &jojobot
            .merge_entities(Parameters(crate::memory::merge_entities::MergeArgs {
                request_id: None,
                duplicate: "person:bart".into(),
                survivor: "person:milhouse".into(),
                reason: None,
                recorded_at: None,
                sid: Some(writing_as(&jojobot)),
            }))
            .await
            .expect("merge ok"),
    );
    assert_eq!(
        landed["merged"], "person:bart",
        "the merge landed: {landed}"
    );

    let body = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("person".into()),
            ..of_nothing()
        },
    )
    .await;
    let ids: Vec<&str> = body["objects"]
        .as_array()
        .expect("an answer carries objects")
        .iter()
        .filter_map(|o| o["id"].as_str())
        .collect();
    assert!(
        ids.contains(&"person:milhouse"),
        "the survivor is browsed: {body}"
    );
    assert!(
        !ids.contains(&"person:bart"),
        "a folded thing crossed a kind browse: {body}"
    );
    assert_eq!(body["merged_excluded"], 1, "{body}");
    assert_eq!(
        body["archived_excluded"], 0,
        "a folded thing is not counted as archived: {body}"
    );
}

/// 🚨 **A browse that holds something and left something out says how to get
/// it.** The count alone told a caller that an archived or a merged-away entity
/// was missing and nothing about where it went; only an EMPTY answer carried
/// the route. Now a non-empty answer that left either out names the call that
/// reads one, and the key that says where a merged one went. Paired with a
/// browse that left nothing out, which carries no note, so the note is not
/// something every answer pays for.
#[tokio::test]
async fn a_browse_that_holds_something_and_left_something_out_names_the_route() {
    let jojobot = handler();
    for handle in ["person:bart", "person:homer", "person:milhouse"] {
        ensure(&jojobot, handle).await;
    }
    jojobot
        .writes
        .archive_entity(&EntityId("person:bart".into()), "a mistaken write", None)
        .await
        .expect("archive_entity ok");
    let landed = json_of(
        &jojobot
            .merge_entities(Parameters(crate::memory::merge_entities::MergeArgs {
                request_id: None,
                duplicate: "person:homer".into(),
                survivor: "person:milhouse".into(),
                reason: None,
                recorded_at: None,
                sid: Some(writing_as(&jojobot)),
            }))
            .await
            .expect("merge ok"),
    );
    assert_eq!(landed["merged"], "person:homer", "{landed}");

    let body = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("person".into()),
            ..of_nothing()
        },
    )
    .await;
    assert!(
        !body["objects"].as_array().expect("objects").is_empty(),
        "the case is about an answer that holds something: {body}"
    );
    assert_eq!(body["archived_excluded"], 1, "{body}");
    assert_eq!(body["merged_excluded"], 1, "{body}");
    let note = body["excluded_note"]
        .as_str()
        .unwrap_or_else(|| panic!("a browse that left things out names no route: {body}"));
    assert!(
        note.contains("recall") && note.contains("merged_into"),
        "the note names the call that reads one and the key that says where a merged one went: {note}"
    );

    // Only archived left out: the note names the call and not the merged key.
    let archived_only = handler();
    for handle in ["person:bart", "person:milhouse"] {
        ensure(&archived_only, handle).await;
    }
    archived_only
        .writes
        .archive_entity(&EntityId("person:bart".into()), "a mistaken write", None)
        .await
        .expect("archive_entity ok");
    let body = recall_json(
        &archived_only,
        RecallArgs {
            kind: Some("person".into()),
            ..of_nothing()
        },
    )
    .await;
    let note = body["excluded_note"].as_str().expect("a note");
    assert!(
        note.contains("recall") && !note.contains("merged_into"),
        "the note speaks of what was left out and no more: {note}"
    );

    // Nothing left out: no note.
    let whole = handler();
    for handle in ["person:bart", "person:milhouse"] {
        ensure(&whole, handle).await;
    }
    let body = recall_json(
        &whole,
        RecallArgs {
            kind: Some("person".into()),
            ..of_nothing()
        },
    )
    .await;
    assert!(
        body.get("excluded_note").is_none(),
        "an answer that left nothing out carries a note: {body}"
    );
}

/// **The direct door excludes nothing, so it counts nothing.** Naming
/// the archived entity's own handle returns it whole — untouched by
/// this change — and the count reads zero rather than being left off,
/// the same way `overdue_excluded` is null only when no overdue
/// question was asked at all, never when the answer is zero.
#[tokio::test]
async fn a_direct_handle_on_an_archived_entity_reports_nothing_excluded() {
    let jojobot = handler();
    ensure(&jojobot, "person:bart").await;
    jojobot
        .writes
        .archive_entity(&EntityId("person:bart".into()), "a mistaken write", None)
        .await
        .expect("archive_entity ok");

    let body = recall_json(
        &jojobot,
        RecallArgs {
            subject: Some("person:bart".into()),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        body["archived_excluded"], 0,
        "a direct-handle read excluded nothing, so it should count nothing: {body}",
    );
}

/// **A rhythm that cannot say when it is due is overdue**, which is the
/// loud answer rather than the tidy one: the alternative is a half-built
/// loop that surfaces at no boot ever and is never heard from again.
///
/// It comes back carrying its fields, so the caller can see which key it is
/// short of.
/// **The same stored loop has fallen due in one zone and not yet in the
/// other, and both answers are right.**
///
/// This is the sharp end of the frame belonging to the caller. One row, one
/// question, two runs — and a loop that falls due today has genuinely
/// arrived for the run whose day it already is and genuinely has not for
/// the run still on yesterday. **It is not a fault and there is nothing to
/// work around**, which is why the door says so in its own text.
///
/// The two zones are twenty-six hours apart, the widest the map goes, so
/// their local dates differ at every instant and this case does not pass or
/// fail by the hour it is run at. The due date is worked out from the
/// leading zone's own today, so nothing here rots when the calendar moves.
///
/// **Both directions are asserted in the one case.** A build ignoring zones
/// gives the two runs one answer, whichever answer that is, so pinning only
/// the arrival or only the absence would pass on it.
#[tokio::test]
async fn one_loop_falls_due_in_one_zone_and_not_yet_in_the_other() {
    let jojobot = handler();
    make_bot(&jojobot, "otto").await;

    let day_in = |zone: &str| {
        jiff::Timestamp::now()
            .to_zoned(jiff::tz::TimeZone::get(zone).expect("a zone"))
            .date()
    };
    // A cadence of one day counting from the leading zone's yesterday: the
    // loop falls due on that zone's TODAY, which every other zone on the
    // map is either on or behind.
    let counts_from = day_in("Pacific/Kiritimati")
        .yesterday()
        .expect("a day before");
    a_rhythm(&jojobot, "descale", "1", &counts_from.to_string()).await;

    let overdue_for = async |sid: String| {
        let body = recall_json(
            &jojobot,
            RecallArgs {
                kind: Some("rhythm".into()),
                sid: Some(sid),
                // No `as_of`: the whole point is which day the RUN
                // thinks it is.
                overdue: Some(OverdueArgs { as_of: None }),
                ..of_nothing()
            },
        )
        .await;
        (handles(&body), body)
    };

    let ahead = booted_in(&jojobot, "otto", "Pacific/Kiritimati", Some("new")).await;
    let behind = booted_in(&jojobot, "otto", "Etc/GMT+12", Some("new")).await;
    let (arrived, ahead_body) = overdue_for(ahead).await;
    let (not_yet, behind_body) = overdue_for(behind).await;

    assert_eq!(
        arrived,
        vec!["rhythm:descale".to_string()],
        "the run whose day it already is finds the loop due: {ahead_body}",
    );
    assert!(
        not_yet.is_empty(),
        "…and the run still on an earlier day does not, from the same row: {behind_body}",
    );
    assert_eq!(
        ahead_body["overdue_as_of"],
        day_in("Pacific/Kiritimati").to_string(),
        "each answer says which day it was asked about, in its own frame",
    );
    assert_eq!(
        behind_body["overdue_as_of"],
        day_in("Etc/GMT+12").to_string(),
    );
}

#[tokio::test]
async fn a_rhythm_with_half_a_schedule_is_overdue_rather_than_invisible() {
    let (jojobot, served) = crate::harness::handler_staged();
    a_rhythm(&jojobot, "descale", "7", "2026-08-01").await;
    ensure(&jojobot, "thing:kettle").await;
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some("thing:kettle".into()),
            ..add_args("rhythm", "half-made", "Half Made")
        }))
        .await
        .expect("add ok");
    // A loop made before the schedule was checked at the making: no verb
    // writes this any more, so it is staged the way it arose.
    served.fields_past_the_guard("rhythm:half-made", &[("advances_from", "due_date")]);

    // A date before the whole loop is due: the only reason the half-made
    // one is here is that nothing can say when it falls due.
    let quiet = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("rhythm".into()),
            overdue: Some(OverdueArgs {
                as_of: Some("2026-08-02".into()),
            }),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        handles(&quiet),
        vec!["rhythm:half-made".to_string()],
        "the loop nobody finished is the one that surfaces: {quiet}",
    );
    assert_eq!(
        quiet["objects"][0]["fields"]["advances_from"], "due_date",
        "and it arrives with what it does hold, so the gap is readable: {quiet}",
    );
}

/// **An unknown handle is a miss at the wire too.** A read of a
/// nonexistent person answered with "reads fine, no facts" is the same
/// answer an empty page gives, so a caller can never repair a bad handle.
/// The miss comes back naming the handle and its near candidates, while an
/// empty-but-real entity reads fine.
#[tokio::test]
async fn recall_of_an_unknown_entity_is_a_miss_with_candidates() {
    let jojobot = handler();
    jojobot
        .add_entity(Parameters(add_args("person", "zenith", "Zenith")))
        .await
        .expect("add ok");

    let missed = blocked(
        &jojobot
            .recall(Parameters(recall_args("person:zenit")))
            .await
            .expect("a handle that names nothing is an answer, not a protocol failure"),
    );
    assert_eq!(missed["attempted"], "person:zenit");
    assert_eq!(
        missed["candidates"][0]["handle"], "person:zenith",
        "the near candidate surfaces: {missed}"
    );

    let body = recall_json(&jojobot, recall_args("person:zenith")).await;
    assert_eq!(
        body["objects"][0]["facts"]
            .as_array()
            .expect("a list")
            .len(),
        0
    );
}

/// **`recall` shows the edges too.** Search grew a neighborhood; a recall
/// that answered with the same rows stripped of their edges would make the
/// graph a thing you can only see by searching for it, and reading an
/// entity's own page is the commonest way anyone looks.
#[tokio::test]
async fn recall_returns_the_edge_a_fact_draws() {
    let jojobot = handler();
    jojobot
        .add_entity(Parameters(add_args("org", "contract-guild", "The Guild")))
        .await
        .expect("add_entity ok");
    capture_ok(
        &jojobot,
        CaptureArgs {
            shape: Some("membership".into()),
            object: Some("org:contract-guild".into()),
            ..capture_args("alpha", "joined in the spring")
        },
    )
    .await;

    let body = recall_json(&jojobot, recall_args("alpha")).await;
    let edged = body["objects"][0]["facts"]
        .as_array()
        .expect("recall returns a list")
        .iter()
        .find(|f| f["content"] == "joined in the spring")
        .unwrap_or_else(|| panic!("the captured fact must come back: {body}"));
    assert_eq!(edged["edge"]["type"], "membership", "got {edged}");
    assert_eq!(edged["edge"]["object"], "org:contract-guild");
}

/// **A walk along a shape answers to the word a caller wrote AND the word a
/// older read served.** A `connection` edge now reads back as `connection`;
/// the former `relatedTo` spelling still filters the same edge. Both literals
/// are pinned. Unknown words are refused with the writable vocabulary.
#[tokio::test]
async fn a_walk_takes_either_word_for_a_shape_and_refuses_a_third() {
    let jojobot = handler();
    for (slug, name) in [("milhouse", "Milhouse"), ("nelson", "Nelson")] {
        jojobot
            .add_entity(Parameters(add_args("person", slug, name)))
            .await
            .expect("add_entity ok");
    }
    capture_ok(
        &jojobot,
        CaptureArgs {
            shape: Some("connection".into()),
            object: Some("person:nelson".into()),
            ..capture_args("milhouse", "sat beside him at the assembly")
        },
    )
    .await;

    let read = recall_json(&jojobot, recall_args("milhouse")).await;
    assert_eq!(
        read["objects"][0]["facts"][0]["edge"]["type"], "connection",
        "reads serve the writable shape: {read}"
    );

    let walk = |shape: &'static str| RecallArgs {
        subject: Some("person:milhouse".into()),
        follow: Some(FollowArgs {
            shape: Some(shape.into()),
            direction: Some("out".into()),
            ..no_follow()
        }),
        ..of_nothing()
    };
    for word in ["connection", "relatedTo"] {
        let walked = recall_json(&jojobot, walk(word)).await;
        assert_eq!(
            walked["objects"][0]["connected"][0]["id"], "person:nelson",
            "following with {word} reaches the edge: {walked}"
        );
    }

    let refused = jojobot
        .recall(Parameters(walk("knows")))
        .await
        .expect_err("a word in neither vocabulary is refused");
    let message = refused.message.to_string();
    for named in ["connection", "membership", "attendance", "about"] {
        assert!(
            message.contains(named),
            "the refusal names {named}: {message}"
        );
    }
}

/// **Objects of a kind, with their pages** — through the wire, and with
/// nothing in the call naming what the page is for.
///
/// The negative it rests on is the same query without `prose`: the key is
/// then absent rather than empty, so a caller can tell a page nobody asked
/// for from a page with nothing on it.
#[tokio::test]
async fn a_kind_comes_back_with_each_objects_prose() {
    let jojobot = handler();
    jojobot
        .add_entity(Parameters(add_args("bot", "gamma", "Gamma")))
        .await
        .expect("add_entity ok");
    let charter = "Keeps the roster.\n\nHard line: never writes to the ledger.";
    jojobot
        .set_charter(Parameters(SetCharterArgs {
            request_id: None,
            bot: "gamma".into(),
            prose: charter.into(),
            sid: Some(crate::harness::TEST_SID.into()),
        }))
        .await
        .expect("set_charter ok");

    let asked = RecallArgs {
        kind: Some("bot".into()),
        prose: Some(true),
        facts: Some(false),
        ..of_nothing()
    };
    let body = recall_json(&jojobot, asked).await;
    let gamma = listed_object(&body, "bot:gamma");
    assert_eq!(
        gamma["prose"], charter,
        "the page comes back whole: {gamma}"
    );
    assert!(
        gamma.get("facts").is_none(),
        "facts were declined, so the key is absent: {gamma}"
    );

    let unasked = recall_json(
        &jojobot,
        RecallArgs {
            kind: Some("bot".into()),
            ..of_nothing()
        },
    )
    .await;
    assert!(
        unasked["objects"][0].get("prose").is_none(),
        "prose nobody asked for is absent rather than empty: {unasked}"
    );
}

/// 🚨 **The routed path fires, and it fires only for the one shape that
/// needed it.**
///
/// Both answers are correct whichever path served them — that is the
/// whole risk this pair exists to close: a case asserting only the
/// answer would pass identically whether the routing predicate has ever
/// fired once. `SpySearch::reached` is the observable that tells the two
/// apart, over the one port a routed query has to touch and a
/// kind-scoped one never does.
#[tokio::test]
async fn a_type_only_overdue_read_routes_through_search_and_a_kind_scoped_one_never_does() {
    // **The positive: no kind, no subject, a declared type and overdue —
    // exactly the shape `graph::walk` cannot answer without a full read.**
    let memory = shared_memory();
    let setup = handler_on(memory.clone(), Arc::new(SpySearch::default()));
    // The real build ships "runs-out" at every boot (seed.rs); a bare
    // test store starts with no declared types at all, so this declares
    // the same shape by hand.
    setup
        .declare_type(Parameters(DeclareTypeArgs {
            must: None,
            request_id: None,
            override_token: None,
            override_reason: None,
            name: "runs-out".into(),
            fields: vec![FieldArgs {
                key: attention::RUNS_OUT.into(),
                holds: Some("date".into()),
                folds: None,
                required: false,
                one_of: None,
            }],
            sid: Some(crate::harness::TEST_SID.into()),
        }))
        .await
        .expect("declare_type ok");
    ensure(&setup, "thing:battery").await;
    capture_ok(
        &setup,
        CaptureArgs {
            sets: Some(
                [(attention::RUNS_OUT.to_string(), "2026-01-01".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("thing:battery", "the spare battery")
        },
    )
    .await;
    let battery = captured(&memory, "thing:battery").await;
    let spy = Arc::new(SpySearch::answering(vec![Hit::Entity {
        entity: battery,
        doc_id: "doc-battery".into(),
        edges: vec![],
        answers: None,
    }]));
    let routed = handler_on(memory.clone(), spy.clone());
    let found = recall_json(
        &routed,
        RecallArgs {
            answers_type: Some("runs-out".into()),
            overdue: Some(OverdueArgs {
                as_of: Some("2026-06-01".into()),
            }),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        found["objects"][0]["id"], "thing:battery",
        "the routed read did not find what its own search port handed it: {found}",
    );
    assert!(
        spy.reached(),
        "a type-only, kind-less, subject-less query never asked the search port at all",
    );
    assert_eq!(
        spy.query().answers_type.as_ref().map(|t| t.name.as_str()),
        Some("runs-out"),
        "the search port was asked, but not for the type the call actually named",
    );

    // **The negative that exercises the SAME guard**: the type is still
    // named, but a kind is too — kind alone already makes `graph::walk`
    // cheap, so this must stay on the old path exactly as a bare kind
    // query does. This is what a "route everything with a type" break
    // catches that the rhythm case below cannot, because the rhythm case
    // never names a type at all. Same store as the positive half, so
    // "runs-out" is already a declared type here.
    let guarded = Arc::new(SpySearch::default());
    let kind_and_type = handler_on(memory, guarded.clone());
    let _ = recall_json(
        &kind_and_type,
        RecallArgs {
            kind: Some("thing".into()),
            answers_type: Some("runs-out".into()),
            overdue: Some(OverdueArgs {
                as_of: Some("2026-06-01".into()),
            }),
            ..of_nothing()
        },
    )
    .await;
    assert!(
        !guarded.reached(),
        "a query naming both a kind and a type reached the search port anyway",
    );

    // **The negative, same case: a kind-scoped overdue read — every
    // existing caller, rhythms included — must still never touch search
    // at all.** A predicate that routes everything would pass the
    // positive half above and this is the only thing that catches it.
    let rhythm_memory = shared_memory();
    let rhythm_setup = handler_on(rhythm_memory.clone(), Arc::new(SpySearch::default()));
    make_bot(&rhythm_setup, "otto").await;
    a_rhythm(&rhythm_setup, "descale", "7", "2026-01-01").await;
    let untouched = Arc::new(SpySearch::default());
    let kind_scoped = handler_on(rhythm_memory, untouched.clone());
    let overdue = recall_json(
        &kind_scoped,
        RecallArgs {
            kind: Some("rhythm".into()),
            overdue: Some(OverdueArgs {
                as_of: Some("2026-06-01".into()),
            }),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        handles(&overdue),
        vec!["rhythm:descale".to_string()],
        "the kind-scoped read itself broke: {overdue}",
    );
    assert!(
        !untouched.reached(),
        "a kind-scoped overdue query reached the search port, which is the OLD path's job \
             alone",
    );
}

/// 🚨 **The type-only search path has its own ceiling, and nothing on the
/// wire ever said so.** `CARRIER_CANDIDATES_LIMIT` bounds the routed
/// search itself; a store holding more things than that ceiling still
/// only ever gets the first slice, and the answer reads as complete
/// either way.
///
/// **Both directions, on the same shape of query, through the real
/// surface** — a flag that is never `false` is not measuring anything.
#[tokio::test]
async fn a_type_only_recall_says_when_it_hit_its_own_candidate_ceiling() {
    let memory = shared_memory();
    let setup = handler_on(memory.clone(), Arc::new(SpySearch::default()));
    setup
        .declare_type(Parameters(DeclareTypeArgs {
            must: None,
            request_id: None,
            override_token: None,
            override_reason: None,
            name: "runs-out".into(),
            fields: vec![FieldArgs {
                key: attention::RUNS_OUT.into(),
                holds: Some("date".into()),
                folds: None,
                required: false,
                one_of: None,
            }],
            sid: Some(crate::harness::TEST_SID.into()),
        }))
        .await
        .expect("declare_type ok");

    let one_hit = || Hit::Entity {
        entity: Entity {
            folded_names: Vec::new(),
            id: EntityId("thing:battery".into()),
            kind: EntityKind::THING,
            name: "the spare battery".into(),
            aliases: Vec::new(),
            source: "user-named".into(),
            crm: None,
            parent: None,
            boot: Boot::OnDemand,
            merged_into: None,
            badge: None,
            archived: None,
        },
        doc_id: "doc-battery".into(),
        edges: Vec::new(),
        answers: None,
    };

    let at_ceiling: Vec<Hit> = std::iter::repeat_with(one_hit)
        .take(CARRIER_CANDIDATES_LIMIT)
        .collect();
    let capped_reader = handler_on(memory.clone(), Arc::new(SpySearch::answering(at_ceiling)));
    let capped = recall_json(
        &capped_reader,
        RecallArgs {
            answers_type: Some("runs-out".into()),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        capped["candidates_capped"], true,
        "a search answer sitting exactly at the ceiling was not reported as capped: {capped}"
    );

    let under_ceiling: Vec<Hit> = std::iter::repeat_with(one_hit)
        .take(CARRIER_CANDIDATES_LIMIT - 1)
        .collect();
    let plain_reader = handler_on(memory, Arc::new(SpySearch::answering(under_ceiling)));
    let plain = recall_json(
        &plain_reader,
        RecallArgs {
            answers_type: Some("runs-out".into()),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        plain["candidates_capped"], false,
        "an answer one short of the ceiling was reported as capped anyway: {plain}"
    );
}

/// **What a mistyped key WANTED is what the declaration says, including a
/// narrowed set.**
///
/// A key narrowed to a named set holds text, because a closed vocabulary is
/// tokens — so a payload that reports the value type reports that text is
/// what the key wanted, in front of a caller looking at text. The values
/// are the whole of what the key wants, and there is one function that says
/// so.
///
/// Both halves, because either alone passes on a wrong build: the set is
/// named, and the bare value type is NOT what the answer says it wanted.
#[tokio::test]
async fn a_narrowed_key_reports_the_set_it_wanted() {
    // **A type-only, kind-less, subject-less `answers_type` query routes
    // through search** — see `type_clause` in search.rs. A setup handler
    // does the writing; the store it wrote into is what the real handler
    // reads, its search port told what that write produced.
    let memory = shared_memory();
    let setup = handler_on(memory.clone(), Arc::new(SpySearch::default()));
    ensure(&setup, "person:alpha").await;
    setup
        .declare_type(Parameters(DeclareTypeArgs {
            must: None,
            request_id: None,
            override_token: None,
            override_reason: None,
            name: "shift".into(),
            fields: vec![FieldArgs {
                key: "worked".into(),
                holds: None,
                folds: None,
                required: false,
                one_of: Some(vec!["early".into(), "late".into()]),
            }],
            sid: Some(crate::harness::TEST_SID.into()),
        }))
        .await
        .expect("declaring a type is accepted");
    capture_ok(
        &setup,
        CaptureArgs {
            sets: Some(
                [("worked".to_string(), "overnight".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("person:alpha", "took a shift nobody named")
        },
    )
    .await;
    let alpha = captured(&memory, "person:alpha").await;
    let jojobot = handler_on(
        memory,
        Arc::new(SpySearch::answering(vec![Hit::Entity {
            entity: alpha,
            doc_id: "doc-alpha".into(),
            edges: vec![],
            answers: None,
        }])),
    );

    let body = recall_json(
        &jojobot,
        RecallArgs {
            answers_type: Some("shift".into()),
            facts: Some(false),
            ..of_nothing()
        },
    )
    .await;
    let mistyped = &body["objects"][0]["answers"]["mistyped"][0];
    let declared = mistyped["declared"]
        .as_str()
        .unwrap_or_else(|| panic!("the key that holds something else is reported: {body}"));
    assert!(
        declared.contains("early") && declared.contains("late"),
        "the answer names the value type and not the set, so a caller reading it writes \
             another value the key does not hold: {body}",
    );
    assert_eq!(
        mistyped["value"], "overnight",
        "…and what is actually in the key: {body}",
    );
}

/// **A view shaped like the shipped `view:colleagues`** — `selects: bot`
/// and nothing else — declared the way an operator's own view is, against
/// [`handler`]'s bare store. That proves the one mechanism both paths
/// share (`asked_by_name` / `graph::asked_by_view` — rule 106) without
/// needing the real shipped data; `handler_shipped` plus
/// `the_shipped_colleagues_view_answers_with_the_small_list_by_default`
/// below is what proves the SHIPPED provision itself is this shape.
async fn declared_view(jojobot: &Jojobot, slug: &str, keys: &[(&str, &str)]) {
    let added = jojobot
        .add_entity(Parameters(add_args("view", slug, slug)))
        .await
        .expect("add_entity call ok");
    assert_ne!(
        json_of(&added)["status"],
        "blocked",
        "the fixture view {slug:?} was not created",
    );
    capture_ok(
        jojobot,
        CaptureArgs {
            sets: Some(
                keys.iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            ),
            ..capture_args(&format!("view:{slug}"), "declared for a test")
        },
    )
    .await;
}

/// **A key's value selects, and the walk nests** — the two halves this
/// verb grew, through the surface a caller uses.
#[tokio::test]
async fn a_value_selects_and_a_walk_nests() {
    let jojobot = handler();
    for (kind, slug, name) in [
        ("event", "birthday-party", "Birthday Party"),
        ("person", "ralph", "Ralph"),
    ] {
        jojobot
            .add_entity(Parameters(add_args(kind, slug, name)))
            .await
            .expect("add_entity ok");
    }
    capture_ok(
        &jojobot,
        CaptureArgs {
            shape: Some("attendance".into()),
            object: Some("event:birthday-party".into()),
            sets: Some(
                [("answer".to_string(), "yes".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("ralph", "coming to the party")
        },
    )
    .await;
    capture_ok(&jojobot, capture_args("ralph", "vegetarian")).await;

    let selected = recall_json(
        &jojobot,
        RecallArgs {
            fields: Some(vec![KeyFilterArgs {
                key: Some("answer".into()),
                value: Some("yes".into()),
                compare: None,
                // The record that answered is what this half is about,
                // so it asks the question that is about records.
                scope: Some("record".into()),
            }]),
            // The claim that answered is what this case is about, so
            // it asks for the records the fold is taken from.
            facts: Some(true),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(selected["objects"][0]["id"], "person:ralph", "{selected}");
    assert_eq!(
        selected["objects"][0]["facts"].as_array().map(Vec::len),
        Some(1),
        "the object carries the record that answered, not its whole page: {selected}"
    );

    let walked = recall_json(
        &jojobot,
        RecallArgs {
            subject: Some("event:birthday-party".into()),
            follow: Some(FollowArgs {
                shape: Some("attendance".into()),
                relation: None,
                direction: Some("in".into()),
                depth: None,
                keeping: None,
                fits_type: None,
            }),
            // The claim a reached object carries is what the walk half
            // asserts on, so this half asks for the records too.
            facts: Some(true),
            ..of_nothing()
        },
    )
    .await;
    let guest = &walked["objects"][0]["connected"][0];
    assert_eq!(guest["id"], "person:ralph", "{walked}");
    assert_eq!(guest["via"]["direction"], "in", "{walked}");
    assert!(
        guest["facts"]
            .as_array()
            .expect("the guest's own facts")
            .iter()
            .any(|f| f["content"] == "vegetarian"),
        "a reached object arrives carrying its own page: {walked}"
    );
}

/// **`keys` narrows the fields of every object in the answer, walked ones
/// included, and an object that held more says which it left out.**
///
/// The three halves are one case so each reads against the others: the asked-for
/// key is there, the others are not and are named, and an object with nothing
/// else to leave out carries no note.
#[tokio::test]
async fn keys_narrow_every_objects_fields_and_the_answer_names_what_it_left_out() {
    let jojobot = handler();
    for (kind, slug, name) in [
        ("event", "birthday-party", "Birthday Party"),
        ("person", "ned-flanders", "Ned Flanders"),
    ] {
        jojobot
            .add_entity(Parameters(add_args(kind, slug, name)))
            .await
            .expect("add_entity ok");
    }
    capture_ok(
        &jojobot,
        CaptureArgs {
            shape: Some("attendance".into()),
            object: Some("event:birthday-party".into()),
            sets: Some(
                [("nick", "pat"), ("mood", "calm"), ("shoe", "nine")]
                    .into_iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect(),
            ),
            ..capture_args("ned-flanders", "coming to the party")
        },
    )
    .await;

    let walked = recall_json(
        &jojobot,
        RecallArgs {
            subject: Some("event:birthday-party".into()),
            follow: Some(FollowArgs {
                shape: Some("attendance".into()),
                relation: None,
                direction: Some("in".into()),
                depth: None,
                keeping: None,
                fits_type: None,
            }),
            keys: Some(vec!["nick".into(), "absent".into()]),
            ..of_nothing()
        },
    )
    .await;
    let guest = &walked["objects"][0]["connected"][0];
    assert_eq!(guest["id"], "person:ned-flanders", "{walked}");
    // The asked-for key is there, and only it: the walked object is narrowed
    // exactly as the root is.
    assert_eq!(guest["fields"]["nick"], "pat", "{walked}");
    assert!(guest["fields"].get("mood").is_none(), "{walked}");
    assert!(guest["fields"].get("shoe").is_none(), "{walked}");
    assert!(guest["fields"].get("absent").is_none(), "{walked}");
    // What it left out is said once, for the answer, and the way to read it is the
    // argument; no object carries a note of its own.
    assert!(guest.get("fields_left_out").is_none(), "{walked}");
    let left_out = walked["narrowed"]["fields"]
        .as_str()
        .unwrap_or_else(|| panic!("the answer names what it left out: {walked}"));
    assert!(left_out.contains("keys"), "{left_out}");
    assert_eq!(walked["narrowed"]["keys"][0], "nick", "{walked}");
    assert_eq!(
        walked["narrowed"]["left_out_keys"],
        serde_json::json!(["mood", "shoe"]),
        "the walked object's other keys are named once: {walked}"
    );
    // The root held no other key, so there is nothing to say about it.
    assert!(
        walked["objects"][0].get("fields_left_out").is_none(),
        "{walked}"
    );

    // And the same call without `keys` returns every key and no note.
    let whole = recall_json(
        &jojobot,
        RecallArgs {
            subject: Some("person:ned-flanders".into()),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(whole["objects"][0]["fields"]["mood"], "calm", "{whole}");
    assert!(
        whole["objects"][0].get("fields_left_out").is_none(),
        "{whole}"
    );
    assert!(whole.get("narrowed").is_none(), "{whole}");
}

/// **A wide inbound fan-in is capped, and the cap says what it left out.**
///
/// The paired positive is the case just above this one
/// (`a_value_selects_and_a_walk_nests`): an ordinary, small `connected`
/// carries no elision note at all. This is the negative — a fan-in wide
/// enough to overflow the budget — so the two together prove the note
/// appears exactly when something was actually left out, never as noise
/// on an ordinary answer.
#[tokio::test]
async fn a_wide_inbound_fan_in_is_capped_and_names_what_it_left_out() {
    let jojobot = handler();
    ensure(&jojobot, "place:leftorium").await;
    // Every one of these is already on the fixture roster for other
    // tests; reusing them costs nothing new there and is plenty to
    // overflow a 20,000-character budget at a couple of hundred
    // characters per bare connected object. Long and mutually distant —
    // the write guard's near-slug screen (edit distance <= 2) would
    // otherwise block a set this size before the walk is ever reached.
    let admirers = [
        "contract-chainless",
        "contract-citation-editpath",
        "contract-claim-histories",
        "contract-corrected",
        "contract-current-handle-now",
        "contract-derived",
        "contract-fields",
        "contract-graph-fold",
        "contract-orient",
        "contract-revision-count",
        "contract-stands-for-basic",
        "contract-stands-for-decoy",
        "contract-archived-link-moved-on",
        "contract-addressable",
        "contract-alias-borrower",
        "contract-pumpback",
        "contract-summertime",
        "contract-appended",
        "contract-away-talker",
        "contract-backing",
        "contract-backslash",
        "contract-brimful",
        "contract-cleared",
        "contract-clear-marker",
        "contract-clocks",
        "contract-confirmed-guess",
        "contract-conn-one",
        "contract-counted",
        "contract-crate-partial",
        "contract-crate-whole",
        "contract-crosslink",
        "contract-demotable",
        "contract-duet",
        "contract-edged",
        "contract-edge-guarded",
        "contract-editable",
        "contract-evented",
        "contract-field-edit",
        "contract-folded-kept",
        "contract-fold-rename-before",
        "contract-gene",
        "contract-filed",
        "contract-graph-coming",
        "contract-hedged-word",
        "contract-inked",
        "contract-hijack-subject",
        "contract-injector",
        "contract-late-edge",
        "contract-lineage",
        "contract-listed-pointer-alpha",
        "contract-many-labelled",
        "contract-mention-author",
        "contract-parent-child",
        "contract-rename-author",
        "contract-retype-parent",
        "contract-stale-edit-was",
        "contract-mention-bookkeeper",
        "contract-mention-broken",
        "contract-milhouse",
        "contract-miskinded",
        "contract-missing-row",
        "contract-multi",
        "contract-nearslug",
        "contract-never-captured",
        "contract-nickname-only",
    ];
    for admirer in admirers {
        capture_ok(
            &jojobot,
            CaptureArgs {
                shape: Some("about".into()),
                object: Some("place:leftorium".into()),
                ..capture_args(admirer, "keeps talking about the store")
            },
        )
        .await;
    }

    let walked = recall_json(
        &jojobot,
        RecallArgs {
            subject: Some("place:leftorium".into()),
            follow: Some(FollowArgs {
                shape: Some("about".into()),
                relation: None,
                direction: Some("in".into()),
                depth: None,
                keeping: None,
                fits_type: None,
            }),
            ..of_nothing()
        },
    )
    .await;
    let root = &walked["objects"][0];
    let connected = root["connected"]
        .as_array()
        .expect("a capped connected list is still a list");
    assert!(
        connected.len() < admirers.len(),
        "the fan-in overflowed the budget, so fewer than all {} admirers came back: {walked}",
        admirers.len()
    );
    let left_out = root["connected_left_out"]
        .as_str()
        .expect("a capped answer names what it dropped");
    let left_out_count: usize = left_out
        .split_whitespace()
        .next()
        .and_then(|n| n.parse().ok())
        .expect("the note leads with the count");
    assert_eq!(
        connected.len() + left_out_count,
        admirers.len(),
        "kept plus left out accounts for every admirer, none silently vanished: {walked}"
    );
    assert!(
        left_out.contains("recall"),
        "the note names the way back to the rest: {left_out}"
    );
}

/// **A `record`-scoped filter narrows what comes back and says so.**
///
/// The unscoped question is the positive half: everything on the page
/// comes back, so the paired negative — the scoped answer naming what it
/// left out — is not passing over an empty set. `facts_held` is fixed
/// against the unscoped read, so a build that let a `record` filter
/// shrink it back down would fail the second assertion even though the
/// first still passes.
#[tokio::test]
async fn a_record_scoped_filter_says_what_it_left_out() {
    let jojobot = handler();
    ensure(&jojobot, "ralph").await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [("answer".to_string(), "yes".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("ralph", "coming to the party")
        },
    )
    .await;
    capture_ok(&jojobot, capture_args("ralph", "vegetarian")).await;

    let unscoped = recall_json(
        &jojobot,
        RecallArgs {
            subject: Some("person:ralph".into()),
            facts: Some(true),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        unscoped["objects"][0]["facts"].as_array().map(Vec::len),
        Some(2),
        "the unscoped question returns the full page: {unscoped}"
    );
    assert!(
        unscoped["objects"][0].get("scoped_out").is_none(),
        "nothing was left out, so there is nothing to name: {unscoped}"
    );

    let scoped = recall_json(
        &jojobot,
        RecallArgs {
            subject: Some("person:ralph".into()),
            fields: Some(vec![KeyFilterArgs {
                key: Some("answer".into()),
                value: Some("yes".into()),
                compare: None,
                scope: Some("record".into()),
            }]),
            facts: Some(true),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        scoped["objects"][0]["facts"].as_array().map(Vec::len),
        Some(1),
        "the scoped question narrows what comes back: {scoped}"
    );
    assert_eq!(
        scoped["objects"][0]["scoped_out"],
        "1 more records exist on this thing and do not answer the record filter — ask \
             again with a broader one, or none, to read them",
        "the note names what the scope left out: {scoped}"
    );
}

/// 🚨 **A key a claim holds as its own field is held by no thing, and an empty
/// answer to a filter on the thing says so.** A filter asks what the THING holds
/// by default. A key sent under `fields` stays on the claim, so the thing never
/// held it and the filter finds nothing; the model read that as the data being
/// absent. The empty answer names the other scope.
///
/// **Paired both ways.** The record scope finds the claim and carries no note,
/// and a thing-scope filter that selects something carries none either, so the
/// note is told only to the answer that needs it.
#[tokio::test]
async fn an_empty_thing_scoped_key_filter_says_a_claims_own_field_needs_record_scope() {
    let jojobot = handler_indexed();
    ensure(&jojobot, "ralph").await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            fields: Some(
                [("mood".to_string(), "happy".to_string())]
                    .into_iter()
                    .collect(),
            ),
            sets: Some(
                [("hat".to_string(), "red".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("ralph", "at the party")
        },
    )
    .await;
    let filter = |key: &str, value: &str, scope: Option<&str>| RecallArgs {
        kind: Some("person".into()),
        fields: Some(vec![KeyFilterArgs {
            key: Some(key.into()),
            value: Some(value.into()),
            compare: None,
            scope: scope.map(str::to_string),
        }]),
        ..of_nothing()
    };

    let asked = recall_json(&jojobot, filter("mood", "happy", None)).await;
    assert_eq!(asked["count"], 0, "{asked}");
    let note = asked["scope_note"]
        .as_str()
        .unwrap_or_else(|| panic!("{asked}"));
    assert!(
        note.contains("scope: record") && note.contains("`fields`"),
        "{note}"
    );

    // The record scope finds the claim and has nothing to add.
    let found = recall_json(&jojobot, filter("mood", "happy", Some("record"))).await;
    assert_eq!(found["count"], 1, "{found}");
    assert!(found.get("scope_note").is_none(), "{found}");
    // A thing-scope filter that selects something has nothing to add either.
    let held = recall_json(&jojobot, filter("hat", "red", None)).await;
    assert_eq!(held["count"], 1, "{held}");
    assert!(held.get("scope_note").is_none(), "{held}");
    // …and an empty record-scope answer is not told to use the scope it used.
    let none = recall_json(&jojobot, filter("mood", "sad", Some("record"))).await;
    assert_eq!(none["count"], 0, "{none}");
    assert!(none.get("scope_note").is_none(), "{none}");
}

/// **A query that narrows nothing is refused**, with a way forward rather
/// than a protocol failure — and the same call with one filter is served,
/// so the refusal is about the argument and not about the verb.
#[tokio::test]
async fn a_query_that_narrows_nothing_is_blocked() {
    let jojobot = handler();
    let refused = blocked(
        &jojobot
            .recall(Parameters(of_nothing()))
            .await
            .expect("a malformed query is an answer, not a protocol failure"),
    );
    assert_eq!(refused["wrote"], false, "{refused}");

    jojobot
        .recall(Parameters(RecallArgs {
            kind: Some("person".into()),
            ..of_nothing()
        }))
        .await
        .expect("one filter is enough");
}

/// **A type query reaches a thing nobody labelled.**
///
/// A thing answers a type by the keys its records carry, and they carried
/// them whether or not their writer also named a class. While a key could
/// only be written beside a label, the set a type query ran over was the
/// set that opted in, so a type reported the writers who knew about it
/// rather than the things that answer it.
#[tokio::test]
async fn a_type_query_reaches_a_record_written_with_no_label() {
    // Same shape as `a_narrowed_key_reports_the_set_it_wanted`: a
    // type-only query with no kind and no subject routes through search,
    // so the setup writes and the search port that answers for them are
    // built apart, over one shared store.
    let memory = shared_memory();
    let setup = handler_on(memory.clone(), Arc::new(SpySearch::default()));
    ensure(&setup, "alpha").await;
    setup
        .declare_type(Parameters(DeclareTypeArgs {
            must: None,
            request_id: None,
            override_token: None,
            override_reason: None,
            name: "service".into(),
            fields: vec![FieldArgs {
                key: "odometer".into(),
                holds: Some("number".into()),
                folds: None,
                required: false,
                one_of: None,
            }],
            sid: Some(crate::harness::TEST_SID.into()),
        }))
        .await
        .expect("declare_type ok");
    capture_ok(
        &setup,
        CaptureArgs {
            sets: Some([("odometer".to_string(), "18000".to_string())].into()),
            ..capture_args("person:alpha", "the chain was replaced")
        },
    )
    .await;
    let alpha = captured(&memory, "person:alpha").await;
    let jojobot = handler_on(
        memory,
        Arc::new(SpySearch::answering(vec![Hit::Entity {
            entity: alpha,
            doc_id: "doc-alpha".into(),
            edges: vec![],
            answers: None,
        }])),
    );

    let found = recall_json(
        &jojobot,
        RecallArgs {
            answers_type: Some("service".into()),
            facts: Some(true),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        found["objects"][0]["id"], "person:alpha",
        "the record answers the type by its key: {found}"
    );
    assert_eq!(
        found["objects"][0]["facts"][0]["content"], "the chain was replaced",
        "{found}"
    );
}

/// **A declared reference key is walkable through the wire**, both ways,
/// and the ordering a declaration licenses narrows what the walk reaches.
///
/// The whole slice through the surface a caller holds: nothing here calls
/// the resolver, so it fails on a build where the arguments never reach it.
#[tokio::test]
async fn a_relation_is_walkable_and_a_walk_can_filter_what_it_reaches() {
    let jojobot = handler();
    for (kind, slug, name) in [
        ("person", "bart", "Bart"),
        ("pet", "santas-little-helper", "Santa's Little Helper"),
        ("pet", "snowball", "Snowball"),
    ] {
        jojobot
            .add_entity(Parameters(add_args(kind, slug, name)))
            .await
            .expect("add_entity ok");
    }
    jojobot
        .declare_type(Parameters(DeclareTypeArgs {
            must: None,
            request_id: None,
            override_token: None,
            override_reason: None,
            name: "creature".into(),
            fields: vec![
                FieldArgs {
                    key: "born".into(),
                    holds: Some("date".into()),
                    folds: None,
                    required: false,
                    one_of: None,
                },
                FieldArgs {
                    key: "owner".into(),
                    holds: Some("reference".into()),
                    folds: None,
                    required: false,
                    one_of: None,
                },
            ],
            sid: Some(crate::harness::TEST_SID.into()),
        }))
        .await
        .expect("declare_type ok");
    for (slug, born) in [
        ("santas-little-helper", "2019-04-15"),
        ("snowball", "2024-11-02"),
    ] {
        capture_ok(
            &jojobot,
            CaptureArgs {
                sets: Some(
                    [
                        ("born".to_string(), born.to_string()),
                        ("owner".to_string(), "person:bart".to_string()),
                    ]
                    .into_iter()
                    .collect(),
                ),
                ..capture_args(&format!("pet:{slug}"), "one of the pets")
            },
        )
        .await;
    }

    let has_many = recall_json(
        &jojobot,
        RecallArgs {
            subject: Some("person:bart".into()),
            facts: Some(false),
            follow: Some(FollowArgs {
                relation: Some("owner".into()),
                direction: Some("in".into()),
                ..no_follow()
            }),
            ..of_nothing()
        },
    )
    .await;
    let reached: Vec<&str> = has_many["objects"][0]["connected"]
        .as_array()
        .expect("the pets hang off the owner")
        .iter()
        .filter_map(|o| o["id"].as_str())
        .collect();
    assert_eq!(
        reached,
        vec!["pet:santas-little-helper", "pet:snowball"],
        "the reverse of a declared reference key is the has-many: {has_many}"
    );
    assert_eq!(
        has_many["objects"][0]["connected"][0]["via"]["relation"], "owner",
        "and a reached object says which relation carried it: {has_many}"
    );

    let older = recall_json(
        &jojobot,
        RecallArgs {
            subject: Some("person:bart".into()),
            facts: Some(false),
            follow: Some(FollowArgs {
                relation: Some("owner".into()),
                direction: Some("in".into()),
                keeping: Some(Keeping::Filters(vec![KeyFilterArgs {
                    key: Some("born".into()),
                    value: Some("2020-01-01".into()),
                    compare: Some("before".into()),
                    scope: None,
                }])),
                ..no_follow()
            }),
            ..of_nothing()
        },
    )
    .await;
    let kept: Vec<&str> = older["objects"][0]["connected"]
        .as_array()
        .unwrap_or_else(|| panic!("a filtered walk still answers with a list: {older}"))
        .iter()
        .filter_map(|o| o["id"].as_str())
        .collect();
    assert_eq!(
        kept,
        vec!["pet:santas-little-helper"],
        "the ordering the declaration licenses narrows what the walk reaches: {older}"
    );
}

/// **An ordering no declaration licenses is refused**, and so is a name no
/// declaration backs, and so is a call naming both link vocabularies at
/// once. Each comes back blocked with a way forward, rather than as an
/// answer to a question nobody asked.
#[tokio::test]
async fn an_unlicensed_ordering_and_an_unbacked_relation_are_blocked() {
    let jojobot = handler();
    jojobot
        .add_entity(Parameters(add_args("person", "bart", "Bart")))
        .await
        .expect("add_entity ok");

    let unlicensed = blocked(
        &jojobot
            .recall(Parameters(RecallArgs {
                fields: Some(vec![KeyFilterArgs {
                    key: Some("born".into()),
                    value: Some("2020-01-01".into()),
                    compare: Some("before".into()),
                    scope: None,
                }]),
                ..of_nothing()
            }))
            .await
            .expect("an unlicensed ordering is an answer, not a protocol failure"),
    );
    assert_eq!(unlicensed["wrote"], false, "{unlicensed}");

    // A name no declaration backs. `pet.owner` was a relation name once
    // and is not one now, so this is also the case that pins the rename.
    let unbacked = blocked(
        &jojobot
            .recall(Parameters(RecallArgs {
                subject: Some("person:bart".into()),
                follow: Some(FollowArgs {
                    relation: Some("pet.owner".into()),
                    ..no_follow()
                }),
                ..of_nothing()
            }))
            .await
            .expect("a name no declaration backs is an answer, not a protocol failure"),
    );
    assert_eq!(unbacked["wrote"], false, "{unbacked}");

    // **Both vocabularies at once, under ONE word.** A key may be spelled
    // like an edge shape, so the refusal has to be legible when the two
    // names are identical rather than merely adjacent.
    let both = blocked(
        &jojobot
            .recall(Parameters(RecallArgs {
                subject: Some("person:bart".into()),
                follow: Some(FollowArgs {
                    shape: Some("location".into()),
                    relation: Some("location".into()),
                    ..no_follow()
                }),
                ..of_nothing()
            }))
            .await
            .expect("naming both vocabularies is an answer, not a protocol failure"),
    );
    assert_eq!(both["wrote"], false, "{both}");
    let why = both.to_string();
    assert!(
        why.contains("shape") && why.contains("relation"),
        "the refusal says which vocabulary is which, or one word names two things: {both}"
    );

    // The positive the refusals rest on: the same shape of call, naming one
    // vocabulary, is served.
    jojobot
        .recall(Parameters(RecallArgs {
            subject: Some("person:bart".into()),
            follow: Some(FollowArgs {
                shape: Some("connection".into()),
                direction: Some("in".into()),
                ..no_follow()
            }),
            ..of_nothing()
        }))
        .await
        .expect("an edge shape takes a direction");
}

/// A `follow` naming nothing — the base the walk cases vary.
/// 🚨 **A value found without naming the key it is under, through the
/// surface a caller holds — and prose that does not match.**
///
/// Selecting by a named key was expressible and reporting one key's values
/// was expressible. **Neither asked whether a string is a value at all**,
/// which is what *did somebody record this so it can be asked for later*
/// reduces to.
///
/// **The prose half is what keeps it from being the breadth verb.** A
/// string written into a claim's sentence is not something a later question
/// can be asked of, and an answer that matched it would be `search` under
/// another name.
#[tokio::test]
async fn a_value_is_found_without_naming_its_key_and_prose_is_not() {
    let jojobot = handler();
    let sid = writing_as(&jojobot);
    ensure(&jojobot, "person:beta").await;
    let day = "2026-08-11";
    capture_ok(
        &jojobot,
        CaptureArgs {
            sid: Some(sid.clone()),
            sets: Some(
                [("serviced_on".to_string(), day.to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("person:alpha", "the service happened")
        },
    )
    .await;
    capture_ok(
        &jojobot,
        CaptureArgs {
            sid: Some(sid.clone()),
            ..capture_args("person:beta", "the service happened on 2026-08-11")
        },
    )
    .await;

    let holding = |value: &str| {
        let value = value.to_string();
        let sid = sid.clone();
        async {
            recall_json(
                &jojobot,
                RecallArgs {
                    fields: Some(vec![KeyFilterArgs {
                        key: None,
                        value: Some(value),
                        compare: None,
                        scope: None,
                    }]),
                    sid: Some(sid),
                    ..of_nothing()
                },
            )
            .await
        }
    };

    let found = holding(day).await;
    assert!(
        found.to_string().contains("person:alpha"),
        "a value stored under a key was not found by asking for the value: {found}",
    );
    assert!(
        !found.to_string().contains("person:beta"),
        "the same string in a claim's prose matched, so this is the breadth verb rather than \
             a question about what is held: {found}",
    );
    assert_eq!(
        holding("2011-01-01").await["count"],
        0,
        "a string nothing holds came back with objects",
    );

    // ⛔️ **A filter that asks nothing is refused rather than answered.**
    // It selects everything or nothing depending which way the predicate
    // falls, and neither is what anybody asked for.
    let empty = blocked(
        &jojobot
            .recall(Parameters(RecallArgs {
                fields: Some(vec![KeyFilterArgs {
                    key: None,
                    value: None,
                    compare: None,
                    scope: None,
                }]),
                sid: Some(sid),
                ..of_nothing()
            }))
            .await
            .expect("a filter asking nothing is an answer, not a protocol failure"),
    );
    assert_eq!(empty["wrote"], false, "{empty}");
}

/// 🚨 **A query naming a displaced type does not match silently against
/// the wrong shape.** Before this, `answers_type` resolved straight to
/// the type the software ships now — the same silence `declare_type`'s
/// own refusal used to carry, on the one path that never reaches a
/// refusal at all: a caller who queries by name never tries to
/// redeclare it.
///
/// **Once per answer, not per object.** The note is a property of the
/// NAME the call resolved, not of how many things it matched —
/// asserted here with the search port answering nothing at all, so the
/// note cannot be riding on a hit.
#[tokio::test]
async fn a_query_naming_a_displaced_type_names_it_once_in_the_answer() {
    use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};

    let memory = shared_memory();
    let jojobot = handler_on(memory.clone(), Arc::new(SpySearch::default()));
    memory
        .writes
        .declare_type(
            DeclaredType::new(
                "roster",
                vec![Field::new("shift_lead", ValueType::Reference)],
            ),
            None,
        )
        .await
        .expect("the caller's own declaration lands");
    memory
        .writes
        .declare_type(
            DeclaredType::shipped("roster", vec![Field::new("starts", ValueType::Date)]),
            None,
        )
        .await
        .expect("the software's own write replaces a caller's");

    let found = recall_json(
        &jojobot,
        RecallArgs {
            answers_type: Some("roster".into()),
            ..of_nothing()
        },
    )
    .await;
    let notes = found["type_displaced"]
        .as_array()
        .unwrap_or_else(|| panic!("names what the query's own type displaced: {found}"));
    assert_eq!(notes.len(), 1, "once per answer, not per object: {found}");
    assert!(
        notes[0].as_str().unwrap_or_default().contains("shift_lead"),
        "names the caller's own key: {found}"
    );
}

/// **The positive above rests on this**: a type never displaced names
/// nothing. Without it, an answer that always carried something under
/// `type_displaced` would pass the case above for the wrong reason.
#[tokio::test]
async fn a_query_naming_a_type_never_displaced_names_nothing() {
    use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};

    let memory = shared_memory();
    let jojobot = handler_on(memory.clone(), Arc::new(SpySearch::default()));
    memory
        .writes
        .declare_type(
            DeclaredType::shipped(
                "always-shipped-recall",
                vec![Field::new("starts", ValueType::Date)],
            ),
            None,
        )
        .await
        .expect("the software declares its own types");

    let found = recall_json(
        &jojobot,
        RecallArgs {
            answers_type: Some("always-shipped-recall".into()),
            ..of_nothing()
        },
    )
    .await;
    assert!(
        found.get("type_displaced").is_none(),
        "nothing was ever a caller's under this name, so nothing is named: {found}"
    );
}

/// 🚨 **An archived loop drops out of the owed read, and the read counts it.**
///
/// `archive_entity`'s description says so, so this holds it. Two loops fall
/// due on the day asked about; one is archived through the verb a caller
/// uses. The other stays in the answer, so an answer that lost everything
/// cannot pass, and the one that left is counted rather than silently gone.
#[tokio::test]
async fn an_archived_loop_drops_out_of_the_owed_read_and_is_counted() {
    let jojobot = handler();
    let sid = writing_as(&jojobot);
    a_rhythm(&jojobot, "descale", "7", "2026-08-01").await;
    a_rhythm(&jojobot, "polish", "7", "2026-08-01").await;
    async fn owed(jojobot: &Jojobot) -> serde_json::Value {
        recall_json(
            jojobot,
            RecallArgs {
                kind: Some("rhythm".into()),
                overdue: Some(OverdueArgs {
                    as_of: Some("2026-08-20".into()),
                }),
                ..of_nothing()
            },
        )
        .await
    }

    let before = owed(&jojobot).await;
    assert_eq!(
        handles(&before).len(),
        2,
        "both loops fell due before the day asked about: {before}",
    );

    jojobot
        .archive_entity(Parameters(ArchiveEntityArgs {
            request_id: None,
            handle: "rhythm:polish".into(),
            reason: "no longer kept".into(),
            restore: None,
            sid: Some(sid),
        }))
        .await
        .expect("archive_entity ok");

    let after = owed(&jojobot).await;
    assert_eq!(
        handles(&after),
        vec!["rhythm:descale".to_string()],
        "the archived loop is still owed, or the live one went with it: {after}",
    );
    assert_eq!(
        after["archived_excluded"], 1,
        "the archived loop left the answer without being counted: {after}",
    );
}

/// 🚨 **A merge carries the duplicate's names to the survivor and leaves both
/// pages where they are, and the receipt says so.**
///
/// The survivor answers to the duplicate's alias and display name beside its own.
/// That a search finds the survivor by those names is held by the search
/// contract, which runs over the real index; the handler this case uses has a
/// stand-in for search.
#[tokio::test]
async fn a_merge_names_the_duplicates_names_and_leaves_both_pages() {
    use crate::memory::merge_entities::MergeArgs;
    let jojobot = handler();
    let sid = writing_as(&jojobot);
    for (handle, name, alias) in [
        ("moes-tavern", "Moes Tavern", "The Tavern"),
        ("ocean-avenue", "Evergreen Bar", "The Bar"),
    ] {
        jojobot
            .add_entity(Parameters(AddEntityArgs {
                aliases: Some(vec![alias.into()]),
                sid: Some(sid.clone()),
                ..add_args("place", handle, name)
            }))
            .await
            .expect("add ok");
    }
    for (handle, prose) in [
        ("place:moes-tavern", "The survivor's own page."),
        ("place:ocean-avenue", "The duplicate's page."),
    ] {
        jojobot
            .writes
            .set_prose(&EntityId(handle.into()), prose, None)
            .await
            .expect("set_prose ok");
    }
    let receipt = json_of(
        &jojobot
            .merge_entities(Parameters(MergeArgs {
                request_id: None,
                duplicate: "place:ocean-avenue".into(),
                survivor: "place:moes-tavern".into(),
                reason: None,
                recorded_at: None,
                sid: Some(sid),
            }))
            .await
            .expect("merge ok"),
    );
    assert!(
        receipt["prose_stayed"]
            .as_str()
            .is_some_and(|said| said.contains("place:ocean-avenue")),
        "the receipt does not say where the duplicate's page stays: {receipt}",
    );
    // **The receipt says what a recall of the folded handle returns**, and the
    // recall returns exactly that: a status naming the survivor, with no page
    // of its own. The survivor's handle is the positive the absence of
    // "forwards" rests on.
    let said = receipt["prose_stayed"].as_str().expect("prose_stayed");
    assert!(
        said.contains("merged_into") && said.contains("place:moes-tavern"),
        "the receipt does not say the folded handle names its survivor: {receipt}",
    );
    assert!(
        !said.contains("forwards"),
        "the receipt still says the folded handle forwards: {receipt}",
    );
    let husk = recall_json(
        &jojobot,
        RecallArgs {
            subject: Some("place:ocean-avenue".into()),
            prose: Some(true),
            ..of_nothing()
        },
    )
    .await["objects"][0]
        .clone();
    assert_eq!(husk["status"], "merged", "{husk}");
    assert_eq!(husk["merged_into"], "place:moes-tavern", "{husk}");
    assert!(
        husk.get("prose").is_none(),
        "the folded handle serves prose: {husk}"
    );

    let survivor = recall_json(
        &jojobot,
        RecallArgs {
            subject: Some("place:moes-tavern".into()),
            prose: Some(true),
            ..of_nothing()
        },
    )
    .await["objects"][0]
        .clone();
    // **The folded names are named, not moved**: the survivor's aliases are the
    // one it was given, and its read lists what was folded in beside them.
    assert_eq!(
        survivor["alternateName"],
        serde_json::json!(["The Tavern"]),
        "a name was moved into the survivor's aliases: {survivor}"
    );
    let folded = survivor["foldedNames"].to_string();
    for wanted in ["The Bar", "Evergreen Bar"] {
        assert!(
            folded.contains(wanted),
            "the survivor's read does not name {wanted} as folded in: {survivor}"
        );
    }
    assert_eq!(
        survivor["prose"], "The survivor's own page.",
        "the survivor's page changed: {survivor}",
    );
}

/// 🚨 **Moving a value to another key is one call.**
///
/// `update_fact`'s description says to send the new key in `sets` and
/// `clear_fields` with the old one together. The key the value left is gone
/// from what the thing holds, and the key it arrived on holds it: both halves
/// in one read, so a call that did only one of them cannot pass.
#[tokio::test]
async fn one_update_moves_a_value_from_one_key_to_another() {
    let jojobot = handler();
    ensure(&jojobot, "thing:floor-pump").await;
    let wrote = capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [("needed_on".to_string(), "2026-11-03".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("thing:floor-pump", "on loan")
        },
    )
    .await;
    let address = wrote["address"].as_str().expect("an address").to_string();

    jojobot
        .update_fact(Parameters(UpdateFactArgs {
            sets: Some(
                [("runs_out".to_string(), "2026-11-03".to_string())]
                    .into_iter()
                    .collect(),
            ),
            clear_fields: Some(vec!["needed_on".into()]),
            ..update_args(&address)
        }))
        .await
        .expect("update ok");

    let held = recall_json(
        &jojobot,
        RecallArgs {
            subject: Some("thing:floor-pump".into()),
            ..of_nothing()
        },
    )
    .await["objects"][0]["fields"]
        .clone();
    assert_eq!(
        held["runs_out"], "2026-11-03",
        "the new key lacks the value: {held}"
    );
    assert!(
        held.get("needed_on").is_none(),
        "the old key still holds the value: {held}",
    );
}

/// **What a recall returned is what the session was shown.** A creation beside
/// a place the recall returned carries the question naming it.
#[tokio::test]
async fn a_thing_a_recall_returned_is_a_thing_a_later_creation_is_asked_about() {
    let jojobot = handler();
    let sid = writing_as(&jojobot);
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            sid: Some(sid.clone()),
            ..add_args("place", "wonder-wharf", "Wonder Wharf")
        }))
        .await
        .expect("add ok");
    jojobot
        .recall(Parameters(RecallArgs {
            kind: Some("place".into()),
            sid: Some(sid.clone()),
            ..of_nothing()
        }))
        .await
        .expect("recall ok");
    let asked = json_of(
        &jojobot
            .add_entity(Parameters(AddEntityArgs {
                sid: Some(sid),
                ..add_args("place", "wonder-road", "Wharf Road")
            }))
            .await
            .expect("add ok"),
    );
    assert!(
        asked.to_string().contains("place:wonder-wharf"),
        "a thing the recall returned was not asked about: {asked}",
    );
}

/// 🚨 **A selection that comes back empty names what it looked through.** An
/// empty answer from a filter and an empty answer from an empty store look
/// the same to a caller, and a caller acts on "nothing among these" as if it
/// were "nothing". The line names the kind and the KEY the call filtered on,
/// how many entities of that kind it looked at, says archived entities were
/// left out, and names the way to widen. **It does not echo the VALUE the
/// caller sent**: the caller knows what it asked for, and the line is the
/// population, not the question.
///
/// The positive is the same call once a matching record exists: it returns
/// the record and carries no line.
#[tokio::test]
async fn an_empty_selection_names_the_population_it_looked_through() {
    let jojobot = crate::harness::handler_indexed();
    ensure(&jojobot, "thing:jukebox").await;
    jojobot
        .writes
        .archive_entity(&EntityId("thing:jukebox".into()), "a mistaken write", None)
        .await
        .expect("archive_entity ok");
    // Three live things, none holding the key: the population looked at.
    for live in ["thing:teapot", "thing:the-couch", "thing:the-fern"] {
        ensure(&jojobot, live).await;
    }
    let asked = || RecallArgs {
        kind: Some("thing".into()),
        fields: Some(vec![KeyFilterArgs {
            key: Some("volume".into()),
            value: Some("eleven".into()),
            compare: None,
            scope: None,
        }]),
        facts: None,
        ..recall_args("thing:jukebox")
    };
    let asked_of_kind = || RecallArgs {
        subject: None,
        ..asked()
    };

    let empty = recall_json(&jojobot, asked_of_kind()).await;
    assert_eq!(empty["count"], 0, "{empty}");
    let line = empty["searched"]
        .as_str()
        .expect("an empty selection names its population");
    assert!(!line.contains('\n'), "one line: {line}");
    assert!(line.contains("thing"), "names the kind: {line}");
    assert!(line.contains("volume"), "names the key filter: {line}");
    assert!(
        !line.contains("eleven"),
        "the value the caller sent is not echoed: {line}"
    );
    assert!(
        line.contains("3 entities"),
        "names how many entities of the kind it looked at: {line}"
    );
    assert!(line.contains("archived"), "names what it left out: {line}");
    assert!(
        line.contains("search"),
        "names the call that widens it: {line}"
    );

    // The positive: one live entity holding the key comes back, with no line.
    let sid = writing_as(&jojobot);
    capture_ok(
        &jojobot,
        CaptureArgs {
            sid: Some(sid),
            sets: Some([("volume".to_string(), "eleven".to_string())].into()),
            ..capture_args("thing:teapot", "the dial goes to eleven")
        },
    )
    .await;
    let full = recall_json(&jojobot, asked_of_kind()).await;
    assert_eq!(full["count"], 1, "{full}");
    assert!(
        full["searched"].is_null(),
        "a non-empty read needs no line: {full}"
    );
}

/// **The line an empty answer carries names every argument that narrowed it**,
/// not only the kind and the key filters: a `where`, a `parent` and a `follow`
/// each empty the answer, and a caller who reads "no filter" or only a kind
/// would widen the wrong thing.
#[tokio::test]
async fn an_empty_selection_names_where_parent_and_follow_among_what_it_looked_through() {
    let jojobot = crate::harness::handler_indexed();
    for live in ["thing:teapot", "thing:the-fern"] {
        ensure(&jojobot, live).await;
    }
    let sid = writing_as(&jojobot);
    capture_ok(
        &jojobot,
        CaptureArgs {
            sid: Some(sid),
            sets: Some([("volume".to_string(), "ten".to_string())].into()),
            ..capture_args("thing:teapot", "the dial goes to ten")
        },
    )
    .await;
    let empty = |call: serde_json::Value| {
        let jojobot = &jojobot;
        async move {
            let args: RecallArgs = serde_json::from_value(call).expect("a recall call");
            let body = recall_json(jojobot, args).await;
            assert_eq!(body["count"], 0, "{body}");
            body["searched"]
                .as_str()
                .unwrap_or_else(|| panic!("an empty selection names its population: {body}"))
                .to_string()
        }
    };
    let by_where = empty(serde_json::json!({"kind": "thing", "where": "volume = eleven"})).await;
    assert!(by_where.contains("where"), "names the where: {by_where}");
    assert!(
        !by_where.contains("eleven"),
        "the value the caller sent is not echoed: {by_where}"
    );
    let by_parent = empty(serde_json::json!({"kind": "thing", "parent": "thing:the-fern"})).await;
    assert!(
        by_parent.contains("parent"),
        "names the parent: {by_parent}"
    );
    let by_follow = empty(serde_json::json!({
        "kind": "thing", "parent": "thing:the-fern", "follow": {"shape": "about"}
    }))
    .await;
    assert!(
        by_follow.contains("follow"),
        "names the follow: {by_follow}"
    );
    // The negative: a call that sent none of them names none of them.
    let plain = empty(serde_json::json!({"kind": "person"})).await;
    for word in ["where", "parent", "follow"] {
        assert!(!plain.contains(word), "{word} was not sent: {plain}");
    }
}

/// **A recall can select the direct children of one entity, and the selector
/// combines with a kind.** The positive is the parent's two children; the
/// negatives are another parent's child, left out, and a kind none of the
/// children has, which leaves nothing — so a selector that ignored either half
/// would pass one of these and fail the other.
#[tokio::test]
async fn a_parent_selects_its_direct_children_and_combines_with_a_kind() {
    let jojobot = handler();
    for (kind, handle, name, parent) in [
        ("project", "atlas", "Atlas", None),
        ("project", "the-shed", "The Shed", None),
        (
            "work",
            "atlas-x-donut-stand",
            "Donut Stand",
            Some("project:atlas"),
        ),
        (
            "work",
            "atlas-kwik-e-mart",
            "Kwik E Mart",
            Some("project:atlas"),
        ),
        ("work", "atlas-child", "Elsewhere", Some("project:the-shed")),
    ] {
        let added = json_of(
            &jojobot
                .add_entity(Parameters(crate::memory::add_entity::AddEntityArgs {
                    parent: parent.map(str::to_string),
                    ..add_args(kind, handle, name)
                }))
                .await
                .expect("add_entity ok"),
        );
        assert_ne!(added["status"], "blocked", "{handle}: {added}");
    }
    let ids = |body: &serde_json::Value| -> Vec<String> {
        let mut found: Vec<String> = body["objects"]
            .as_array()
            .map(|all| {
                all.iter()
                    .filter_map(|o| o["id"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        found.sort();
        found
    };

    let children = recall_json(
        &jojobot,
        RecallArgs {
            parent: Some("project:atlas".into()),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        ids(&children),
        vec!["work:atlas-kwik-e-mart", "work:atlas-x-donut-stand"],
        "{children}",
    );

    let works = recall_json(
        &jojobot,
        RecallArgs {
            parent: Some("project:atlas".into()),
            kind: Some("work".into()),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(ids(&works).len(), 2, "{works}");

    let none = recall_json(
        &jojobot,
        RecallArgs {
            parent: Some("project:atlas".into()),
            kind: Some("person".into()),
            ..of_nothing()
        },
    )
    .await;
    assert!(ids(&none).is_empty(), "no child is a person: {none}");
}

/// **A search port that remembers what it was asked**, over the real index: the
/// answer it gives is the index's own, so a case built on it cannot pass on a
/// port that agrees with whatever the caller wanted.
struct RecordingSearch {
    inner: jojobot_adapters::search::Retrieval,
    asked: std::sync::Mutex<Vec<SearchQuery>>,
}

#[async_trait::async_trait]
impl jojobot_domain::memory::search::Search for RecordingSearch {
    fn mail_coverage(&self) -> jojobot_domain::memory::search::Coverage {
        self.inner.mail_coverage()
    }
    fn memory_coverage(&self) -> jojobot_domain::memory::search::Coverage {
        self.inner.memory_coverage()
    }
    fn session_coverage(&self) -> jojobot_domain::memory::search::Coverage {
        self.inner.session_coverage()
    }

    async fn search_page(&self, query: &SearchQuery) -> Result<RankedPage, MemoryError> {
        self.asked.lock().expect("asked").push(query.clone());
        self.inner.search_page(query).await
    }
}

/// **A recall that filters on a key answers the things that carry it.**
///
/// Thirty things, a handful carrying `steward`. A key filter asked of the thing is
/// a lookup in the index. The answer is the carriers that pass, and a filter
/// asked of one record is not put to the index, because the index holds what a
/// thing holds and not what its records say.
/// The case, over any store: the answers and what the index was asked.
/// Judge PORT: `over_the_real_store_a_field_filtered_recall_asks_the_index_and_answers_as_before`.
async fn a_field_filtered_recall_asks_for_the_carriers(
    reads: jojobot_domain::log::claims::Reads,
    writes: jojobot_domain::log::claims::Writes,
    writer: jojobot_adapters::writer::Writer,
) {
    use jojobot_adapters::search::{IndexedMemory, Retrieval};
    use jojobot_domain::memory::{NewEntity, NewFact};

    let mailboxes = Arc::new(
        jojobot_domain::log::mail::Mail::over_log(
            writer.family_port(),
            jojobot_domain::clock::Clock::Real,
        )
        .serialised_by(writer.serial()),
    );
    let indexed = Arc::new(IndexedMemory::over_reads(reads.clone(), writer).expect("index opens"));
    indexed.rebuild().await.expect("index fills");
    let port = Arc::new(RecordingSearch {
        inner: Retrieval::new(indexed.index(), vec![indexed.clone()]),
        asked: std::sync::Mutex::new(Vec::new()),
    });
    let jojobot = Jojobot::new(
        crate::MemoryPorts {
            reads: reads.clone(),
            writes: writes.clone(),
            sessions: mailboxes.door("sessions"),
            counting: Arc::new(jojobot_adapters::counting::Counting::new(
                mailboxes.door("sessions"),
                jojobot_domain::clock::Clock::Real,
            )),
        },
        port.clone(),
        mailboxes,
        Arc::new(InMemoryTeachings::new()),
        seeded_registry(),
    );

    // Homer owns four (three open, one closed), marge owns one (open), the rest
    // carry no owner at all.
    let day = jiff::civil::date(2026, 10, 1);
    let mut handles = Vec::new();
    for i in 0..30usize {
        // Ten letters that depend on nothing but the index, spread far apart so
        // that no two screen as near-misses of each other and none is refused.
        let mut state = (i as u64)
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let word: String = (0..10)
            .map(|_| {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                (b'a' + ((state >> 33) % 26) as u8) as char
            })
            .collect();
        let id = EntityId::new(EntityKind::THING, word.clone());
        let added = writes
            .add_entity(NewEntity::new(
                id.clone(),
                format!("Spot {word}"),
                "user-named",
            ))
            .await;
        assert!(
            matches!(added, Ok(jojobot_domain::memory::Guarded::Written(_))),
            "{added:?}"
        );
        let fields: &[(&str, &str)] = match i {
            0 | 10 | 20 => &[("steward", "homer"), ("status", "open")],
            7 => &[("steward", "homer"), ("status", "closed")],
            5 => &[("steward", "marge"), ("status", "open")],
            _ => &[("mood", "curious")],
        };
        let mut note = jojobot_domain::memory::testing::contract::state(NewFact {
            fields: fields
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            ..NewFact::about(id.clone(), format!("a note about {i}"), day)
        });
        note.sets = note.fields.keys().cloned().collect();
        let written = writes.capture(note).await;
        assert!(
            matches!(written, Ok(jojobot_domain::memory::Guarded::Written(_))),
            "{written:?}"
        );
        handles.push(id.to_string());
    }
    let named = |indexes: &[usize]| -> Vec<String> {
        let mut named: Vec<String> = indexes.iter().map(|i| handles[*i].clone()).collect();
        named.sort();
        named
    };
    let filter = |key: &str, value: Option<&str>, scope: Option<&str>| KeyFilterArgs {
        key: Some(key.into()),
        value: value.map(str::to_string),
        compare: None,
        scope: scope.map(str::to_string),
    };
    // Asks one recall and returns the ids it answered with and the holding the
    // index was asked for.
    let ask = |filters: Vec<KeyFilterArgs>| {
        let (jojobot, port) = (&jojobot, &port);
        async move {
            let asked = port.asked.lock().expect("asked").len();
            let answer = recall_json(
                jojobot,
                RecallArgs {
                    fields: Some(filters),
                    ..of_nothing()
                },
            )
            .await;
            let mut ids: Vec<String> = answer["objects"]
                .as_array()
                .expect("objects")
                .iter()
                .map(|o| o["id"].as_str().expect("id").to_string())
                .collect();
            ids.sort();
            let queries: Vec<SearchQuery> = port.asked.lock().expect("asked")[asked..].to_vec();
            (ids, queries)
        }
    };

    // A value nobody holds answers nothing.
    let (ids, _) = ask(vec![filter("steward", Some("cy"), None)]).await;
    assert!(ids.is_empty(), "{ids:?}");

    // A key and a value: the four of homer's.
    let (ids, asked) = ask(vec![filter("steward", Some("homer"), None)]).await;
    assert_eq!(ids, named(&[0, 7, 10, 20]), "{ids:?}");
    assert_eq!(
        asked
            .iter()
            .flat_map(|q| q.holding.iter())
            .map(|h| (h.key.as_str(), h.value.as_deref()))
            .collect::<Vec<_>>(),
        [("steward", Some("homer"))],
        "the index was asked for the key and the value: {asked:?}"
    );

    // Two filters: the index is asked for both, so the three open ones only.
    let (ids, _) = ask(vec![
        filter("steward", Some("homer"), None),
        filter("status", Some("open"), None),
    ])
    .await;
    assert_eq!(ids, named(&[0, 10, 20]), "{ids:?}");

    // The key alone: everything carrying it.
    let (ids, _) = ask(vec![filter("steward", None, None)]).await;
    assert_eq!(ids, named(&[0, 5, 7, 10, 20]), "{ids:?}");

    // The control: a filter asked of one record is not answered by the index, and
    // the answer is the same.
    let (ids, asked) = ask(vec![filter("steward", Some("homer"), Some("record"))]).await;
    assert_eq!(ids, named(&[0, 7, 10, 20]), "{ids:?}");
    assert!(
        asked.iter().all(|q| q.holding.is_empty()),
        "the index is not asked about what only a record says: {asked:?}"
    );
}

/// [`work_with`], by the slug alone.
async fn work_with_slug(jojobot: &Jojobot, slug: &str, sets: &[(&str, &str)]) {
    let handle = format!("work:{slug}");
    let result = jojobot
        .add_entity(Parameters(AddEntityArgs {
            sets: Some(
                sets.iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect(),
            ),
            sid: Some(writing_as(jojobot)),
            ..add_args("work", slug, slug)
        }))
        .await
        .expect("add_entity call ok");
    assert_ne!(
        json_of(&result)["status"],
        "blocked",
        "{handle} was blocked: {}",
        json_of(&result)
    );
}

/// Make a piece of work with its first fields, through the surface.
async fn work_with(jojobot: &Jojobot, handle: &str, sets: &[(&str, &str)]) {
    let slug = handle.strip_prefix("work:").expect("a work handle");
    work_with_slug(jojobot, slug, sets).await;
}

/// What the `ready` view answers, optionally for one named piece of work.
async fn ready_view(jojobot: &Jojobot, subject: Option<&str>) -> serde_json::Value {
    recall_json(
        jojobot,
        RecallArgs {
            view: Some("ready".into()),
            subject: subject.map(str::to_string),
            facts: None,
            sid: Some(writing_as(jojobot)),
            ..recall_args("work:phi")
        },
    )
    .await
}

/// The handles an answer lists, in order.
fn listed(body: &serde_json::Value) -> Vec<String> {
    body["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .map(|object| object["id"].as_str().expect("an id").to_string())
        .collect()
}

/// Make `count` unfinished pieces of work with long, unlike slugs and return their
/// handles. Long and unlike each other, so the near-slug screen waves each through.
async fn hostile_dependencies(jojobot: &Jojobot, count: u64) -> Vec<String> {
    let mut handles = Vec::new();
    for n in 0..count {
        let slug = unlike_slug(n, None);
        work_with_slug(jojobot, &slug, &[("status", "next")]).await;
        handles.push(format!("work:{slug}"));
    }
    handles
}

/// A 110-letter slug no other `n` shares a long run with, so the near-slug screen
/// lets each through. `first` fixes the opening letter, which fixes where the
/// handle sorts.
fn unlike_slug(n: u64, first: Option<char>) -> String {
    let mut state = 0x9e37_79b9_u64.wrapping_mul(n + 1);
    let mut slug: String = (0..110)
        .map(|_| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            char::from(b'a' + ((state >> 33) % 26) as u8)
        })
        .collect();
    if let Some(first) = first {
        slug.replace_range(..1, &first.to_string());
    }
    slug
}

/// A piece of work filed under a parent, through the surface.
async fn work_under(jojobot: &Jojobot, slug: &str, parent: &str, sets: &[(&str, &str)]) {
    let result = jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some(parent.into()),
            sets: Some(
                sets.iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect(),
            ),
            sid: Some(writing_as(jojobot)),
            ..add_args("work", slug, slug)
        }))
        .await
        .expect("add_entity call ok");
    assert_ne!(
        json_of(&result)["status"],
        "blocked",
        "work:{slug} was blocked: {}",
        json_of(&result)
    );
}

/// **The `view` argument names `ready` and caller narrowing with `where`.**
/// The projects skill teaches the concrete filter for work not started.
#[test]
fn the_view_argument_says_a_views_answer_can_be_narrowed_with_where() {
    let published =
        crate::teaching::published_arguments("recall").expect("recall publishes its arguments");
    let doc = published["view"]["description"]
        .as_str()
        .expect("the view argument is described");
    assert!(
        doc.contains("`ready`"),
        "the ready view is still named: {doc}"
    );
    assert!(doc.contains("`where`"), "{doc}");
    let projects =
        crate::orientation::skills::named(crate::orientation::skills::SKILLS, "projects")
            .expect("the projects skill is served")
            .body;
    assert!(projects.contains("status = next"), "{projects}");
    assert!(projects.contains("not-started"), "{projects}");
}

/// **The `view` argument says a caller's `where` replaces a view's own `where`.**
/// A view that holds a `where` of its own runs the caller's in its place, and a
/// bot that expected the two to combine would read a wider answer than it meant.
#[test]
fn the_view_argument_says_a_callers_where_replaces_the_views_own() {
    let published =
        crate::teaching::published_arguments("recall").expect("recall publishes its arguments");
    let doc = published["view"]["description"]
        .as_str()
        .expect("the view argument is described");
    assert!(doc.contains("replaces"), "{doc}");
}

/// **A stored view whose `where` passes a cap is refused on use, and the refusal
/// is about the view.** The caps are on what a view may be given, so a `where`
/// past one is a row from before the cap or an edit made outside jojobot. The
/// caller's call is not what is wrong, so the answer names the view, the cap it
/// passed, and that rewriting the view's `where` is the fix. The positive: a
/// caller's own `where` runs past the broken one, and a view without a `where`
/// is not asked about it.
#[tokio::test]
async fn a_stored_where_past_a_cap_is_refused_naming_the_view_and_the_fix() {
    // Judge PORT: a_stored_where_past_a_cap_is_refused_naming_the_view_and_the_fix.
    use jojobot_domain::memory::filter::expression::{MAX_DEPTH, MAX_LENGTH};
    let (jojobot, memory) = handler_staged();
    declared_view(&jojobot, "urgent-things", &[("selects", "thing")]).await;
    declared_view(&jojobot, "plain-things", &[("selects", "thing")]).await;
    let long = format!("status = {}", "x".repeat(MAX_LENGTH + 1000));
    let deep = format!(
        "{}status = now{}",
        "(".repeat(MAX_DEPTH + 1),
        ")".repeat(MAX_DEPTH + 1)
    );
    for (what, line, cap) in [("long", long, MAX_LENGTH), ("deep", deep, MAX_DEPTH)] {
        memory.fields_past_the_guard("view:urgent-things", &[("where", line.as_str())]);
        let refused = jojobot
            .recall(Parameters(by_view("urgent-things")))
            .await
            .expect("recall answers");
        let said = blocked(&refused)["how_to_proceed"]
            .as_str()
            .expect("a refusal says what to do")
            .to_string();
        assert!(
            said.contains("view:urgent-things"),
            "{what}: names the view: {said}"
        );
        assert!(
            said.contains(&cap.to_string()),
            "{what}: names the cap: {said}"
        );
        assert!(
            said.to_lowercase().contains("rewrite the view") && said.contains("where"),
            "{what}: says rewriting the view's where is the fix: {said}"
        );
        assert!(
            !said.contains("Send the same recall call again"),
            "{what}: the caller's call is not what is wrong: {said}"
        );
    }
    // The positive: the caller's own where is the one that runs.
    let own = recall_json(
        &jojobot,
        RecallArgs {
            expression: Some("status = now".into()),
            ..by_view("urgent-things")
        },
    )
    .await;
    assert_ne!(own["status"], "blocked", "{own}");
    let plain = recall_json(&jojobot, by_view("plain-things")).await;
    assert_ne!(plain["status"], "blocked", "{plain}");
}

mod dependencies_picture;
mod unlicensed;

/// **A recall of a merged survivor names the claim it cannot serve, through the
/// verb a caller uses.** The store holds a claim under the folded thing's key that
/// the merge's event does not list. `recall` with claims asked for lists the claim
/// the event maps and names the one it cannot serve with the reason and an
/// address, and that address reads the claim. **Paired**: the folded thing's own
/// answer names nothing, and a survivor nobody staged a stray claim under names
/// nothing either.
#[tokio::test]
async fn recall_of_a_survivor_names_the_claim_the_merge_did_not_list() {
    // Judge PORT: recall_of_a_survivor_names_the_claim_the_merge_did_not_list.
    let memory = crate::harness::Served::plain();
    let jojobot = handler_on(memory.clone(), Arc::new(SpySearch::default()));
    let sid = writing_as(&jojobot);
    for handle in [
        "person:milhouse",
        "person:bart",
        "person:nelson",
        "person:ralph",
    ] {
        ensure(&jojobot, handle).await;
    }
    for (handle, said) in [
        ("person:milhouse", "plays the cornet"),
        ("person:bart", "skates to school"),
        ("person:nelson", "laughs at the pier"),
        ("person:ralph", "eats paste"),
    ] {
        capture_ok(
            &jojobot,
            CaptureArgs {
                sid: Some(sid.clone()),
                ..capture_args(handle, said)
            },
        )
        .await;
    }
    for (duplicate, survivor) in [
        ("person:bart", "person:milhouse"),
        ("person:ralph", "person:nelson"),
    ] {
        let landed = json_of(
            &jojobot
                .merge_entities(Parameters(crate::memory::merge_entities::MergeArgs {
                    duplicate: duplicate.into(),
                    survivor: survivor.into(),
                    reason: None,
                    recorded_at: None,
                    sid: Some(sid.clone()),
                    request_id: None,
                }))
                .await
                .expect("merge ok"),
        );
        assert_eq!(landed["merged"], duplicate, "the merge landed: {landed}");
    }
    // Only Bart's row gets a claim the event does not map.
    let stray = memory.stray_claim_under(&EntityId("person:bart".into()), "a stray claim");

    let answered = recall_json(&jojobot, recall_args("person:milhouse")).await;
    let object = &answered["objects"][0];
    let left_out = &object["claims_left_out"];
    assert_eq!(left_out["count"], 1, "{answered}");
    assert_eq!(left_out["claims"][0]["address"], stray.to_string());
    assert!(
        left_out["claims"][0]["reason"]
            .as_str()
            .is_some_and(|reason| reason.starts_with("unmapped by merge event")),
        "{left_out}"
    );
    let served: Vec<&str> = object["facts"]
        .as_array()
        .expect("claims were asked for")
        .iter()
        .filter_map(|fact| fact["content"].as_str())
        .collect();
    assert!(
        served.contains(&"skates to school") && served.contains(&"plays the cornet"),
        "the claims the event maps are served: {served:?}"
    );
    assert!(!served.contains(&"a stray claim"), "{served:?}");

    // The address named reads the claim.
    let read = recall_json(
        &jojobot,
        RecallArgs {
            subject: None,
            facts: None,
            history_record: Some(stray.to_string()),
            ..recall_args("person:milhouse")
        },
    )
    .await;
    assert!(
        read.to_string().contains("a stray claim"),
        "the address reads the claim: {read}"
    );

    // Pairs: a survivor with no stray claim names none.
    let clean = recall_json(&jojobot, recall_args("person:nelson")).await;
    assert!(
        clean["objects"][0].get("claims_left_out").is_none(),
        "{clean}"
    );
}

/// A piece of work filed directly under `parent`, through the surface.
async fn child_work(jojobot: &Jojobot, slug: &str, parent: &str) {
    let result = jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some(parent.into()),
            sid: Some(writing_as(jojobot)),
            ..add_args("work", slug, slug)
        }))
        .await
        .expect("add_entity call ok");
    assert_ne!(
        json_of(&result)["status"],
        "blocked",
        "work:{slug} was blocked: {}",
        json_of(&result)
    );
}

async fn recall_subject(jojobot: &Jojobot, subject: &str) -> serde_json::Value {
    recall_json(
        jojobot,
        RecallArgs {
            subject: Some(subject.into()),
            facts: None,
            sid: Some(writing_as(jojobot)),
            ..recall_args(subject)
        },
    )
    .await
}

/// A run of a bot that states the day it works in, and the key that opens it.
async fn run_on(jojobot: &Jojobot, day: &str) -> String {
    make_bot(jojobot, "otto").await;
    sid_of(&json_of(
        &jojobot
            .start_here(Parameters(OrientArgs {
                agent: None,
                request_id: None,
                compacted: None,
                claim: None,
                bot: Some("otto".into()),
                today: Some(day.into()),
                resume: Some("new".into()),
                brief: Some(true),
                timezone: None,
                skill: None,
                section: None,
                sid: None,
                ask_for_code: None,
                challenge: None,
                code: None,
                offer_code: None,
            }))
            .await
            .expect("the boot call is ok"),
    ))
    .expect("a boot that states a day hands back a handle")
}

/// A promise under something, due on a day.
async fn a_promise_due(jojobot: &Jojobot, slug: &str, day: &str) {
    ensure(jojobot, "thing:kettle").await;
    let made = jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some("thing:kettle".into()),
            sets: Some([("promised_by".to_string(), day.to_string())].into()),
            ..add_args("promise", slug, slug)
        }))
        .await
        .expect("add ok");
    assert_ne!(json_of(&made)["status"], "blocked", "{}", json_of(&made));
}

/// A view asked by name, with the inputs sent and the run's key.
async fn view_asked(
    jojobot: &Jojobot,
    view: &str,
    acting: &str,
    inputs: &[(&str, &str)],
) -> serde_json::Value {
    recall_json(
        jojobot,
        RecallArgs {
            view: Some(view.into()),
            subject: None,
            facts: None,
            inputs: (!inputs.is_empty()).then(|| {
                inputs
                    .iter()
                    .map(|(name, value)| (name.to_string(), serde_json::json!(value)))
                    .collect()
            }),
            sid: Some(acting.to_string()),
            ..recall_args("work:phi")
        },
    )
    .await
}

/// A declared work view answers through the named-view surface.
#[tokio::test]
async fn a_declared_view_answers_its_selection() {
    let healthy = handler();
    declared_view(&healthy, "my-red-things", &[("selects", "work")]).await;
    let acting = run_on(&healthy, "2026-03-15").await;

    async fn ask(
        jojobot: &Jojobot,
        acting: &str,
    ) -> Result<rmcp::model::CallToolResult, rmcp::ErrorData> {
        jojobot
            .recall(Parameters(RecallArgs {
                view: Some("my-red-things".into()),
                subject: None,
                facts: None,
                sid: Some(acting.to_string()),
                ..recall_args("work:phi")
            }))
            .await
    }
    let answered = json_of(
        &ask(&healthy, &acting)
            .await
            .expect("the healthy handler answers"),
    );
    assert_ne!(
        answered["status"], "blocked",
        "the view is good: {answered}"
    );
}

/// **The write guard's envelope names every key a recall answer can add.** The
/// guard measures a record against the answer a read of its thing would serve,
/// and the envelope of that answer is a list written apart from the one the
/// verb builds. A key the verb adds and the list lacks is room the guard does not
/// keep back, so a record it lets through can be served over the ceiling. The
/// answers below are the two that add the most: a due view that left things out
/// with its reasons, and a ready view that left work out with its note.
#[tokio::test]
async fn the_write_guards_envelope_names_every_key_a_recall_can_add() {
    let due_jojobot = crate::harness::handler_shipped();
    let acting = run_on(&due_jojobot, "2026-03-15").await;
    a_rhythm(&due_jojobot, "descale", "7", "2026-03-01").await;
    a_promise_due(&due_jojobot, "delta", "2026-06-18").await;
    let due = view_asked(&due_jojobot, "due", &acting, &[("by", "2026-03-22")]).await;

    let ready_jojobot = crate::harness::handler_shipped();
    work_with(&ready_jojobot, "work:sigma", &[("status", "done")]).await;
    work_with(
        &ready_jojobot,
        "work:phi",
        &[("status", "next"), ("depends_on", "work:sigma")],
    )
    .await;
    work_with(&ready_jojobot, "work:loop-check-in", &[("status", "now")]).await;
    work_with(
        &ready_jojobot,
        "work:first-mix",
        &[("status", "next"), ("depends_on", "work:loop-check-in")],
    )
    .await;
    let ready = ready_view(&ready_jojobot, None).await;

    let envelope = crate::memory::claim_room::read_envelope("work");
    let named = envelope.as_object().expect("the envelope is an object");
    for (what, answer) in [("a due view", &due), ("a ready view", &ready)] {
        let carried = answer.as_object().expect("an answer is an object");
        // The three keys that appear only when something is cut or something
        // is owed are measured by their own widest block, not by this list.
        let missing: Vec<&String> = carried
            .keys()
            .filter(|key| !named.contains_key(*key))
            .filter(|key| !matches!(key.as_str(), "status_bar" | "not_shown"))
            .collect();
        assert!(
            missing.is_empty(),
            "{what} carries keys the guard's envelope does not count: {missing:?}\n{answer}"
        );
    }
    // The fixtures reach the keys this case exists for.
    assert!(due["overdue_excluded_because"].is_object(), "{due}");
    assert!(ready["ready_left_out"].is_object(), "{ready}");
    assert!(ready["ready_note"].is_string(), "{ready}");
}

/// **An event an app recorded, read through the two reads that serve a record.**
/// The event is written by `alpha-deployer` under `thread:springfield-deploys`
/// as the app door writes it, and a bot writes a claim of its own beside it. A
/// read of the records by address and a read of one record's writes each say the
/// app wrote the event, and say nothing of the sort of the bot's claim: the
/// positive and the negative are read from the same two answers.
#[tokio::test]
async fn an_app_written_claim_says_so_on_a_records_read_and_on_its_history_and_a_bots_does_not() {
    // Judge PORT: an_app_written_claim_says_so_on_a_records_read_and_on_its_history_and_a_bots_does_not.
    use jojobot_domain::app::{
        AppPrincipal, AppSpec, DeployEvent, RECORD_DEPLOY_EVENT, authorize, hash_token, mint_token,
    };
    let memory = crate::harness::Served::plain();
    let jojobot = handler_on(memory.clone(), Arc::new(SpySearch::default()));
    memory
        .writes
        .add_entity(NewEntity::new(
            EntityId("thread:springfield-deploys".into()),
            "Springfield deploys",
            "fixture",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    let app = AppPrincipal::from_spec(
        &AppSpec {
            name: "alpha-deployer".into(),
            operation: RECORD_DEPLOY_EVENT.into(),
            thread: "thread:springfield-deploys".into(),
            kind: "event".into(),
            keys: vec!["commit".into(), "host".into()],
            operations: vec![],
            revoked: false,
        },
        &hash_token(&mint_token()),
    )
    .expect("a grant");
    let write = authorize(
        &app,
        &DeployEvent {
            attempt_id: "run-1".into(),
            fields: [("commit", "abc1234"), ("host", "host-alpha")]
                .into_iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
        },
    )
    .expect("inside the grant");
    let event = write.into_event(
        RECORD_DEPLOY_EVENT,
        "2026-10-19T12:00:00Z".into(),
        jiff::civil::date(2026, 10, 19),
    );
    let (_, fact) = memory
        .writes
        .record_app_event(event)
        .await
        .expect("the store takes it")
        .landed()
        .expect("it landed");
    let by_app = fact.address().to_string();
    capture_ok(&jojobot, capture_args("beta", "keeps bees")).await;
    let by_bot = "person:beta#f1";

    let records = recall_json(&jojobot, of_records(&[&by_app, by_bot])).await;
    assert_eq!(
        records["records"][0]["recorded_by"]["app"], "alpha-deployer",
        "{records}"
    );
    assert_eq!(
        records["records"][0]["recorded_by"]["grant"], RECORD_DEPLOY_EVENT,
        "{records}"
    );
    assert!(
        records["records"][1].get("recorded_by").is_none(),
        "a bot's claim carries no mark: {records}"
    );

    for (address, app_wrote) in [(by_app.as_str(), true), (by_bot, false)] {
        let history = recall_json(
            &jojobot,
            RecallArgs {
                history_record: Some(address.into()),
                facts: Some(false),
                ..recall_args(address.split('#').next().expect("a subject"))
            },
        )
        .await;
        let write = &history["objects"][0]["record_history"]["writes"][0];
        if app_wrote {
            assert_eq!(write["recorded_by"]["app"], "alpha-deployer", "{history}");
        } else {
            assert!(
                write.get("recorded_by").is_none(),
                "a bot's write carries no mark: {history}"
            );
        }
    }
}

/// **A claim an app wrote is served with `recorded_by` {app, grant, received_at}, and a
/// claim a bot wrote is not; the app's claim is not rewritten in place.** The mark is the
/// server's, beside the provenance, and is not the describing key of that name a caller
/// sends under `fields`. Read through `recall`, the verb a caller reaches for, and the
/// rewrite refused through `update_fact`, with the correction route the refusal names.
#[tokio::test]
async fn recall_serves_recorded_by_on_an_app_claim_and_the_claim_is_not_rewritten() {
    let memory = shared_memory();
    let jojobot = handler_on(memory.clone(), Arc::new(SpySearch::default()));
    ensure(&jojobot, "thing:delta").await;
    capture_ok(&jojobot, capture_args("thing:delta", "a bot wrote this")).await;
    let mut by_an_app = jojobot_domain::memory::NewFact::about(
        EntityId::person("thing:delta"),
        "an app wrote this",
        jiff::civil::date(2026, 10, 18),
    );
    by_an_app.provenance = jojobot_domain::memory::Provenance::Observation;
    by_an_app
        .fields
        .insert("read_from".to_string(), "springfield-ci".to_string());
    by_an_app.app_stamp = Some(jojobot_domain::app::AppStamp {
        app: "springfield-ci".into(),
        grant: "record_deploy_event".into(),
        received_at: "2026-10-18T12:00:00Z".into(),
    });
    let landed = memory
        .writes
        .capture(by_an_app)
        .await
        .expect("the app's claim lands");
    let app_claim = landed.written().expect("not blocked").address();

    let read = recall_json(&jojobot, recall_args("thing:delta")).await;
    let facts = read["objects"][0]["facts"].as_array().expect("facts");
    let app = facts
        .iter()
        .find(|fact| fact["content"] == "an app wrote this")
        .expect("the app's claim is served");
    assert_eq!(
        app["recorded_by"],
        serde_json::json!({"app": "springfield-ci", "grant": "record_deploy_event",
                           "received_at": "2026-10-18T12:00:00Z"}),
        "{app}"
    );
    assert!(app["fields"].get("recorded_by").is_none(), "{app}");
    let bot = facts
        .iter()
        .find(|fact| fact["content"] == "a bot wrote this")
        .expect("the bot's claim is served");
    assert!(
        bot.get("recorded_by").is_none(),
        "a claim no app wrote carries no mark: {bot}"
    );

    let refused = json_of(
        &jojobot
            .update_fact(Parameters(UpdateFactArgs {
                content: Some("corrected".into()),
                ..update_args(&app_claim.to_string())
            }))
            .await
            .expect("update_fact answers"),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
}

// ---------------------------------------------------------------------------
// A list's progress is never read from only the work that could be read
// ---------------------------------------------------------------------------

/// **A list `list:errands` with three linked pieces of work, two of them done.**
/// `work:delta` and `work:epsilon` are done and `work:gamma` is not, so a whole
/// read says two of three. `depends_on` names the work `work:delta` waits on,
/// when a case wants a linked piece to depend on another.
async fn a_list_of_three_linked_works(healthy: &Jojobot, delta_waits_on: Option<&str>) {
    healthy
        .add_entity(Parameters(add_args("list", "list:errands", "Errands")))
        .await
        .expect("add ok");
    for (handle, status) in [
        ("work:delta", "done"),
        ("work:epsilon", "done"),
        ("work:gamma", "next"),
    ] {
        let mut sets = std::collections::BTreeMap::from([("status".to_string(), status.into())]);
        if handle == "work:delta"
            && let Some(dependency) = delta_waits_on
        {
            healthy
                .add_entity(Parameters(AddEntityArgs {
                    sets: Some([("status".to_string(), "done".to_string())].into()),
                    ..add_args("work", dependency, dependency)
                }))
                .await
                .expect("add ok");
            sets.insert("depends_on".into(), dependency.into());
        }
        healthy
            .add_entity(Parameters(AddEntityArgs {
                sets: Some(sets),
                ..add_args("work", handle, handle)
            }))
            .await
            .expect("add ok");
        capture_ok(
            healthy,
            CaptureArgs {
                provenance: Some("testimony".into()),
                shape: Some("about".into()),
                object: Some(handle.into()),
                ..capture_args("list:errands", handle)
            },
        )
        .await;
    }
}

/// What the list says about its progress, read through `jojobot`.
async fn progress_of_errands(jojobot: &Jojobot) -> Result<serde_json::Value, rmcp::ErrorData> {
    // **Without the claims**, whose surroundings read the work a linked piece
    // waits on themselves; a list's `progress` and `entries` are its own read.
    jojobot
        .recall(Parameters(RecallArgs {
            facts: Some(false),
            ..recall_args("list:errands")
        }))
        .await
        .map(|answered| json_of(&answered)["objects"][0]["progress"].clone())
}

/// **A read of the work a list links that fails is an outage, and the list does
/// not say it is further along than it is** (rule 130). Three pieces of work, two
/// done: a whole read says "2 of 3 done". One piece's fields cannot be read, and
/// the read used to leave that piece out and say "done" for the two it could read.
/// One piece's merge chain is damaged in the State after the whole read.
#[tokio::test]
async fn a_list_whose_linked_work_cannot_be_read_answers_an_outage_not_a_finished_list() {
    let memory = shared_memory();
    let jojobot = handler_on(memory.clone(), Arc::new(SpySearch::default()));
    a_list_of_three_linked_works(&jojobot, None).await;

    let whole = progress_of_errands(&jojobot)
        .await
        .expect("the healthy handler answers");
    assert_eq!(whole["reads"], "2 of 3 done", "{whole}");

    // One piece's merge chain is damaged in the State: the list drops the piece the State
    // cannot list, and claims no progress rather than "2 of 2 done".
    memory.damage_the_merge_chain_of("work:gamma");
    let damaged = progress_of_errands(&jojobot).await;
    assert!(
        damaged.as_ref().map_or(true, |progress| progress.is_null()),
        "a list over a damaged piece does not say it is finished: {damaged:?}"
    );
}

/// **A list that covers `covers`, a plan.**
async fn a_plan(jojobot: &Jojobot, handle: &str, name: &str, covers: &str) {
    let added = json_of(
        &jojobot
            .add_entity(Parameters(AddEntityArgs {
                sets: Some([("covers".to_string(), covers.to_string())].into()),
                ..add_args("list", handle, name)
            }))
            .await
            .expect("add answers"),
    );
    assert_ne!(added["status"], "blocked", "{added}");
}

/// **A read that leaves the entries out reads no store.** Two plans, an entry
/// of the first carried into the second: the narrowed read keeps both plans,
/// and the whole read of the first plan still says where its entry went.
#[tokio::test]
async fn a_list_read_that_leaves_the_entries_out_does_not_read_where_they_were_carried() {
    use jojobot_adapters::testing::log_harness::{LogHarness, ObservedLog};
    use jojobot_domain::log::LogStore;

    let counted = Arc::new(ObservedLog::default());
    let harness = LogHarness::boot_over_store_at(
        jojobot_domain::clock::Clock::Real,
        counted.clone(),
        &crate::provisions(),
        &[],
    )
    .await;
    let healthy = crate::harness::handler_on(&crate::harness::Served::of(harness));
    a_plan(&healthy, "list:homer-chores", "Homer's chores", "2026-W43").await;
    a_plan(
        &healthy,
        "list:marge-errands",
        "Marge's errands",
        "2026-W44",
    )
    .await;
    let entry = capture_ok(
        &healthy,
        capture_args("list:homer-chores", "clean the oven"),
    )
    .await;
    let address = entry["address"].as_str().expect("an address").to_string();
    capture_ok(
        &healthy,
        CaptureArgs {
            derived_from: Some(address),
            ..capture_args("list:marge-errands", "clean the oven")
        },
    )
    .await;

    counted.reset();
    counted
        .validity()
        .await
        .expect("the actual log can be read");
    assert!(counted.calls() > 0, "the counter sees the log boundary");
    counted.reset();
    let named = recall_json(
        &healthy,
        RecallArgs {
            kind: Some("list".into()),
            keys: Some(vec!["name".into()]),
            ..of_nothing()
        },
    )
    .await;
    assert_eq!(
        named["objects"].as_array().map(Vec::len),
        Some(2),
        "both plans: {named}"
    );

    assert_eq!(counted.calls(), 0, "the omitted read reached the store");

    let whole = recall_json(
        &healthy,
        RecallArgs {
            facts: Some(false),
            ..recall_args("list:homer-chores")
        },
    )
    .await;
    assert!(
        whole["objects"][0]["entries"][0]["carried_to"]
            .as_array()
            .is_some_and(|to| !to.is_empty()),
        "the whole read says where the entry went: {whole}"
    );
    assert_eq!(counted.calls(), 0, "the whole read reached the store");
}

// ---------------------------------------------------------------------------
// A relation walk reads what a thing holds now.
// ---------------------------------------------------------------------------

/// The handles a relation walk from `subject` reaches, in the direction named.
async fn walked_along(
    jojobot: &Jojobot,
    subject: &str,
    relation: &str,
    direction: &str,
) -> Vec<String> {
    let body = recall_json(
        jojobot,
        RecallArgs {
            subject: Some(subject.into()),
            follow: Some(FollowArgs {
                relation: Some(relation.into()),
                direction: Some(direction.into()),
                ..no_follow()
            }),
            sid: Some(writing_as(jojobot)),
            ..of_nothing()
        },
    )
    .await;
    let mut reached: Vec<String> = body["objects"][0]["connected"]
        .as_array()
        .map(|connected| {
            connected
                .iter()
                .filter_map(|o| o["id"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    reached.sort();
    reached.dedup();
    reached
}

/// Three pieces of work, `work:iota` depending on the other two, then a later
/// write that leaves it depending on `work:gamma` alone.
async fn alpha_drops_beta(jojobot: &Jojobot, later: CaptureArgs) {
    work_with(jojobot, "work:lambda", &[("status", "next")]).await;
    work_with(jojobot, "work:gamma", &[("status", "next")]).await;
    work_with(
        jojobot,
        "work:iota",
        &[
            ("status", "next"),
            ("depends_on", "work:lambda, work:gamma"),
        ],
    )
    .await;
    capture_ok(
        jojobot,
        CaptureArgs {
            sid: Some(writing_as(jojobot)),
            ..later
        },
    )
    .await;
}

/// **A thing that others depend on reads who needs it**, from the needs those
/// others hold and nowhere else. Sigma and tau depend on gamma, so a read of
/// gamma carries `needed_by` naming both; a thing that points at gamma under
/// another key is not among them; a thing nothing needs carries none; and a need
/// taken off drops the name.
#[tokio::test]
async fn a_thing_others_depend_on_reads_what_needs_it() {
    let jojobot = crate::harness::handler_shipped();
    work_with(&jojobot, "work:gamma", &[("status", "next")]).await;
    work_with(
        &jojobot,
        "work:sigma",
        &[("status", "next"), ("depends_on", "work:gamma")],
    )
    .await;
    work_with(
        &jojobot,
        "work:tau",
        &[("status", "next"), ("depends_on", "work:gamma, work:sigma")],
    )
    .await;
    work_with(
        &jojobot,
        "work:phi",
        &[("status", "next"), ("owner", "work:gamma")],
    )
    .await;
    let needed_by = |read: serde_json::Value| read["objects"][0]["fields"]["needed_by"].clone();

    assert_eq!(
        needed_by(recall_subject(&jojobot, "work:gamma").await),
        "work:sigma, work:tau",
        "phi, which points at gamma under owner, does not need it"
    );
    assert_eq!(
        needed_by(recall_subject(&jojobot, "work:sigma").await),
        "work:tau"
    );
    assert!(
        needed_by(recall_subject(&jojobot, "work:tau").await).is_null(),
        "nothing needs tau"
    );

    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [("depends_on".to_string(), "work:sigma".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("work:tau", "drops gamma")
        },
    )
    .await;
    assert_eq!(
        needed_by(recall_subject(&jojobot, "work:gamma").await),
        "work:sigma",
        "tau no longer depends on gamma"
    );
}

/// **Each way the join teaching offers puts `needed_by` on the work waited on,
/// and on no other.** Work that needs nothing joins the tree by writing
/// `depends_on` on itself, naming what must finish first: a read of the named work
/// then carries `needed_by`, and a read of this work does not. Or by a work that
/// waits for it naming it: a read of this work then carries `needed_by`.
#[tokio::test]
async fn each_way_to_join_the_tree_puts_needed_by_on_the_work_waited_on() {
    let jojobot = crate::harness::handler_shipped();
    work_with(&jojobot, "work:gamma", &[("status", "next")]).await;
    work_with(&jojobot, "work:sigma", &[("status", "next")]).await;
    let needed_by = |read: serde_json::Value| read["objects"][0]["fields"]["needed_by"].clone();

    capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [("depends_on".to_string(), "work:sigma".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("work:gamma", "waits on sigma")
        },
    )
    .await;
    assert_eq!(
        needed_by(recall_subject(&jojobot, "work:sigma").await),
        "work:gamma",
        "the work named under depends_on carries needed_by"
    );
    assert!(
        needed_by(recall_subject(&jojobot, "work:gamma").await).is_null(),
        "the work that holds the depends_on does not"
    );

    work_with(
        &jojobot,
        "work:tau",
        &[("status", "next"), ("depends_on", "work:gamma")],
    )
    .await;
    assert_eq!(
        needed_by(recall_subject(&jojobot, "work:gamma").await),
        "work:tau",
        "the work a later piece waits for carries needed_by"
    );
}

/// The walk out of `work:iota` and in to beta and gamma, beside what the ready
/// view says blocks alpha. The two must name the same dependencies.
async fn walks_agree_with_ready(jojobot: &Jojobot) {
    assert_eq!(
        walked_along(jojobot, "work:iota", "depends_on", "out").await,
        ["work:gamma"],
        "the walk out reaches what alpha depends on now, and not the dependency a later write removed"
    );
    let named = ready_view(jojobot, Some("work:iota")).await;
    assert_eq!(
        named["objects"][0]["blocked_by"],
        serde_json::json!([
            {"blocker": "dependency", "handle": "work:gamma", "why": "unfinished"}
        ]),
        "the ready view names the same dependency: {named}"
    );
    assert_eq!(
        walked_along(jojobot, "work:gamma", "depends_on", "in").await,
        ["work:iota"],
        "the walk in to a held dependency reaches what waits on it"
    );
    assert!(
        walked_along(jojobot, "work:lambda", "depends_on", "in")
            .await
            .is_empty(),
        "the walk in to a removed dependency reaches nothing"
    );
}

/// **A dependency removed by item is gone from every walk.** `sets_remove` writes
/// a later record; the earlier one still holds the old list, and the walk reads
/// what the thing holds rather than each record.
///
/// **A dependency a whole new value leaves out is gone from every walk.**
#[tokio::test]
async fn dependency_walks_agree_with_ready_after_item_and_whole_value_removal() {
    for later in [
        CaptureArgs {
            sets_remove: Some(
                [("depends_on".to_string(), "work:lambda".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("work:iota", "beta is not needed any more")
        },
        CaptureArgs {
            sets: Some(
                [("depends_on".to_string(), "work:gamma".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..capture_args("work:iota", "only gamma is needed now")
        },
    ] {
        let jojobot = crate::harness::handler_shipped();
        alpha_drops_beta(&jojobot, later).await;
        walks_agree_with_ready(&jojobot).await;
    }
}

/// **A thing's review mark is left out of its listed records, and the answer says
/// how many it left out.** The mark is the one record defrag leaves on a thing it
/// has read; it holds no content a reader chose to keep. **Paired**: the
/// ordinary record is listed in the same read, and asking for the marks lists them
/// and leaves no count.
#[tokio::test]
async fn a_review_mark_is_left_out_of_the_records_unless_asked_for() {
    let jojobot = handler();
    ensure(&jojobot, "person:bart").await;
    let about = EntityId("person:bart".into());
    let day = jiff::civil::date(2026, 3, 10);
    jojobot
        .writes
        .capture(NewFact::about(about.clone(), "keeps bees", day))
        .await
        .expect("the ordinary record is written");
    let mut mark = NewFact::about(about, "Perused whole by the tidier.", day);
    mark.fields = [(
        jojobot_domain::memory::review::REVIEW_MARK.to_string(),
        "2026-03-10".to_string(),
    )]
    .into_iter()
    .collect();
    jojobot
        .writes
        .capture(mark)
        .await
        .expect("the mark is written");

    let ask = |marks: Option<bool>| RecallArgs {
        subject: Some("person:bart".into()),
        facts: Some(true),
        review_marks: marks,
        ..of_nothing()
    };
    let without = recall_json(&jojobot, ask(None)).await.to_string();
    assert!(without.contains("keeps bees"), "{without}");
    assert!(!without.contains("Perused"), "{without}");
    assert!(without.contains("review_marks_left_out"), "{without}");

    let with = recall_json(&jojobot, ask(Some(true))).await.to_string();
    assert!(with.contains("Perused"), "{with}");
    assert!(!with.contains("review_marks_left_out"), "{with}");
}

mod addresses;
mod answer_size;
mod children;
mod due;
mod history;
mod index_carrier;
mod later_cases;
mod links;
mod narrowing;
mod outage_cases;
mod ready;
mod records;
mod sessions;
mod views;

#[tokio::test]
async fn a_named_rhythm_still_lacks_optional_type_keys() {
    let jojobot = handler();
    ensure(&jojobot, "thing:kettle").await;
    jojobot
        .add_entity(Parameters(crate::memory::add_entity::AddEntityArgs {
            parent: Some("thing:kettle".into()),
            ..add_args("rhythm", "rhythm:descale", "Descale")
        }))
        .await
        .expect("add ok");
    capture_ok(
        &jojobot,
        crate::memory::capture::CaptureArgs {
            sets: Some(
                [
                    ("name".into(), "descale".into()),
                    ("cadence_days".into(), "7".into()),
                    ("advances_from".into(), "check_in_date".into()),
                    ("counts_from".into(), "2026-08-01".into()),
                    ("last_check_in".into(), "2026-08-01".into()),
                ]
                .into(),
            ),
            ..capture_args("rhythm:descale", "scheduled and checked in")
        },
    )
    .await;
    let asked = json_of(
        &jojobot
            .recall(Parameters(RecallArgs {
                answers_type: Some("rhythm".into()),
                ..recall_args("rhythm:descale")
            }))
            .await
            .expect("recall ok"),
    );
    let answers = &asked["objects"][0]["answers"];
    let lacking = answers["lacking"].as_array().expect("the type is answered");
    assert!(!lacking.contains(&serde_json::json!("name")), "{asked}");
    assert_eq!(
        answers["complete"], false,
        "optional keys still lack: {asked}"
    );
}
