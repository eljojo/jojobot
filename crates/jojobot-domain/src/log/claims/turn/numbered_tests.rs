//! Which writes move the number of a bot request: one past the highest ever written, for each
//! request whose spec the act left changed, and for no other.

use super::*;
use crate::log::claims::tests::{Thing, body, object, state_of};
use crate::log::claims::{MovedRecord, MovedWrite, tried};
use crate::memory::NewFact;
use crate::memory::kinds::bot_request::{DESIRED, GENERATION, MODEL};
use crate::testing::*;

const ALPHA: &str = "bot-request:alpha";
const BETA: &str = "bot-request:beta";
const GAMMA: &str = "thing:gamma";

fn day() -> Date {
    jiff::civil::date(2026, 4, 19)
}

fn says(thing: &str, key: &str, value: &str) -> NewFact {
    build_new_fact(EntityId(thing.into()), "a claim", day())
        .with_fields([(key.to_string(), value.to_string())].into())
        .with_sets([key.to_string()].into())
}

/// The numbers `act` leaves behind it, each with the thing it is on.
fn numbers<T>(
    turn: &mut Turn<'_>,
    act: impl FnOnce(&mut Turn<'_>) -> Result<T, MemoryError>,
) -> (T, Vec<(String, String)>) {
    let from = turn.change.events.len();
    let done = act(turn).expect("it lands");
    let made = turn.change.events[from..].iter();
    let made = made.filter_map(|event| match &event.payload {
        ClaimEvent::FieldWritten {
            subject,
            key,
            write: FieldValue::Set(number),
            ..
        } if key.0 == GENERATION => Some((subject.0.clone(), number.clone())),
        _ => None,
    });
    (done, made.collect())
}

fn over_the_requests(act: impl FnOnce(&mut Turn<'_>)) {
    let state = state_of(&[ALPHA, BETA, GAMMA].map(|handle| Thing {
        handle,
        ..Thing::default()
    }));
    let at = Timestamp::from_second(1_800_000_000).expect("a moment");
    tried(&state, Actor::Operator, at, |turn| {
        act(turn);
        Ok(())
    })
    .expect("the turn is whole");
}

fn one(thing: &str, number: &str) -> Vec<(String, String)> {
    vec![(thing.into(), number.into())]
}

#[test]
fn a_changed_spec_takes_the_next_number_and_nothing_else_does() {
    over_the_requests(|turn| {
        let mut say =
            |thing, key, value| numbers(turn, |turn| says(thing, key, value).captured(turn));
        assert_eq!(say(ALPHA, DESIRED, "running").1, one(ALPHA, "1"));
        assert_eq!(say(ALPHA, DESIRED, "running").1, [], "the spec sent again");
        assert_eq!(say(ALPHA, "remark", "hello").1, [], "no key of the spec");
        assert_eq!(say(GAMMA, DESIRED, "running").1, [], "no request");
        let (stopped, made) = say(ALPHA, DESIRED, "stopped");
        assert_eq!(made, one(ALPHA, "2"));

        // Taken back, the spec is the one before it, and the number stands on a claim that stays.
        let address = turn.fact(&stopped).expect("it reads").address();
        let away = build_fact_patch().with_status(Some(FactStatus::Archived));
        let (_, made) = numbers(turn, |turn| turn.edit(&address, away));
        assert_eq!(made, one(ALPHA, "3"));
        let held = turn.now.fields(&object(ALPHA), &[]);
        assert_eq!(held.get(GENERATION).map(String::as_str), Some("3"));
        assert_eq!(held.get(DESIRED).map(String::as_str), Some("running"));

        // The number that went with the claim is not given again.
        let (_, made) = numbers(turn, |turn| says(ALPHA, DESIRED, "stopped").captured(turn));
        assert_eq!(made, one(ALPHA, "4"));
    });
}

/// **One act numbers each request it changes**, once, whatever it wrote on it, and knows one that it
/// makes by its handle and not by its display name.
#[test]
fn an_act_numbers_every_request_it_changes_once() {
    over_the_requests(|turn| {
        let (_, made) = numbers(turn, |turn| {
            turn.numbered(|turn| {
                turn.lay(
                    Voice::Caller,
                    &EntityId(ALPHA.into()),
                    None,
                    says(ALPHA, DESIRED, "running").said(),
                )?;
                turn.lay(
                    Voice::Caller,
                    &EntityId(BETA.into()),
                    None,
                    says(BETA, DESIRED, "running").said(),
                )?;
                turn.lay(
                    Voice::Caller,
                    &EntityId(ALPHA.into()),
                    None,
                    says(ALPHA, MODEL, "model-a").said(),
                )
            })
        });
        assert_eq!(made, [one(ALPHA, "1"), one(BETA, "1")].concat());
        let (_, made) = numbers(turn, |turn| {
            turn.admit(vec![
                ClaimEvent::ObjectCreated {
                    object: object("k5"),
                    body: body("bot-request", "Gamma, a request"),
                },
                ClaimEvent::AddressBound {
                    object: object("k5"),
                    address: "bot-request:gamma".into(),
                },
            ]);
            says("bot-request:gamma", DESIRED, "running").captured(turn)
        });
        assert_eq!(made, one("k5", "1"));
    });
}

/// **A merge numbers the request that stays when its spec is another one after it**: one past the
/// highest on either side. The places the merge gives the writes decide which is newest.
#[test]
fn a_merge_numbers_a_request_only_when_its_spec_changed() {
    for (stays, goes, ordinal, expected) in [
        ("running", "stopped", 3, one(ALPHA, "2")),
        ("running", "running", 3, Vec::new()),
        ("running", "stopped", 0, Vec::new()),
    ] {
        over_the_requests(|turn| {
            let say = |thing, value| says(thing, DESIRED, value);
            say(ALPHA, stays).captured(turn).expect("it lands");
            let moved = say(BETA, goes).captured(turn).expect("it lands");
            let mut account = turn
                .now
                .record(&moved)
                .map(|held| held.claim.clone())
                .expect("it stands");
            (account.home, account.label) = (object(ALPHA), "f8".into());
            let write = |key: &str| MovedWrite {
                record: moved.clone(),
                key: KeyId(key.into()),
                from_ordinal: 1,
                ordinal,
            };
            let (_, made) = numbers(turn, |turn| {
                turn.numbered(|turn| {
                    turn.admit(vec![
                        ClaimEvent::RecordCreated {
                            record: RecordId("account".into()),
                            claim: account,
                        },
                        ClaimEvent::ObjectsMerged {
                            folded: object(BETA),
                            survivor: object(ALPHA),
                            records: vec![MovedRecord {
                                record: moved.clone(),
                                label: "f9".into(),
                            }],
                            writes: vec![write(DESIRED), write(GENERATION)],
                        },
                    ]);
                    Ok(())
                })
            });
            assert_eq!(made, expected, "{stays} and {goes} at {ordinal}");
        });
    }
}
