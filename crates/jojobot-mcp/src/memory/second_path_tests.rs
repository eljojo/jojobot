//! **What making and editing a thing still holds now that one path does both.**
//! Every case goes through the served calls. The cases about a folded thing, an
//! app's creation and an id the former writer left in parts also run over the
//! real store.

use std::collections::BTreeMap;
use std::sync::Arc;

use jojobot_domain::app::{AppPrincipal, AppStamp};
use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::Reads;
use jojobot_domain::memory::{EntityId, FactStatus, NewEntity};
use jojobot_domain::request;
use jojobot_domain::testing::*;
use serde_json::{Value, json};

use super::testing::*;
use super::*;
use crate::app_ops::{Call, Registry};
use crate::harness::*;

/// The handler a case runs on, and what keeps its real store up.
struct World {
    jojobot: Jojobot,
    _store: Option<(
        jojobot_adapters::dolt::Dolt,
        jojobot_adapters::testing::Scratch,
    )>,
}

fn in_memory() -> World {
    let (jojobot, served) = handler_staged();
    World {
        jojobot: jojobot.with_requests(served.requests()),
        _store: None,
    }
}

async fn real_store(name: &str) -> World {
    let scratch = jojobot_adapters::testing::Scratch::new(name);
    let store =
        jojobot_adapters::dolt::Dolt::start(&scratch.0, jojobot_adapters::testing::free_port())
            .await
            .expect("the real store comes up");
    jojobot_adapters::dolt::migrate::run(store.pool())
        .await
        .expect("the schema");
    let world =
        jojobot_adapters::testing::TestStore::knowing(store.pool(), crate::provisions()).await;
    let requests = Arc::new(
        jojobot_domain::request::Ledger::over_log(world.writer().family_port(), Clock::Real)
            .serialised_by(world.writer().serial()),
    );
    let mail = Arc::new(
        jojobot_domain::log::mail::Mail::over_log(world.writer().family_port(), Clock::Real)
            .serialised_by(world.writer().serial()),
    );
    let jojobot = Jojobot::new(
        crate::MemoryPorts {
            reads: world.reads.clone(),
            writes: world.writes.clone(),
            sessions: world.mail.sessions(),
            counting: Arc::new(jojobot_adapters::counting::Counting::new(
                world.mail.sessions(),
                Clock::Real,
            )),
        },
        Arc::new(SpySearch::default()),
        mail,
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        seeded_registry(),
    )
    .with_requests(requests);
    World {
        jojobot,
        _store: Some((store, scratch)),
    }
}

impl World {
    async fn say(&self, verb: &str, arguments: Value) -> Value {
        json_of(
            &self
                .jojobot
                .call(verb, arguments)
                .await
                .expect("the verb answers"),
        )
    }

    /// The call as the dispatch runs it when it names a `request_id`, the refusal at the door
    /// included.
    async fn under_id(&self, verb: &str, arguments: Value) -> Value {
        match self.request_begins(verb, &arguments).await {
            crate::request::Begun::Fresh(scope, _flight) => {
                request::within(scope, self.say(verb, arguments)).await
            }
            crate::request::Begun::Refused(answer) => json_of(&answer),
            _ => panic!("the id can run"),
        }
    }

    async fn request_begins(&self, verb: &str, arguments: &Value) -> crate::request::Begun {
        let params = rmcp::model::CallToolRequestParams::new(verb.to_string())
            .with_arguments(arguments.as_object().expect("arguments").clone());
        let sid = arguments["sid"].as_str().expect("a sid");
        self.jojobot
            .begin_request(&params, &self.jojobot.call_context(Some(sid), verb, false))
            .await
    }

    async fn begin(&self, verb: &str, arguments: &Value) -> Arc<request::Scope> {
        match self.request_begins(verb, arguments).await {
            crate::request::Begun::Fresh(scope, _flight) => scope,
            _ => panic!("the id can run"),
        }
    }

    /// Make the thing. The real store holds no run for the fixture key, so it takes the thing
    /// from the write handle.
    async fn ensure(&self, thing: &str) {
        match self._store {
            None => ensure(&self.jojobot, thing).await,
            Some(_) => {
                let id = EntityId(thing.into());
                let name = id.slug().to_string();
                self.jojobot
                    .writes
                    .add_entity(NewEntity::new(id, name, "fixture"))
                    .await
                    .expect("the store takes it")
                    .written()
                    .expect("the thing is made");
            }
        }
    }

    /// A key of a run of `bot`. The store in memory notes it, and the real one boots for it.
    async fn key_of(&self, bot: &str) -> String {
        match self._store {
            None => writing_as_bot(&self.jojobot, bot),
            Some(_) => {
                let name = bot.strip_prefix("bot:").expect("a bot's handle");
                crate::harness::booted(&self.jojobot, name).await
            }
        }
    }

    /// Everything the thing holds, read from the State.
    fn held(&self, thing: &str) -> BTreeMap<String, String> {
        self.jojobot
            .reads
            .at(|state| Reads::fields_from(state, &EntityId(thing.into())))
            .expect("the State")
            .expect("the thing is held")
    }

    fn claims(&self, thing: &str) -> Vec<String> {
        self.jojobot
            .reads
            .recall(&EntityId(thing.into()))
            .expect("the thing reads")
            .into_iter()
            .filter(|fact| fact.status == FactStatus::Active)
            .map(|fact| fact.content)
            .collect()
    }
}

/// `thing:alpha` folded into `thing:beta`.
async fn folded(world: &World) -> String {
    world.ensure("bot:otto").await;
    world.ensure("bot:defrag").await;
    world.ensure("thing:alpha").await;
    world.ensure("thing:beta").await;
    let sid = world.key_of("bot:otto").await;
    let merged = world
        .say(
            "merge_entities",
            json!({"duplicate": "thing:alpha", "survivor": "thing:beta", "sid": sid}),
        )
        .await;
    assert_ne!(merged["status"], "blocked", "{merged}");
    sid
}

async fn a_set_on_a_folded_thing_is_refused(world: World) {
    let sid = folded(&world).await;
    let before = world.claims("thing:beta");
    let answer = world
        .say(
            "update_entity",
            json!({"handle": "thing:alpha", "sets": {"fresh": "1"}, "sid": sid}),
        )
        .await;
    assert_eq!(answer["status"], "blocked", "{answer}");
    assert_eq!(world.held("thing:beta").get("fresh"), None, "{answer}");
    assert_eq!(world.claims("thing:beta"), before, "{answer}");
}

#[tokio::test]
async fn c1_a_set_on_a_folded_thing_is_refused() {
    a_set_on_a_folded_thing_is_refused(in_memory()).await;
}

#[tokio::test]
async fn c1_a_set_on_a_folded_thing_is_refused_over_the_real_store() {
    a_set_on_a_folded_thing_is_refused(real_store("second-path-folded").await).await;
}

#[tokio::test]
async fn c1_a_first_review_of_a_folded_thing_is_refused() {
    let world = in_memory();
    folded(&world).await;
    let sid = writing_as_bot(&world.jojobot, "bot:defrag");
    let answer = world
        .say(
            "update_entity",
            json!({"handle": "thing:alpha", "reviewed": true, "sid": sid}),
        )
        .await;
    assert_eq!(answer["status"], "blocked", "{answer}");
    assert_eq!(world.held("thing:beta").get("defragged_at"), None);
}

#[tokio::test]
async fn c1_a_list_that_names_a_folded_thing_is_refused() {
    let world = in_memory();
    folded(&world).await;
    let sid = writing_as_bot(&world.jojobot, "bot:defrag");
    let answer = world
        .say(
            "update_entity",
            json!({"handle": "thing:alpha", "reviewed": true, "sid": sid}),
        )
        .await;
    assert_eq!(answer["status"], "blocked", "{answer}");
    let listed = world
        .say(
            "update_entity",
            json!({"handle": "thing:alpha,thing:beta", "reviewed": true, "sid": sid}),
        )
        .await;
    assert_eq!(listed["status"], "blocked", "{listed}");
}

async fn an_apps_creation_with_only_a_label_is_refused(world: World) {
    let spec = serde_json::from_value(json!({
        "name": "alpha", "operations": [
            {"operation": "add_entity", "kinds": ["thing"], "keys": ["settings_record"]}
        ]
    }))
    .expect("a spec");
    let app = AppPrincipal::from_spec(&spec, &"a".repeat(64)).expect("a grant");
    let registry = Registry::shipped();
    let answer = registry
        .get("add_entity")
        .expect("the operation")
        .run(Call {
            handler: world.jojobot.clone(),
            app,
            stamp: AppStamp {
                app: "alpha".into(),
                grant: "add_entity".into(),
                received_at: "2026-09-01T00:00:00Z".into(),
            },
            body: json!({"kind": "thing", "handle": "gamma", "name": "Gamma",
                "source": "fixture", "sets": {"settings_record": "true"}}),
        })
        .await;
    assert!(
        matches!(answer, crate::app_ops::Answer::Refused(_)),
        "{answer:?}"
    );
    let made = world.jojobot.reads.list_entities(None).expect("the roster");
    assert!(
        !made.iter().any(|thing| thing.id.as_str() == "thing:gamma"),
        "{answer:?}"
    );
}

#[tokio::test]
async fn c2_an_apps_creation_with_only_a_label_is_refused() {
    an_apps_creation_with_only_a_label_is_refused(in_memory()).await;
}

#[tokio::test]
async fn c2_an_apps_creation_with_only_a_label_is_refused_over_the_real_store() {
    an_apps_creation_with_only_a_label_is_refused(real_store("second-path-app").await).await;
}

async fn an_old_bot_creation_sent_again_is_refused(world: World) {
    world.ensure("bot:otto").await;
    let sid = world.key_of("bot:otto").await;
    let arguments = json!({"kind": "bot", "handle": "sigma", "name": "Sigma",
        "source": "fixture", "request_id": "make-sigma", "sid": sid});
    // The former writer landed the entity part and stopped before the box.
    let scope = world.begin("add_entity", &arguments).await;
    let landed = request::within(
        scope,
        request::armed_part(
            "entity",
            None,
            world.jojobot.writes.add_entity(NewEntity::new(
                EntityId("bot:sigma".into()),
                "Sigma",
                "fixture",
            )),
        ),
    )
    .await;
    assert!(landed.is_ok(), "{landed:?}");

    let again = world.under_id("add_entity", arguments).await;
    assert_eq!(again["status"], "blocked", "{again}");
}

#[tokio::test]
async fn c3_an_old_bot_creation_sent_again_is_refused() {
    an_old_bot_creation_sent_again_is_refused(in_memory()).await;
}

#[tokio::test]
async fn c3_an_old_bot_creation_sent_again_is_refused_over_the_real_store() {
    an_old_bot_creation_sent_again_is_refused(real_store("second-path-box").await).await;
}

async fn an_old_cut_list_sent_again_is_refused(world: World) {
    for thing in ["bot:otto", "bot:defrag", "thing:alpha", "thing:beta"] {
        world.ensure(thing).await;
    }
    let sid = world.key_of("bot:defrag").await;
    let arguments = json!({"handle": "thing:alpha,thing:beta", "reviewed": true,
        "request_id": "review-two", "sid": sid});
    // The former writer marked the first thing as the part `mark-0` and stopped.
    let scope = world.begin("update_entity", &arguments).await;
    let marked = request::within(
        scope,
        request::armed_part(
            "mark-0",
            None,
            world.jojobot.writes.capture(build_new_fact(
                EntityId("thing:alpha".into()),
                "a mark the former writer stored",
                "2026-08-10".parse().expect("a day"),
            )),
        ),
    )
    .await;
    assert!(marked.is_ok(), "{marked:?}");
    let alpha = world.claims("thing:alpha");

    let again = world.under_id("update_entity", arguments).await;
    assert_eq!(again["status"], "blocked", "{again}");
    assert!(
        !world.held("thing:beta").contains_key("defragged_at"),
        "nothing more is marked: {again}"
    );
    assert_eq!(world.claims("thing:alpha"), alpha, "marked once: {again}");
}

#[tokio::test]
async fn c5_an_old_cut_list_sent_again_is_refused() {
    an_old_cut_list_sent_again_is_refused(in_memory()).await;
}

#[tokio::test]
async fn c5_an_old_cut_list_sent_again_is_refused_over_the_real_store() {
    an_old_cut_list_sent_again_is_refused(real_store("second-path-list").await).await;
}

#[tokio::test]
async fn c6_a_review_beside_a_copied_stamp_marks_the_thing() {
    let world = in_memory();
    for thing in ["bot:defrag", "thing:alpha"] {
        ensure(&world.jojobot, thing).await;
    }
    let sid = writing_as_bot(&world.jojobot, "bot:defrag");
    let answer = world
        .say(
            "update_entity",
            json!({"handle": "thing:alpha", "reviewed": true,
                "sets": {"defragged_at": "2020-01-01T00:00:00Z"}, "sid": sid}),
        )
        .await;
    assert_ne!(answer["status"], "blocked", "{answer}");
    assert!(
        world.held("thing:alpha").contains_key("defragged_at"),
        "{answer}"
    );
}

/// The refusal offers only the verbs that take the override.
fn sends_to_a_verb_with_an_override(answer: &Value, asked: &str) {
    assert_eq!(answer["status"], "blocked", "{answer}");
    let how = answer["how_to_proceed"].as_str().unwrap_or_default();
    assert!(how.contains("update_fact"), "{answer}");
    assert!(!how.contains(&format!("re-call {asked}")), "{answer}");
}

#[tokio::test]
async fn c7_an_edit_or_a_creation_that_finishes_unmet_work_sends_to_a_verb_that_can() {
    let world = in_memory();
    for thing in ["bot:otto", "work:sigma", "work:gamma"] {
        ensure(&world.jojobot, thing).await;
    }
    let sid = writing_as(&world.jojobot);
    let needs = world
        .say(
            "update_entity",
            json!({"handle": "work:gamma", "sets": {"depends_on": "work:sigma"}, "sid": sid}),
        )
        .await;
    assert_ne!(needs["status"], "blocked", "{needs}");
    let edited = world
        .say(
            "update_entity",
            json!({"handle": "work:gamma", "sets": {"status": "done"}, "sid": sid}),
        )
        .await;
    sends_to_a_verb_with_an_override(&edited, "update_entity");
    let made = world
        .say(
            "add_entity",
            json!({"kind": "work", "handle": "phi", "name": "Phi", "source": "fixture",
                "sets": {"depends_on": "work:sigma", "status": "done"}, "sid": sid}),
        )
        .await;
    sends_to_a_verb_with_an_override(&made, "add_entity");
}

#[tokio::test]
async fn c8_a_journal_over_damaged_linked_data_leaves_working_on_as_it_was() {
    let (jojobot, served) = handler_staged();
    let world = World {
        jojobot,
        _store: None,
    };
    make_bot(&world.jojobot, "otto").await;
    crate::session::testing::seed_run(
        &world.jojobot,
        "otto",
        TEST_RUN,
        "the fixture run",
        jiff::Timestamp::now(),
    )
    .await;
    for thing in ["work:gamma", "work:sigma"] {
        ensure(&world.jojobot, thing).await;
    }
    let sid = writing_as(&world.jojobot);
    let first = world
        .say(
            "journal",
            json!({"entry": "on gamma", "working_on": "work:gamma", "sid": sid}),
        )
        .await;
    assert_ne!(first["status"], "blocked", "{first}");
    assert_eq!(world.held("bot:otto")["working_on"], "work:gamma");

    served.damage_the_merge_chain_of("work:gamma");
    let second = world
        .say(
            "journal",
            json!({"entry": "on sigma", "working_on": "work:sigma", "sid": sid}),
        )
        .await;
    let held = world
        .jojobot
        .reads
        .at(|state| Reads::fields_from(state, &EntityId("bot:otto".into())))
        .expect("the State");
    let holds = held.as_ref().ok().and_then(|held| held.get("working_on"));
    assert_ne!(
        holds.map(String::as_str),
        Some("work:sigma"),
        "{second} {held:?}"
    );
}

#[tokio::test]
async fn c9_a_merge_into_a_thing_with_an_edge_to_damaged_data_is_refused() {
    let (jojobot, served) = handler_staged();
    let world = World {
        jojobot,
        _store: None,
    };
    for thing in ["bot:otto", "thing:alpha", "thing:beta", "thing:gamma"] {
        ensure(&world.jojobot, thing).await;
    }
    let sid = writing_as(&world.jojobot);
    let linked = world
        .say(
            "capture",
            json!({"subject": "thing:alpha", "content": "beside it", "shape": "connection", "object": "thing:gamma", "sid": sid}),
        )
        .await;
    assert_ne!(linked["status"], "blocked", "{linked}");
    served.damage_the_merge_chain_of("thing:gamma");
    let merged = json_of(&match world
        .jojobot
        .call(
            "merge_entities",
            json!({"duplicate": "thing:beta", "survivor": "thing:alpha", "sid": sid}),
        )
        .await
    {
        Ok(answer) => answer,
        Err(failed) => {
            println!("refused as a failure: {}", failed.message);
            return;
        }
    });
    assert_eq!(merged["status"], "blocked", "{merged}");
}

#[tokio::test]
async fn c9_a_merge_into_a_thing_with_a_link_to_damaged_data_is_refused() {
    let (jojobot, served) = handler_staged();
    let world = World {
        jojobot,
        _store: None,
    };
    for thing in ["bot:otto", "thing:alpha", "thing:beta", "thing:gamma"] {
        ensure(&world.jojobot, thing).await;
    }
    let sid = writing_as(&world.jojobot);
    let linked = world
        .say(
            "capture",
            json!({"subject": "thing:alpha", "content": "beside it", "sets": {"near": "thing:gamma"}, "sid": sid}),
        )
        .await;
    assert_ne!(linked["status"], "blocked", "{linked}");
    served.damage_the_merge_chain_of("thing:gamma");
    let merged = json_of(&match world
        .jojobot
        .call(
            "merge_entities",
            json!({"duplicate": "thing:beta", "survivor": "thing:alpha", "sid": sid}),
        )
        .await
    {
        Ok(answer) => answer,
        Err(failed) => {
            println!("refused as a failure: {}", failed.message);
            return;
        }
    });
    assert_eq!(merged["status"], "blocked", "{merged}");
}

#[tokio::test]
async fn c10_a_relabelling_by_defrag_is_recorded_as_a_review() {
    let world = in_memory();
    for thing in ["bot:defrag", "thing:alpha"] {
        ensure(&world.jojobot, thing).await;
    }
    let sid = writing_as_bot(&world.jojobot, "bot:defrag");
    let answer = world
        .say(
            "update_entity",
            json!({"handle": "thing:alpha", "name": "Alpha the Second", "sid": sid}),
        )
        .await;
    assert_ne!(answer["status"], "blocked", "{answer}");
    let claims = world.claims("thing:alpha");
    assert!(
        claims.iter().any(|claim| claim.starts_with("Reviewed ")),
        "{claims:?}"
    );
    assert!(
        !claims.iter().any(|claim| claim.starts_with("Set ")),
        "{claims:?}"
    );
}

#[tokio::test]
async fn c10_a_list_with_empty_sets_is_refused() {
    let world = in_memory();
    for thing in ["bot:defrag", "thing:alpha", "thing:beta"] {
        ensure(&world.jojobot, thing).await;
    }
    let sid = writing_as_bot(&world.jojobot, "bot:defrag");
    let answer = world
        .say(
            "update_entity",
            json!({"handle": "thing:alpha,thing:beta", "reviewed": true, "sets": {}, "sid": sid}),
        )
        .await;
    assert_eq!(answer["status"], "blocked", "{answer}");
}

#[tokio::test]
async fn c10_a_list_counts_the_names_as_they_were_sent() {
    let world = in_memory();
    for thing in ["bot:defrag", "person:lisa"] {
        ensure(&world.jojobot, thing).await;
    }
    let sid = writing_as_bot(&world.jojobot, "bot:defrag");
    let answer = world
        .say(
            "update_entity",
            json!({"handle": "lisa,person:lisa", "reviewed": true, "sid": sid}),
        )
        .await;
    assert_eq!(answer["reviewed"]["count"], 2, "{answer}");
}

#[tokio::test]
async fn c11_the_shipped_default_sent_again_is_still_named() {
    let jojobot = handler_field_provisioned(
        EntityId::person("person:milhouse"),
        "one_liner",
        "The disposable implementer.",
    );
    for thing in ["bot:otto", "person:milhouse"] {
        ensure(&jojobot, thing).await;
    }
    let world = World {
        jojobot,
        _store: None,
    };
    let sid = writing_as(&world.jojobot);
    let set = json!({"handle": "person:milhouse",
        "sets": {"one_liner": "The disposable implementer."}, "sid": sid});
    world.say("update_entity", set.clone()).await;
    let again = world.say("update_entity", set).await;
    assert!(again.to_string().contains("echoes_defaults"), "{again}");
}

#[tokio::test]
async fn c14_a_bad_first_claim_is_refused_before_the_name_is_screened() {
    let world = in_memory();
    for thing in ["bot:otto", "thing:alpha"] {
        ensure(&world.jojobot, thing).await;
    }
    let sid = writing_as(&world.jojobot);
    let make = |handle: &str, name: &str| {
        json!({"kind": "thing", "handle": handle, "name": name, "source": "user-named",
               "sets": {"colour": "@#alpha"}, "sid": sid})
    };
    let mut answers = Vec::new();
    for (handle, name) in [("omega", "Omega"), ("sigma", "alpha")] {
        answers.push(
            match world.jojobot.call("add_entity", make(handle, name)).await {
                Ok(answer) => json_of(&answer)["refusal_code"].to_string(),
                Err(failed) => failed.message.to_string(),
            },
        );
    }
    assert_eq!(answers[1], answers[0]);
}

#[tokio::test]
async fn c15_the_count_of_writes_tells_a_blocked_creation_from_a_refused_one() {
    use jojobot_domain::log::watch::{End, Operation, Rail, Watch, Watched};
    #[derive(Default)]
    struct Ends(std::sync::Mutex<Vec<End>>);
    impl Watch for Ends {
        fn ended(&self, rail: Rail, operation: Operation, end: End, _: std::time::Duration) {
            if rail == Rail::Memory && operation == Operation::Write {
                self.0.lock().unwrap().push(end);
            }
        }
    }
    let mut jojobot = handler();
    for thing in ["bot:otto", "thing:alpha"] {
        ensure(&jojobot, thing).await;
    }
    let sid = writing_as(&jojobot);
    let ends = Arc::new(Ends::default());
    jojobot.writes = jojobot.writes.clone().watched_by(Watched::by(ends.clone()));
    let answer = json_of(
        &jojobot
            .call(
                "add_entity",
                json!({"kind": "thing", "handle": "sigma", "name": "alpha",
                       "source": "user-named", "sid": sid}),
            )
            .await
            .expect("add_entity answers"),
    );
    assert_eq!(answer["status"], "blocked", "{answer}");
    assert_eq!(*ends.0.lock().unwrap(), vec![End::Ok], "{answer}");
    ends.0.lock().unwrap().clear();
    let refused = json_of(
        &jojobot
            .call(
                "add_entity",
                json!({"kind": "thing", "handle": "omega", "name": "Omega",
                       "source": "user-named", "sets": {"due_on": "2026-10-01"}, "sid": sid}),
            )
            .await
            .expect("add_entity answers"),
    );
    assert_eq!(refused["status"], "blocked", "{refused}");
    assert_eq!(*ends.0.lock().unwrap(), vec![End::Refused], "{refused}");
}

#[tokio::test]
async fn c16_a_damaged_calling_bot_makes_nothing() {
    let (jojobot, served) = handler_staged();
    for thing in ["bot:otto", "thing:alpha"] {
        ensure(&jojobot, thing).await;
    }
    let sid = writing_as(&jojobot);
    served.damage_the_merge_chain_of("bot:otto");
    let answer = match jojobot
        .call(
            "add_entity",
            json!({"kind": "thing", "handle": "omega", "name": "Omega",
                   "source": "user-named", "sid": sid}),
        )
        .await
    {
        Ok(answer) => json_of(&answer).to_string(),
        Err(failed) => format!("failed: {}", failed.message),
    };
    let made = served
        .reads
        .list_entities(None)
        .map(|all| all.iter().any(|entity| entity.id.as_str() == "thing:omega"));
    assert!(matches!(made, Ok(false) | Err(_)), "{answer} {made:?}");
}
