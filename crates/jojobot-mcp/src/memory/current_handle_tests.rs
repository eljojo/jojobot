//! **The handle a thing answers to now, read without listing every thing.**
//!
//! Nearly every write and many reads resolve the handle their caller typed. The
//! State answers it from its addresses and its held numbers, so the call costs the
//! same however many things the store holds.

use crate::harness::*;
use crate::memory::testing::*;
use crate::*;
use jojobot_domain::log::claims::State;
use jojobot_domain::memory::resolve_handle;
use serde_json::{Value, json};

fn args(handler: &Jojobot, mut sent: Value) -> Value {
    sent["sid"] = writing_as(handler).into();
    sent
}

/// Rename a thing. A destination the screen finds near another fixture is sent again
/// with the token the refusal names.
async fn rename(handler: &Jojobot, from: &str, to: &str) {
    let mut sent = json!({"handle": from, "to": to});
    for _ in 0..2 {
        let answer = handler
            .call("rename_entity", args(handler, sent.clone()))
            .await;
        let answer = json_of(&answer.expect("rename answers"));
        if answer["status"] != "blocked" {
            return;
        }
        let advice = answer["how_to_proceed"].as_str().expect("advice");
        let (_, token) = advice
            .split_once("override_token: \"")
            .unwrap_or_else(|| panic!("no token lifts this: {answer}"));
        sent["override_token"] = token.split('"').next().into();
        sent["override_reason"] = "a distinct fixture".into();
    }
    panic!("{from} was not renamed to {to}");
}

async fn set(handler: &Jojobot, subject: &str, key: &str, value: &str) {
    let sent = json!({"subject": subject, "content": "kept by number", "sets": {key: value}});
    let answer = json_of(
        &handler
            .call("capture", args(handler, sent))
            .await
            .expect("capture answers"),
    );
    assert_ne!(answer["status"], "blocked", "{answer}");
}

async fn member(handler: &Jojobot, parent: &str, handle: &str, number: &str) {
    let (kind, slug) = handle.split_once(':').expect("a typed handle");
    let sent = json!({"kind": kind, "handle": slug, "name": slug, "source": "test-fixture",
        "parent": parent});
    let sent = args(handler, sent);
    add_fixture(handler, sent).await;
    set(handler, handle, "number", number).await;
}

/// **One world with every way a name can answer**: worn, given up, given up and
/// worn by another thing, folded away, folded after a rename, a number, a number
/// under a renamed collection, a number under a member, and no answer at all. The
/// handle a folded thing wore is its own answer, so a write about it is refused as
/// merged instead of landing on the survivor.
#[tokio::test]
async fn every_way_a_name_can_answer_resolves_without_listing_every_thing() {
    let handler = handler();
    for handle in [
        "thing:alpha",
        "thing:gamma",
        "thing:delta",
        "thing:epsilon",
        "thing:rho",
    ] {
        ensure(&handler, handle).await;
    }
    rename(&handler, "thing:alpha", "thing:beta").await;
    rename(&handler, "thing:gamma", "thing:omega").await;
    rename(&handler, "thing:rho", "thing:gamma").await;
    rename(&handler, "thing:delta", "thing:kappa").await;
    let merged = args(
        &handler,
        json!({"duplicate": "thing:kappa", "survivor": "thing:epsilon"}),
    );
    let merged = json_of(
        &handler
            .call("merge_entities", merged)
            .await
            .expect("merge answers"),
    );
    assert_ne!(merged["status"], "blocked", "{merged}");

    ensure(&handler, "topic:lambda").await;
    set(&handler, "topic:lambda", "numbers_by", "number").await;
    member(&handler, "topic:lambda", "topic:sigma", "2").await;
    set(&handler, "topic:sigma", "numbers_by", "part").await;
    member(&handler, "topic:sigma", "topic:phi", "9").await;
    set(&handler, "topic:phi", "part", "5").await;
    rename(&handler, "topic:lambda", "topic:omicron").await;

    let known = handler.reads.list_entities(None).expect("a listing");
    let former = handler.reads.former_handles();
    State::reset_listings_examined();
    for (sent, now) in [
        ("thing:beta", "thing:beta"),
        ("thing:alpha", "thing:beta"),
        ("thing:gamma", "thing:gamma"),
        ("thing:rho", "thing:gamma"),
        ("thing:kappa", "thing:kappa"),
        ("thing:delta", "thing:kappa"),
        ("topic:omicron/2", "topic:sigma"),
        ("topic:lambda/2", "topic:sigma"),
        ("topic:sigma/5", "topic:phi"),
        ("topic:lambda/2/5", "topic:phi"),
        ("topic:omicron/7", "topic:omicron/7"),
        ("thing:beta/2", "thing:beta/2"),
        ("thing:zeta", "thing:zeta"),
    ] {
        let sent = EntityId(sent.into());
        let resolved = handler.current_handle(&sent).await.expect("it resolves");
        assert_eq!(resolved.as_str(), now, "{sent}");
        let listed = resolve_handle(&sent, &known, &former).map_or(sent.clone(), |e| e.id.clone());
        assert_eq!(resolved, listed, "{sent}: the listing answers the same");
        let kind = handler.kind_now(&sent).await.expect("a kind");
        assert_eq!(kind, resolved.kind(), "{sent}");
    }
    assert_eq!(
        handler
            .placing_key(&EntityId("thing:alpha".into()))
            .await
            .expect("a key"),
        handler
            .placing_key(&EntityId("thing:beta".into()))
            .await
            .expect("a key"),
        "both names of one thing take one lock"
    );
    assert_eq!(
        State::listings_examined(),
        0,
        "a name is answered from the State's addresses, with no listing"
    );
}

/// **A number asked through a collection that was merged away finds the member**,
/// which the merge moved under the survivor with its number. A read of the same
/// address finds it, so a write resolves it to the same thing.
#[tokio::test]
async fn a_number_through_a_merged_collection_is_the_member_the_survivor_holds() {
    let handler = handler();
    for collection in ["topic:lambda", "topic:omicron"] {
        ensure(&handler, collection).await;
        set(&handler, collection, "numbers_by", "number").await;
    }
    member(&handler, "topic:lambda", "thing:gamma", "5").await;
    let merged = args(
        &handler,
        json!({"duplicate": "topic:lambda", "survivor": "topic:omicron"}),
    );
    let merged = json_of(
        &handler
            .call("merge_entities", merged)
            .await
            .expect("merge answers"),
    );
    assert_ne!(merged["status"], "blocked", "{merged}");
    for sent in ["topic:lambda/5", "topic:omicron/5"] {
        let sent = EntityId(sent.into());
        let now = handler.current_handle(&sent).await.expect("it resolves");
        assert_eq!(now.as_str(), "thing:gamma", "{sent}");
        let read = handler.reads.fields(&sent).expect("the read answers");
        assert_eq!(read.get("number").map(String::as_str), Some("5"), "{sent}");
    }
}

/// **A handle folded away counts no children**: they sit under the survivor now, and the
/// answer about the folded handle says it merged. The control is the survivor's own read,
/// which counts the child.
#[tokio::test]
async fn a_handle_folded_away_counts_none_of_its_survivors_children() {
    let handler = handler();
    for handle in ["project:sigma", "project:tau"] {
        ensure(&handler, handle).await;
    }
    let child = json!({"kind": "work", "handle": "kappa", "name": "kappa",
        "source": "test-fixture", "parent": "project:sigma"});
    let child = args(&handler, child);
    add_fixture(&handler, child).await;
    let merged = args(
        &handler,
        json!({"duplicate": "project:tau", "survivor": "project:sigma"}),
    );
    let merged = json_of(
        &handler
            .call("merge_entities", merged)
            .await
            .expect("merge answers"),
    );
    assert_ne!(merged["status"], "blocked", "{merged}");
    let mut read = Vec::new();
    for handle in ["project:sigma", "project:tau"] {
        let asked = args(&handler, json!({"subject": handle}));
        let answer = json_of(&handler.call("recall", asked).await.expect("recall answers"));
        read.push(answer["objects"][0].clone());
    }
    assert_eq!(read[0]["children"]["count"], 1, "{}", read[0]);
    assert_eq!(read[1]["status"], "merged", "{}", read[1]);
    assert!(read[1].get("children").is_none(), "{}", read[1]);
}

/// **Finding the thing or the parent a read names lists nothing**, here by a name it
/// wore. A read of one thing lists every thing once, for its answer. A read of one kind
/// lists that kind alone.
#[tokio::test]
async fn a_read_of_a_named_thing_lists_no_second_time_to_find_it() {
    use jojobot_domain::memory::graph::{GraphQuery, Selection, walk_in_window};
    let handler = handler();
    ensure(&handler, "topic:lambda").await;
    member(&handler, "topic:lambda", "thing:gamma", "2").await;
    rename(&handler, "topic:lambda", "topic:omicron").await;
    let named = Some(EntityId("topic:lambda".into()));
    let of_thing = Selection {
        subject: named.clone(),
        ..Default::default()
    };
    let of_parent = Selection {
        parent: named,
        kind: Some(EntityKind::THING),
        ..Default::default()
    };
    for (select, found, listings) in [
        (of_thing, "topic:omicron", 1),
        (of_parent, "thing:gamma", 0),
    ] {
        let query = GraphQuery {
            select,
            ..Default::default()
        };
        State::reset_listings_examined();
        let walked = walk_in_window(&handler.reads, &[], &query, None, None)
            .await
            .expect("the read answers");
        let listed = State::listings_examined();
        let roots: Vec<&str> = walked
            .objects
            .iter()
            .map(|o| o.entity.id.as_str())
            .collect();
        assert_eq!(roots, [found]);
        assert_eq!(listed, listings, "{found}: the name adds no listing");
    }
}

#[tokio::test]
async fn fields_from_apply_named_offsets_page_records_and_browse_offsets_page_objects() {
    let handler = handler();
    for handle in ["work:alpha", "work:beta", "work:gamma"] {
        ensure(&handler, handle).await;
    }
    let declaration = json_of(
        &handler
            .call(
                "declare_type",
                args(
                    &handler,
                    json!({
                        "name": "alpha", "fields": [{"key": "mood", "holds": "number"}]
                    }),
                ),
            )
            .await
            .expect("the type is declared"),
    );
    assert_ne!(declaration["status"], "blocked", "{declaration}");
    for mood in ["1", "2", "3", "4"] {
        set(&handler, "work:alpha", "mood", mood).await;
    }
    set(&handler, "work:beta", "mood", "1").await;
    set(&handler, "work:gamma", "mood", "2").await;
    let sid = writing_as(&handler);
    let mut pages = Vec::new();
    for sent in [
        json!({"subject": "work:alpha", "facts": true, "reship": true,
               "order": {"key": "mood"}}),
        json!({"subject": "work:alpha", "facts": true, "reship": true,
               "order": {"key": "mood"}, "offset": 1}),
        json!({"kind": "work", "facts": true, "reship": true,
               "order": {"key": "mood"}, "offset": 1}),
    ] {
        let answer = handler
            .call("recall", args(&handler, sent))
            .await
            .expect("recall answers");
        pages.push(delivered(&handler, answer, Some(&sid), "recall").await);
    }
    let all = pages[0]["objects"][0]["facts"].as_array().expect("facts");
    assert_eq!(all.len(), 4, "{}", pages[0]);
    assert_eq!(pages[1]["count"], 1, "{}", pages[1]);
    assert_eq!(
        pages[1]["objects"][0]["facts"]
            .as_array()
            .expect("remaining facts")
            .iter()
            .map(|fact| &fact["address"])
            .collect::<Vec<_>>(),
        all[1..]
            .iter()
            .map(|fact| &fact["address"])
            .collect::<Vec<_>>()
    );
    let browsed: Vec<_> = pages[2]["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .map(|object| object["id"].as_str().expect("a handle"))
        .collect();
    assert_eq!(browsed, ["work:gamma", "work:alpha"], "{}", pages[2]);
}

#[tokio::test]
async fn fields_from_apply_named_view_offsets_keep_the_deferred_object_window() {
    let handler = handler_shipped();
    for sent in [
        json!({"kind": "project", "handle": "sigma", "name": "sigma",
               "source": "test-fixture"}),
        json!({"kind": "work", "handle": "kappa", "name": "kappa",
               "source": "test-fixture", "parent": "project:sigma"}),
    ] {
        let answer = json_of(
            &handler
                .call("add_entity", args(&handler, sent))
                .await
                .expect("add answers"),
        );
        assert_ne!(answer["status"], "blocked", "{answer}");
    }
    set(&handler, "work:kappa", "status", "next").await;
    for view in ["board", "ready"] {
        let mut pages = Vec::new();
        for offset in [0, 1] {
            let answer = handler
                .call(
                    "recall",
                    args(
                        &handler,
                        json!({"subject": "work:kappa", "view": view,
                           "inputs": {"project": "project:sigma"},
                           "offset": offset, "reship": true}),
                    ),
                )
                .await
                .expect("recall answers");
            pages.push(json_of(&answer));
        }
        assert_eq!(pages[0]["count"], 1, "{view}: {}", pages[0]);
        assert_eq!(pages[0]["objects"][0]["id"], "work:kappa");
        assert_eq!(pages[1]["count"], 0, "{view}: {}", pages[1]);
    }
}

/// **A view binds the thing its input names without listing every thing**, here by a
/// handle the thing wore. The recall through the view lists as often as the recall
/// that names the same parent itself. An input that names nothing is refused.
#[tokio::test]
async fn a_recall_through_a_view_lists_no_more_than_the_same_recall_without_it() {
    let handler = handler();
    // Every read asks this record for the operator's day. A store with none screens
    // every thing for the miss.
    ensure(&handler, "topic:instance").await;
    ensure(&handler, "topic:lambda").await;
    member(&handler, "topic:lambda", "thing:gamma", "2").await;
    rename(&handler, "topic:lambda", "topic:omicron").await;
    ensure(&handler, "view:sigma").await;
    for (key, value) in [
        ("selects", "thing"),
        ("inputs", "under: kind topic"),
        ("parent", "$under"),
    ] {
        set(&handler, "view:sigma", key, value).await;
    }
    let ask = async |sent: Value| {
        State::reset_listings_examined();
        let answer = handler.call("recall", args(&handler, sent)).await;
        let listed = State::listings_examined();
        (json_of(&answer.expect("recall answers")), listed)
    };
    let (direct, direct_lists) = ask(json!({"kind": "thing", "parent": "topic:omicron"})).await;
    assert_eq!(direct["objects"][0]["id"], "thing:gamma", "{direct}");
    let through = json!({"view": "view:sigma", "inputs": {"under": "topic:lambda"}});
    let (viewed, view_lists) = ask(through).await;
    assert_eq!(viewed["objects"][0]["id"], "thing:gamma", "{viewed}");
    assert_eq!(view_lists, direct_lists, "the view adds no listing");
    let missed = json!({"view": "view:sigma", "inputs": {"under": "topic:zeta"}});
    let (missed, _) = ask(missed).await;
    assert_eq!(missed["status"], "blocked", "{missed}");
}

/// **Taking an item off a list and reading what a bot works on list nothing.** The
/// item is sent by the handle its thing wore, and it still comes off.
#[tokio::test]
async fn a_list_delta_and_a_bots_working_on_resolve_names_without_listing() {
    use crate::memory::working_on::{WorkingOn, working_on_of};
    let handler = handler();
    for handle in ["work:alpha", "work:gamma", "work:delta", "bot:beta"] {
        ensure(&handler, handle).await;
    }
    set(
        &handler,
        "work:delta",
        "depends_on",
        "work:alpha, work:gamma",
    )
    .await;
    set(&handler, "bot:beta", "working_on", "work:delta").await;
    rename(&handler, "work:alpha", "work:omega").await;

    let remove = [("depends_on".to_string(), "work:alpha".to_string())].into();
    let mut sets = std::collections::BTreeMap::new();
    State::reset_listings_examined();
    handler
        .resolve_list_deltas(
            &EntityId("work:delta".into()),
            None,
            Some(remove),
            &mut sets,
        )
        .await
        .expect("the delta resolves");
    assert_eq!(sets["depends_on"], "work:gamma");
    assert_eq!(State::listings_examined(), 0, "the item adds no listing");

    let bot = EntityId("bot:beta".into());
    let working = working_on_of(
        &handler.reads,
        &handler.session_log,
        &bot,
        jiff::Timestamp::now(),
    )
    .await
    .expect("the read answers");
    assert_ne!(working, WorkingOn::Unset);
    assert_eq!(State::listings_examined(), 0, "the bot adds no listing");
}

mod write_scope {
    use super::*;
    use jojobot_domain::mailbox::{Acting, MailboxName};
    use jojobot_domain::memory::{
        EntityId, MemoryError, mention,
        text_edit::{TextEdit, TextField},
    };
    use jojobot_domain::testing::{build_fact_patch, build_new_fact, build_new_message};

    const PREFIX: &str = "@topic:gamma/2";
    const NESTED: &str = "@topic:gamma/2/3";

    async fn numbered() -> Jojobot {
        let bot = handler();
        ensure(&bot, "topic:gamma").await;
        set(&bot, "topic:gamma", "numbers_by", "number").await;
        member(&bot, "topic:gamma", "work:delta", "2").await;
        ensure(&bot, "bot:bart").await;
        bot
    }

    #[tokio::test]
    async fn both_mail_fields_keep_the_badge_through_a_rename() {
        let bot = numbered().await;
        let owner = EntityId("bot:bart".into());
        let mailbox = match bot
            .mailboxes
            .list_mailboxes()
            .await
            .unwrap()
            .into_iter()
            .find(|b| b.owner == owner)
        {
            Some(b) => b,
            None => bot
                .mailboxes
                .create_mailbox(&MailboxName("bart".into()), &owner, None)
                .await
                .unwrap()
                .written()
                .unwrap(),
        };
        let id = EntityId("work:delta".into());
        let badge = bot
            .reads
            .at(|s| s.entity(&id).unwrap().badge.unwrap())
            .unwrap();
        let mark = format!("{}{badge}", mention::MARK);
        let mut checked = Vec::new();
        for (body, subject) in [
            (NESTED, None),
            ("`@topic:gamma/2`", Some(NESTED)),
            (NESTED, Some(PREFIX)),
            (PREFIX, Some(NESTED)),
        ] {
            let now = bot.clock().now();
            let mut msg = build_new_message(mailbox.name.clone(), body, "jojobot", now);
            msg.subject = subject.map(str::to_owned);
            let post = bot
                .mailboxes
                .post(msg, Acting::unnamed(now))
                .await
                .unwrap()
                .written()
                .unwrap()
                .posted;
            let raw = bot
                .reads
                .over(|view| view.mail.posted(&post.id).unwrap().clone())
                .unwrap();
            let linked = subject == Some(PREFIX) || body == PREFIX;
            let expected = |s: &str| {
                if linked {
                    s.replace(PREFIX, &mark)
                } else {
                    s.to_owned()
                }
            };
            assert_eq!(raw.body, expected(body));
            assert_eq!(raw.subject, subject.map(expected));
            checked.push((post.id, raw));
        }
        rename(&bot, "work:delta", "work:epsilon").await;
        for (id, raw) in checked {
            let read = bot.mailboxes.message_by_id(&id).await.unwrap().unwrap();
            let served = |s: &str| s.replace(&mark, "@work:epsilon");
            if raw.body.contains(&mark) {
                assert_eq!(read.body, served(&raw.body));
            }
            if let Some(line) = raw.subject.filter(|s| s.contains(&mark)) {
                assert_eq!(read.subject, Some(served(&line)));
            }
        }
    }

    async fn edit(field: TextField, replace: &str, whole: &str) {
        let bot = numbered().await;
        let mut new = build_new_fact(
            EntityId("topic:gamma".into()),
            "edit here",
            jiff::civil::date(2026, 11, 1),
        );
        new.details = Some("edit here too".into());
        let fact = bot.writes.capture(new).await.unwrap().written().unwrap();
        let mut patch = build_fact_patch();
        patch.text_edit = Some(TextEdit {
            field,
            find: "edit here".into(),
            replace: replace.into(),
        });
        match field {
            TextField::Content => patch.details = Some(whole.into()),
            TextField::Details => patch.content = Some(whole.into()),
        }
        let result = bot
            .writes
            .update_fact(&fact.address(), patch, &EntityId("bot:bart".into()))
            .await
            .unwrap();
        let edited = result
            .written()
            .expect("the independent prefix must license the shorter link");
        let (content, details) = match field {
            TextField::Content => (replace, whole.to_string()),
            TextField::Details => (whole, format!("{replace} too")),
        };
        assert_eq!(edited.content, content.replace(PREFIX, "@work:delta"));
        assert_eq!(edited.details, Some(details.replace(PREFIX, "@work:delta")));
    }

    #[tokio::test]
    async fn content_replacement_uses_the_whole_details() {
        edit(TextField::Content, NESTED, PREFIX).await;
    }
    #[tokio::test]
    async fn details_replacement_uses_the_whole_content() {
        edit(TextField::Details, NESTED, PREFIX).await;
    }
    #[tokio::test]
    async fn whole_details_use_the_replacement() {
        edit(TextField::Content, PREFIX, NESTED).await;
    }
    #[tokio::test]
    async fn whole_content_uses_the_replacement() {
        edit(TextField::Details, PREFIX, NESTED).await;
    }

    async fn folded() -> Jojobot {
        let bot = handler();
        ensure(&bot, "thing:alpha").await;
        rename(&bot, "thing:alpha", "thing:omega").await;
        ensure(&bot, "thing:zeta").await;
        let reply = json_of(
            &bot.call(
                "merge_entities",
                args(
                    &bot,
                    json!({"duplicate":"thing:omega","survivor":"thing:zeta"}),
                ),
            )
            .await
            .unwrap(),
        );
        assert_eq!(reply["merged"], "thing:omega", "{reply}");
        bot
    }

    #[tokio::test]
    async fn another_saved_field_can_widen_the_offers() {
        use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
        let bot = folded().await;
        bot.writes
            .declare_type(
                DeclaredType::new("saved", vec![Field::new("line", ValueType::Expression)]),
                None,
            )
            .await
            .unwrap();
        let view = EntityId("view:lantern".into());
        ensure(&bot, view.as_str()).await;
        let before = bot.reads.recall(&view).unwrap();
        let mut new = build_new_fact(view.clone(), "a filter", jiff::civil::date(2026, 11, 1));
        for (key, value) in [
            ("line", "owner = thing:alpha"),
            ("where", "owner = thing:delta"),
        ] {
            new.fields.insert(key.into(), value.into());
            new.sets.insert(key.into());
        }
        let outcome = bot.writes.capture(new).await;
        assert_eq!(bot.reads.recall(&view).unwrap(), before);
        let Err(MemoryError::UnknownEntity { attempted, nearest }) = outcome else {
            panic!("{outcome:?}")
        };
        assert_eq!(attempted, "thing:alpha");
        assert_eq!(
            nearest
                .iter()
                .map(|c| c.handle.as_str())
                .collect::<Vec<_>>(),
            ["thing:omega", "thing:zeta"]
        );
    }
}
