use super::*;
use jojobot_adapters::search::{IndexedMailboxes, Retrieval};

use jojobot_domain::session::testing::InMemorySessions;
use jojobot_domain::teaching::testing::InMemoryTeachings;
use serde_json::json;

async fn room() -> Jojobot {
    let served = crate::harness::Served::of(crate::harness::served(&crate::provisions()));
    let memory = served.indexed().await;
    let index = memory.index();
    let boxes = served.mail.clone();
    let mail = Arc::new(IndexedMailboxes::new(boxes.clone(), index.clone()));
    let handler = Jojobot::new(
        served.ports(),
        Arc::new(Retrieval::new(index, vec![memory, mail])),
        boxes,
        Arc::new(InMemorySessions::new()),
        Arc::new(InMemoryTeachings::new()),
        Arc::new(sid::SessionRegistry::new()),
    );
    crate::seed::ensure_default_identity(&handler.writes, &handler.reads, &handler.mailboxes).await;
    assert!(
        handler
            .reads
            .list_entities(Some(EntityKind::BOT))
            .await
            .expect("bots")
            .iter()
            .any(|bot| bot.id.as_str() == "bot:assistant")
    );
    handler
}

#[tokio::test]
async fn room_harness_reads_mail_without_an_account_or_a_state_change() {
    let handler = room().await;
    let bot = EntityId("bot:assistant".into());
    handler
        .mailboxes
        .create_mailbox(&MailboxName("assistant".into()), &bot, None)
        .await
        .expect("box");
    handler
        .mailboxes
        .post_message(NewMessage {
            mailbox: MailboxName("assistant".into()),
            body: "a room brief".into(),
            subject: Some("the room's goal".into()),
            sender: "bot:assistant".into(),
            sent_at: handler.clock.now(),
            in_reply_to: None,
            supersedes: None,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
        })
        .await
        .expect("message");
    let before = handler.mailboxes.scan_messages().await.expect("mail");
    let grader = Harness::new(handler.clone());
    let read = grader
        .read(
            "search",
            json!({"query":"*", "include_mail":true,"limit":200}),
        )
        .await
        .expect("read");
    assert!(
        read["results"]
            .as_array()
            .expect("results")
            .iter()
            .any(|hit| hit["hit"] == "message"),
        "{read}"
    );
    assert_eq!(
        handler.mailboxes.scan_messages().await.expect("mail"),
        before
    );
    assert!(
        handler
            .sessions
            .all_summaries()
            .await
            .expect("runs")
            .is_empty()
    );
}

#[tokio::test]
async fn room_harness_reads_preserve_the_occupants_boot_both_ways() {
    let handler = room().await;
    let grader = Harness::new(handler.clone());
    let bot = EntityId("bot:assistant".into());
    let held_names = || {
        handler
            .registry
            .held_runs_of(&bot)
            .into_iter()
            .map(|run| run.name)
            .collect::<Vec<_>>()
    };
    let before = handler.sessions.all_summaries().await.expect("runs");
    assert!(held_names().is_empty());
    grader
        .read("start_here", json!({"bot":"assistant", "brief":true}))
        .await
        .expect("snapshot");
    assert!(
        held_names().is_empty(),
        "the grader minted a run before the occupant booted"
    );
    assert_eq!(
        handler.sessions.all_summaries().await.expect("runs"),
        before
    );
    let boot = body(
        handler
            .start_here(Parameters(
                decode(json!({"bot":"assistant", "brief":true})).unwrap(),
            ))
            .await
            .unwrap(),
    )
    .unwrap();
    let key = boot["session"]["sid"]
        .as_str()
        .unwrap_or_else(|| panic!("the occupant could not boot: {boot}"));
    let args = json!({"bot":"assistant", "sid":key, "brief":true});
    let mut expected = body(
        handler
            .start_here(Parameters(decode(args.clone()).unwrap()))
            .await
            .unwrap(),
    )
    .unwrap();
    let held_before = held_names();
    grader
        .read("start_here", json!({"bot":"assistant", "brief":true}))
        .await
        .expect("snapshot");
    assert_eq!(
        held_names(),
        held_before,
        "the grader changed a booted occupant's runs"
    );
    let mut after = body(
        handler
            .start_here(Parameters(decode(args).unwrap()))
            .await
            .unwrap(),
    )
    .unwrap();
    // A boot deliberately draws a new name and key. Nothing else is omitted.
    for answer in [&mut expected, &mut after] {
        for key in ["sid", "run"] {
            assert!(answer["session"][key].is_string(), "{answer}");
            answer["session"][key] = json!("drawn at this boot");
        }
    }
    assert_eq!(after, expected);
}

#[tokio::test]
async fn room_harness_seed_keeps_the_scenario_author_and_opens_no_harness_run() {
    let handler = room().await;
    let grader = Harness::new(handler.clone());
    grader.seed("bot:assistant", vec![
        SeedWrite::AsTheOccupant("add_entity".into(), json!({
            "kind":"person", "handle":"milhouse", "name":"Milhouse", "source":"the room"
        })),
        SeedWrite::AsTheOccupant("capture".into(), json!({
            "subject":"person:milhouse", "content":"Milhouse prefers blue", "provenance":"testimony", "sets":{"colour":"blue"}
        })),
        SeedWrite::AsTheOccupant("post_message".into(), json!({
            "to":"assistant", "subject":"the room's goal", "body":"Find the colour Milhouse prefers"
        })),
    ]).await.expect("furnished");
    let facts = handler
        .reads
        .recall(&EntityId("person:milhouse".into()))
        .await
        .expect("facts");
    assert_eq!(facts.len(), 1);
    assert_eq!(
        handler
            .reads
            .fields(&EntityId("person:milhouse".into()))
            .await
            .expect("fields")["colour"],
        "blue"
    );
    let history = handler
        .reads
        .claim_history(&facts[0].address())
        .await
        .expect("history");
    assert_eq!(
        history
            .last()
            .expect("the seed write")
            .bot
            .as_ref()
            .map(EntityId::as_str),
        Some("bot:assistant")
    );
    assert!(history.iter().all(|write| write.session.is_none()));
    let mail = handler.mailboxes.scan_messages().await.expect("mail");
    assert_eq!(mail.len(), 1);
    assert_eq!(mail[0].sender, "bot:assistant");
    let events = handler
        .mailboxes
        .message_history(&mail[0].id)
        .await
        .expect("mail history");
    // A message nobody has handled has no events yet, so the check below is empty
    // by nature; what holds the seeded message to no run is its own record.
    assert!(mail[0].posted_by_session.is_none(), "{:?}", mail[0]);
    assert!(events.iter().all(|event| event.by_session.is_none()));
    assert!(
        handler
            .registry
            .held_runs_of(&EntityId("bot:assistant".into()))
            .is_empty()
    );
    assert!(
        handler
            .sessions
            .all_summaries()
            .await
            .expect("runs")
            .is_empty()
    );
}

#[tokio::test]
async fn room_harness_seed_obeys_the_write_guard_for_engine_owned_keys() {
    let handler = room().await;
    let grader = Harness::new(handler.clone());
    grader
        .seed(
            "bot:assistant",
            vec![SeedWrite::AsTheOccupant(
                "add_entity".into(),
                json!({"kind":"person", "handle":"milhouse", "name":"Milhouse", "source":"the room"}),
            )],
        )
        .await
        .expect("person furnished");
    grader
        .seed(
            "bot:assistant",
            vec![SeedWrite::AsTheOccupant(
                "capture".into(),
                json!({"subject":"person:milhouse", "content":"Milhouse was reviewed",
                    "sets":{"defragged_at":"2026-01-01T00:00:00Z"}}),
            )],
        )
        .await
        .expect("the copied stamp is dropped, as on a served capture");
    let facts = handler
        .reads
        .recall(&EntityId("person:milhouse".into()))
        .await
        .unwrap();
    assert_eq!(facts.len(), 1);
    assert_eq!(
        facts[0].content, "Milhouse was reviewed",
        "dropping a copied key must keep the ordinary claim"
    );
    assert!(!facts[0].fields.contains_key("defragged_at"));
    assert!(
        !handler
            .reads
            .fields(&EntityId("person:milhouse".into()))
            .await
            .unwrap()
            .contains_key("defragged_at")
    );
    grader
        .seed(
            "bot:assistant",
            vec![SeedWrite::AsTheOccupant(
                "capture".into(),
                json!({"subject":"person:milhouse", "content":"Milhouse prefers blue",
                    "sets":{"colour":"blue"}}),
            )],
        )
        .await
        .expect("ordinary setting accepted");
    let fields = handler
        .reads
        .fields(&EntityId("person:milhouse".into()))
        .await
        .unwrap();
    assert_eq!(fields["colour"], "blue");
    assert!(!fields.contains_key("defragged_at"));
}

#[tokio::test]
async fn room_harness_notices_resume_from_a_cursor_without_a_participant() {
    let handler = room().await;
    let grader = Harness::new(handler.clone());
    grader
        .seed(
            "bot:assistant",
            vec![SeedWrite::AsTheOccupant(
                "add_entity".into(),
                json!({
                    "kind":"person", "handle":"milhouse", "name":"Milhouse", "source":"the room"
                }),
            )],
        )
        .await
        .expect("furnished");
    let first = grader.changes(Value::Null).await.expect("initial position");
    assert_eq!(first["notices"], json!([]));
    grader.seed("bot:assistant", vec![SeedWrite::AsTheOccupant("capture".into(), json!({
        "subject":"person:milhouse", "content":"Milhouse prefers blue", "sets":{"colour":"blue"}
    }))]).await.expect("a scenario write");
    let changed = grader
        .changes(first["position"].clone())
        .await
        .expect("notices");
    assert!(
        changed["notices"]
            .as_array()
            .expect("notices")
            .iter()
            .any(|notice| notice["handle"] == "person:milhouse"
                && notice["claims_new"] == json!(["person:milhouse#f1"])),
        "{changed}"
    );
    let unchanged = grader
        .changes(changed["position"].clone())
        .await
        .expect("next position");
    assert_eq!(unchanged["notices"], json!([]));
    assert!(
        handler
            .registry
            .held_runs_of(&EntityId("bot:assistant".into()))
            .is_empty()
    );
    assert!(
        handler
            .sessions
            .all_summaries()
            .await
            .expect("runs")
            .is_empty()
    );
}

#[tokio::test]
async fn room_harness_creation_keeps_the_served_first_claim_writer() {
    let handler = room().await;
    let sid = crate::harness::as_bot(&handler, "assistant");
    let mut args = json!({"kind":"thread", "handle":"alpha", "name":"Alpha",
        "source":"the room", "sets":{"colour":"blue"}, "sid":sid});
    let created = body(
        handler
            .add_entity(Parameters(decode(args.clone()).unwrap()))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_ne!(created["status"], "blocked", "{created}");
    let thread = EntityId("thread:alpha".into());
    let claim = handler.reads.recall(&thread).await.unwrap().remove(0);
    let history = handler.reads.claim_history(&claim.address()).await.unwrap();
    assert!(history[0].session.is_some());
    assert_eq!(
        history[0].bot, None,
        "served creation keeps the writer on its run"
    );
    let mut without_run = handler.clone();
    without_run.sessions = Arc::new(InMemorySessions::new());
    assert!(
        without_run
            .record_writers(&thread)
            .await
            .unwrap()
            .is_empty(),
        "a run no session row answers to cannot supply a fill writer"
    );

    args.as_object_mut().unwrap().remove("sid");
    args["handle"] = json!("beta");
    args["name"] = json!("Beta");
    Harness::new(handler.clone())
        .seed(
            "assistant",
            vec![SeedWrite::AsTheOccupant("add_entity".into(), args)],
        )
        .await
        .unwrap();
    assert_eq!(
        handler
            .record_writers(&EntityId("thread:beta".into()))
            .await
            .unwrap(),
        vec![EntityId("bot:assistant".into())],
        "scenario writes have an author without a run"
    );
}

/// A run of the assistant on the sessions log that says which day it began on, as a boot of a
/// run with a stated day leaves it.
async fn seed_run_on(
    handler: &crate::Jojobot,
    name: &str,
    day: jiff::civil::Date,
    began: jiff::Timestamp,
) -> jojobot_domain::log::RunId {
    use jojobot_domain::log::sessions::{Started, prepare_start};
    use jojobot_domain::log::{LogError, RunId, SessionCardId, command::Prepared};
    let name = name.to_string();
    handler
        .session_log
        .execute(
            None,
            began,
            jojobot_domain::log::projection::Member::Sessions,
            move |view| {
                let owner = view
                    .claims
                    .resolve("bot:assistant")
                    .cloned()
                    .ok_or_else(|| LogError::Refused("the world holds no bot:assistant".into()))?;
                let prepared = prepare_start(
                    view.sessions,
                    Started {
                        run: RunId(name.clone()),
                        card: SessionCardId(name.clone()),
                        bot: owner,
                        focus: name,
                        started_at: began,
                        timezone: None,
                        started_on: Some(day),
                    },
                )
                .map_err(|e| LogError::Refused(e.to_string()))?;
                Ok::<_, LogError>(Prepared {
                    events: prepared.events,
                    answer: (prepared.answer, "seeded run".to_string()),
                })
            },
        )
        .await
        .expect("the run is seeded")
}

#[tokio::test]
async fn room_harness_resume_choices_match_a_boot_on_its_stated_day_without_writing() {
    use jojobot_domain::session::SessionState;
    let mut offered = Vec::new();
    for today in [None, Some("2026-06-02"), Some("2026-06-04")] {
        let handler = room().await.on_clock(jojobot_domain::clock::Clock::stating(
            "2026-06-03".parse().unwrap(),
        ));
        for (name, day, abandoned, hours) in [
            ("sa01", "2026-06-01", false, 1),
            ("sb01", "2026-06-02", false, 2),
            ("sc01", "2026-06-01", true, 3),
            ("sd01", "2026-06-01", true, 4),
        ] {
            let began = handler.clock.now() - jiff::SignedDuration::from_hours(hours);
            let run = seed_run_on(&handler, name, day.parse().unwrap(), began).await;
            if abandoned {
                crate::session::testing::close_seeded(
                    &handler,
                    &run,
                    SessionState::Abandoned,
                    handler.clock.now(),
                )
                .await;
            }
        }
        let before = crate::session::probes::all_runs(&handler);
        let held = handler
            .registry
            .held_runs_of(&EntityId("bot:assistant".into()));
        let args = json!({"bot":"assistant", "brief":true, "today":today});
        let observed = Harness::new(handler.clone())
            .read("start_here", args.clone())
            .await
            .unwrap();
        assert_eq!(crate::session::probes::all_runs(&handler), before);
        assert_eq!(
            handler
                .registry
                .held_runs_of(&EntityId("bot:assistant".into()))
                .len(),
            held.len()
        );
        let boot = body(
            handler
                .start_here(Parameters(decode(args).unwrap()))
                .await
                .unwrap(),
        )
        .unwrap();
        assert!(boot["session"]["choices"].is_array(), "{boot}");
        assert_eq!(
            observed["session"]["choices"], boot["session"]["choices"],
            "today={today:?}"
        );
        offered.push(boot["session"]["choices"].clone());
    }
    // The stated day moves what is offered, and something is offered: two
    // empty lists, or the same list for every day, would pass the equality above.
    assert!(
        offered
            .iter()
            .all(|choices| !choices.as_array().unwrap().is_empty()),
        "{offered:?}"
    );
    assert!(
        offered.windows(2).any(|pair| pair[0] != pair[1]),
        "the stated day changed nothing: {offered:?}"
    );
}

/// **A grader has no session and writes nothing.** A read that carries a `sid`
/// is turned back, and so is every verb that is not a room observation, the
/// write verbs among them; none of the refusals changes the room. **Paired
/// with the observations a grader may make**, which answer, so a route that
/// refused everything would not pass.
#[tokio::test]
async fn room_harness_refuses_a_session_and_every_verb_that_is_not_an_observation() {
    let handler = room().await;
    let grader = Harness::new(handler.clone());
    let things = || async {
        handler
            .reads
            .list_entities(None)
            .await
            .expect("things")
            .len()
    };
    let before = things().await;
    for (verb, arguments) in [
        (
            "recall",
            json!({"subject": "bot:assistant", "sid": "sk-abc"}),
        ),
        ("ping", json!({"sid": "sk-abc"})),
        (
            "set_charter",
            json!({"bot": "bot:assistant", "prose": "a charter"}),
        ),
        (
            "capture",
            json!({"subject": "bot:assistant", "content": "a claim"}),
        ),
        (
            "add_entity",
            json!({"kind": "thing", "handle": "thing:kettle", "name": "Kettle"}),
        ),
        ("journal", json!({"entry": "a beat"})),
        ("post_message", json!({"to": "assistant", "body": "a note"})),
    ] {
        assert!(
            grader.read(verb, arguments).await.is_err(),
            "{verb} was served to a grader"
        );
    }
    assert_eq!(things().await, before, "a refused read changed the room");
    for (verb, arguments) in [
        ("ping", json!({})),
        ("recall", json!({"subject": "bot:assistant"})),
        ("list_entities", json!({})),
        ("search", json!({"query": "assistant"})),
    ] {
        assert!(
            grader.read(verb, arguments).await.is_ok(),
            "{verb} is a room observation and was refused"
        );
    }
}
