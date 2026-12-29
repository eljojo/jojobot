//! What a session is handed of the things it holds. The versions are set by hand: what moves
//! one is the domain's, and the stories ask the whole of it.

use super::*;
use jojobot_domain::log::claims::Reads;
use jojobot_domain::log::testing::Unlogged;

/// One session, and how each thing stands.
struct Run {
    session: Session,
    stands: HashMap<Held, Option<Version>>,
    news: Vec<(Held, Option<Value>)>,
}

impl Run {
    /// A session that was handed nothing, over things that were each written once.
    fn over(names: &[&str]) -> Run {
        let stands = names.iter().map(|name| (held(name), Some(version(1))));
        Run {
            session: Session::default(),
            stands: stands.collect(),
            news: Vec::new(),
        }
    }

    fn writes_again(&mut self, name: &str) {
        self.stands.insert(held(name), Some(version(2)));
    }

    /// Hand an answer over, and hold what it showed.
    fn is_handed(&mut self, verb: &str, reship: bool, mut answer: Value) -> Value {
        let empty = Reads::new(Arc::new(Unlogged::of(Default::default())));
        let shelf = Shelf {
            now: empty.moment(Timestamp::now(), None),
            session: self.session.clone(),
            stands: Mutex::new(self.stands.clone()),
            news: self.news.clone(),
            bot: "bot:gamma".into(),
            verb: verb.into(),
            reship,
        };
        let holds = shelf.hand(&mut answer).holds;
        self.session.held.extend(holds);
        answer
    }

    fn reads(&mut self, thing: &Value) -> Value {
        let answer = self.is_handed("recall", false, json!({"objects": [thing]}));
        answer["objects"][0].clone()
    }
}

fn held(name: &str) -> Held {
    if name.contains('#') {
        Held::Claim(name.into())
    } else if name.contains(':') {
        Held::Entity(name.into())
    } else {
        Held::Message(name.into())
    }
}

fn version(writes: usize) -> Version {
    Version::Claim(jojobot_domain::log::claims::ClaimHeld {
        writes,
        status: "active".into(),
        source: None,
        around: None,
    })
}

fn homer(parts: Value) -> Value {
    let mut thing = json!({"id": "person:homer", "name": "Homer", "type": "Person"});
    let parts = parts.as_object().expect("the parts").clone();
    thing.as_object_mut().unwrap().extend(parts);
    thing
}

fn claim(name: &str) -> Value {
    json!({"address": name, "content": "likes donuts", "provenance": "testimony"})
}

fn alone(key: &str, name: &str) -> Value {
    json!({ key: name, "held": "unchanged since served" })
}

/// **A thing served whole comes as its handle the next time**, and the answer counts it once,
/// whatever stands inside. A call that asks for it gets it whole.
#[test]
fn a_thing_served_before_comes_as_its_handle() {
    let mut run = Run::over(&["person:homer", "person:homer#f1"]);
    let whole = json!({"objects": [homer(json!({"facts": [claim("person:homer#f1")]}))]});
    let first = run.is_handed("recall", false, whole.clone());
    assert_eq!(first, whole, "nothing was held");

    let second = run.is_handed("recall", false, whole.clone());
    assert_eq!(second["objects"][0], alone("id", "person:homer"));
    assert_eq!(second["held_collapsed"]["count"], 1);
    let reshipped = run.is_handed("recall", true, whole.clone());
    assert_eq!(reshipped, whole);
}

/// **A thing written since is served whole again**, and one that nobody wrote on beside it is
/// not.
#[test]
fn a_thing_that_moved_is_served_whole() {
    let mut run = Run::over(&["person:homer", "person:homer#f1", "person:homer#f2"]);
    let facts = json!({"facts": [claim("person:homer#f1"), claim("person:homer#f2")]});
    run.reads(&homer(facts.clone()));
    run.writes_again("person:homer");
    run.writes_again("person:homer#f2");
    let mut wanted = homer(facts);
    wanted["facts"][0] = alone("address", "person:homer#f1");
    assert_eq!(run.reads(&wanted), wanted);
}

/// **A claim the session never saw is not hidden behind a handle it holds.**
#[test]
fn a_thing_with_an_unseen_claim_stays_whole() {
    let mut run = Run::over(&["person:homer", "person:homer#f1", "person:homer#f2"]);
    run.reads(&homer(json!({"facts": [claim("person:homer#f1")]})));
    let both = homer(json!({"facts": [claim("person:homer#f1"), claim("person:homer#f2")]}));
    let read = run.reads(&both);
    assert_eq!(read["name"], "Homer");
    assert_eq!(read["facts"][0], alone("address", "person:homer#f1"));
    assert_eq!(read["facts"][1], claim("person:homer#f2"));
}

/// **A part is served once, and a part never served is served.** Each row is one read, and
/// another read of the same unchanged thing: another part, another window on a part, or a part
/// the read worked out from another question.
#[test]
fn a_part_never_served_is_served() {
    let write = |record: &str, value: &str| json!({"record": record, "value": value});
    let history = |key: &str, writes: Vec<Value>| json!({"history": {"key": key, "count": 2, "shown": writes.len(), "writes": writes}});
    let nth = |nth: u64| json!({"record_history": {"count": 2, "writes": [{"nth": nth}]}});
    let entry = |name: &str| json!({"address": name, "text": "pack", "state": "open"});
    let first = write("person:homer#f1", "calm");
    let wordings = |revision: u64| {
        let entry = json!({"entry": "m1", "wordings": [{"revision": revision, "text": "read"}]});
        json!({"history": {"key": "journal", "entries": [entry]}})
    };
    let left_out = |count: u64| json!({"archived_left_out": {"count": count}});
    for (served, asked) in [
        (json!({}), json!({"prose": "A page."})),
        (json!({"prose": "A page."}), json!({"details": "Why."})),
        (
            json!({"fields": {"mood": "calm"}}),
            json!({"fields": {"mood": "calm", "age": "39"}}),
        ),
        (
            json!({"entries": [entry("list:packing#f1")]}),
            json!({"entries": [entry("list:packing#f2")]}),
        ),
        (
            history("mood", vec![first.clone()]),
            history("age", vec![first.clone()]),
        ),
        (
            history("mood", vec![first.clone()]),
            history("mood", vec![first, write("person:homer#f2", "calm")]),
        ),
        (nth(1), nth(2)),
        (wordings(1), wordings(2)),
        (
            json!({"held": {"as_of": "2026-06-01"}}),
            json!({"held": {"as_of": "2026-06-02"}}),
        ),
        (json!({"overdue_by_days": 3}), json!({"overdue_by_days": 4})),
        (
            json!({"facts_status": "active"}),
            json!({"facts_status": "archived"}),
        ),
        (left_out(1), left_out(2)),
        (
            json!({"via": {"direction": "out"}}),
            json!({"via": {"direction": "in"}}),
        ),
    ] {
        let mut run = Run::over(&["person:homer"]);
        run.reads(&homer(served.clone()));
        let again = run.reads(&homer(served.clone()));
        assert_eq!(again, alone("id", "person:homer"), "{served} twice");
        let other = homer(asked);
        assert_eq!(run.reads(&other), other, "after {served}");
        assert_eq!(run.reads(&other), alone("id", "person:homer"));
    }
}

/// **A thing with a part that moves without a write is served whole every time**: a plan is
/// read against today, and a walk reads claims on other things. Asked for and empty, it hides
/// nothing.
#[test]
fn a_part_no_version_follows_is_served_every_time() {
    let marge = json!({"id": "person:marge", "name": "Marge"});
    for (part, whole) in [
        (json!({"plan": {"due": [], "ready": []}}), true),
        (json!({"connected": [marge]}), true),
        (json!({"plan": null}), false),
        (json!({"connected": []}), false),
    ] {
        let mut run = Run::over(&["person:homer", "person:marge"]);
        run.reads(&homer(part.clone()));
        let again = run.reads(&homer(part.clone()));
        assert_eq!(again != alone("id", "person:homer"), whole, "{part}");
    }
    // A walk that finds nothing after one that found somebody says something new.
    let mut run = Run::over(&["person:homer", "person:marge"]);
    run.reads(&homer(json!({"connected": [marge]})));
    let nobody = homer(json!({"connected": []}));
    assert_eq!(run.reads(&nobody), nobody);
}

/// **A message is served as its box says**, never as a handle, and a thing around it stays
/// whole.
#[test]
fn a_message_never_comes_as_its_id_alone() {
    let mail = json!({"id": "m1", "mailbox": "gamma", "state": "read", "body": "the flue"});
    let mut run = Run::over(&["person:homer", "m1"]);
    let whole = homer(json!({"message": mail}));
    run.reads(&whole);
    assert_eq!(run.reads(&whole), whole);
}

/// **Only a thing is held**: a status that names the survivor of a merge, a receipt that names
/// an address and an object without a name are none.
#[test]
fn what_is_no_thing_is_not_held() {
    let mut run = Run::over(&["person:homer", "person:homer#f1"]);
    run.is_handed(
        "recall",
        false,
        json!({"a": homer(json!({"status": "merged"})), "b": {"id": "person:homer"},
               "c": {"address": "person:homer#f1", "content": "likes donuts"}}),
    );
    assert!(run.session.held.is_empty(), "{:?}", run.session.held);
}

/// **A write shortens nothing**, as it has no argument that returns the whole, and what it
/// shows is not a thing the session read.
#[test]
fn a_write_serves_whole_and_shows_nothing_to_ask_about() {
    let mut run = Run::over(&["person:homer"]);
    let answer = json!({"thing": homer(json!({}))});
    for _ in 0..2 {
        assert_eq!(run.is_handed("capture", false, answer.clone()), answer);
    }
    assert_eq!(run.session.held[&held("person:homer")].shown_on, None);
    run.session.calls = 5;
    run.reads(&homer(json!({"prose": "A page."})));
    assert_eq!(run.session.held[&held("person:homer")].shown_on, Some(5));
    // As its handle alone it is not shown.
    run.session.calls = 6;
    run.reads(&homer(json!({})));
    assert_eq!(run.session.held[&held("person:homer")].shown_on, Some(5));
}

/// **What moved is told once, unless the answer shows it**, and what was told is served whole
/// on its next read.
#[test]
fn what_moved_is_told_unless_the_answer_shows_it() {
    let mut run = Run::over(&["person:homer", "person:marge"]);
    let marge = json!({"id": "person:marge", "name": "Marge"});
    run.reads(&homer(json!({})));
    run.reads(&marge);
    run.writes_again("person:homer");
    let notice = json!({"handle": "person:homer", "name": "Homer J."});
    run.news = vec![(held("person:homer"), Some(notice.clone()))];

    let mut shows = Run::over(&[]);
    (shows.session, shows.stands) = (run.session.clone(), run.stands.clone());
    shows.news = run.news.clone();
    let shown = shows.is_handed("recall", false, json!({"objects": [homer(json!({}))]}));
    assert_eq!(shown.get(HELD_CHANGED), None, "{shown}");

    let told = run.is_handed("recall", false, json!({"objects": [marge]}));
    assert_eq!(told[HELD_CHANGED], json!([notice]));
    run.news.clear();
    let whole = homer(json!({}));
    assert_eq!(run.reads(&whole), whole, "it was told, and not served");
}

/// **A write the session made itself is no news**, whoever wrote before or after it.
#[test]
fn news_is_any_write_that_was_not_the_sessions_own() {
    for (writers, news) in [
        (vec![], false),
        (vec![Some("me"), Some("me")], false),
        (vec![Some("other"), Some("me")], true),
        (vec![Some("me"), None], true),
    ] {
        assert_eq!(another_wrote(writers.clone(), "me"), news, "{writers:?}");
    }
}

/// **A claim is told by the notice of its thing when that lists it**, and on its own when not.
#[test]
fn a_claim_is_told_once() {
    let thing = json!({"handle": "person:homer", "claims_edited": ["person:homer#f1"]});
    let [one, two] = ["person:homer#f1", "person:homer#f2"]
        .map(|name| (held(name), json!({"address": name, "claim": "edited"})));
    let homer = held("person:homer");
    let told = [(&homer, &thing), (&one.0, &one.1), (&two.0, &two.1)];
    assert_eq!(notices_to_send(&told), [thing.clone(), two.1.clone()]);
}

/// **A held thing that a merge damaged stays held as it was served**, and the answer beside it
/// still comes: what cannot be read is no news, and never passes for told.
#[tokio::test]
async fn a_held_thing_that_cannot_be_read_stays_held_as_it_was() {
    use crate::harness::{as_bot, handler_staged, make_bot, with_args};
    use crate::memory::testing::{address_of, capture_args, capture_ok, ensure, update_args};
    use jojobot_domain::log::ObjectId;
    use jojobot_domain::log::claims::{ClaimEvent, import::live};

    let (jojobot, served) = handler_staged();
    for bot in ["otto", "gamma"] {
        make_bot(&jojobot, bot).await;
    }
    for thing in ["thing:alpha", "thing:theta", "thing:kettle"] {
        ensure(&jojobot, thing).await;
    }
    let claim = address_of(&capture_ok(&jojobot, capture_args("thing:alpha", "is bent")).await);
    let (otto, other) = (as_bot(&jojobot, "otto"), as_bot(&jojobot, "gamma"));
    let reads = async |asked: Value| {
        let asked = with_args(asked, json!({ "sid": otto }));
        let answer = jojobot.call("recall", asked).await.expect("an answer");
        crate::harness::delivered(&jojobot, answer, Some(&otto), "recall").await
    };
    let me = jojobot.call_context(Some(&otto), "recall", false);
    let me = me.caller().expect("a run").sid.clone();
    let holds = || {
        let session = jojobot.registry.seen().session(me.as_str());
        session.held[&Held::Claim(claim.clone())].version.clone()
    };
    reads(json!({"subject": "thing:alpha", "facts": true})).await;
    let was = holds();
    let edit = json!({"sid": other, "content": "is broken", "provenance": "inference"});
    let edited = jojobot.call("update_fact", with_args(update_args(&claim), edit));
    edited.await.expect("the edit lands");
    let [alpha, theta] =
        ["thing:alpha", "thing:theta"].map(|handle| ObjectId(served.key_of(handle)));
    let fold = |folded: &ObjectId, survivor: &ObjectId| {
        let merged = ClaimEvent::ObjectsMerged {
            folded: folded.clone(),
            survivor: survivor.clone(),
            records: Vec::new(),
            writes: Vec::new(),
        };
        live(merged, Timestamp::now(), None)
    };
    let around = vec![fold(&alpha, &theta), fold(&theta, &alpha)];
    served.submit_events(around).await;

    let next = reads(json!({"subject": "thing:kettle"})).await;
    assert_eq!(next["objects"][0]["id"], "thing:kettle", "{next}");
    assert_eq!(next.get(HELD_CHANGED), None, "{next}");
    assert_eq!(holds(), was);
}

/// **A thing that moved only around is no news and keeps the version it was served at**: an
/// answer about another thing does not move what the session holds of it, and the next read of
/// it comes whole.
#[tokio::test]
async fn a_thing_that_moved_only_around_keeps_the_version_it_was_served_at() {
    use crate::harness::{as_bot, handler_staged, make_bot, with_args};
    use crate::memory::testing::{capture_args, capture_ok, ensure};

    let (jojobot, _served) = handler_staged();
    for bot in ["otto", "gamma"] {
        make_bot(&jojobot, bot).await;
    }
    for thing in ["thing:alpha", "thing:theta", "thing:kettle"] {
        ensure(&jojobot, thing).await;
    }
    let named = json!({"sets": {"holder": "thing:theta"}});
    capture_ok(
        &jojobot,
        with_args(capture_args("thing:alpha", "is held"), named),
    )
    .await;
    let (otto, other) = (as_bot(&jojobot, "otto"), as_bot(&jojobot, "gamma"));
    let reads = async |asked: Value| {
        let asked = with_args(asked, json!({ "sid": otto }));
        let answer = jojobot.call("recall", asked).await.expect("an answer");
        crate::harness::delivered(&jojobot, answer, Some(&otto), "recall").await
    };
    let me = jojobot.call_context(Some(&otto), "recall", false);
    let me = me.caller().expect("a run").sid.clone();
    let holds = || {
        let session = jojobot.registry.seen().session(me.as_str());
        session.held[&Held::Entity("thing:alpha".into())]
            .version
            .clone()
    };
    reads(json!({"subject": "thing:alpha"})).await;
    let was = holds();
    let renamed = json!({"sid": other, "handle": "thing:theta", "name": "Theta Two"});
    jojobot
        .call("update_entity", renamed)
        .await
        .expect("the rename lands");

    let next = reads(json!({"subject": "thing:kettle"})).await;
    assert_eq!(next.get(HELD_CHANGED), None, "{next}");
    assert_eq!(holds(), was);
    let again = reads(json!({"subject": "thing:alpha"})).await;
    assert_eq!(again.get(HELD_CHANGED), None, "{again}");
    assert_eq!(again.get(collapse::COLLAPSED), None, "{again}");
}
