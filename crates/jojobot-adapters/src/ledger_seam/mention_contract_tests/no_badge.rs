//! **No read serves a badge, and an account written from a caller's reason keeps its mentions
//! as marks.** Text leaves the State by many doors, and a door added later inherits nothing,
//! so the case walks them.

use jiff::civil::date;
use jojobot_domain::memory::mention::MARK;
use jojobot_domain::memory::{EntityId, Fact, FactPatch, NewEntity, NewFact, Provenance};

use super::{capture, ensure, other_caller, raw, state, world};

/// 🚨 **Every read that returns text serves handles, and no read serves a badge.** A badge
/// reaching a caller is the failure: it is not addressable, nothing accepts it back, and a
/// client that stored one would hold a name jojobot has no verb for.
#[tokio::test]
async fn no_read_serves_a_badge_and_every_one_serves_the_handle() {
    let harness = world().await;
    let author = EntityId::person("person:contract-mention-bookkeeper");
    let named = EntityId("place:contract-mention-inn".into());
    ensure(&harness, &author).await;
    harness
        .writes
        .add_entity(NewEntity::new(named.clone(), "The Inn", "the roster"))
        .await
        .expect("the fixture is written")
        .written()
        .expect("nothing collides with it");

    // A page, a claim, a correction, a note on a key read two ways, and a retraction: every
    // door text leaves this State by.
    let page = harness
        .writes
        .set_prose(
            &author,
            "keeps the books at @place:contract-mention-inn",
            None,
        )
        .await
        .expect("the page is written");
    let written = capture(
        &harness,
        state(NewFact {
            details: Some("first heard at @place:contract-mention-inn".into()),
            fields: [("tabs".to_string(), "3".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(
                author.clone(),
                "was owed money by @place:contract-mention-inn",
                date(2026, 4, 18),
            )
        }),
    )
    .await;
    harness
        .writes
        .update_fact(
            &written.address(),
            FactPatch {
                content: Some("was owed nothing by @place:contract-mention-inn".into()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("the correction lands")
        .written()
        .expect("nothing blocks it");

    let reads = &harness.reads;
    let mut served: Vec<String> = vec![page];
    // A claim's own two texts, from the read a caller makes: the nuance leaves by a different
    // line of the same function, so reading only the headline proves half an arm.
    for fact in reads.recall(&author).await.expect("the State answers") {
        served.push(fact.content);
        served.extend(fact.details);
    }
    served.push(
        reads
            .scan_entity(&author)
            .await
            .expect("the scan reads")
            .expect("the author is a document")
            .prose,
    );
    for write in reads
        .claim_history(&written.address())
        .await
        .expect("the chain reads")
    {
        served.push(write.content);
        served.extend(write.details);
    }
    // The batched chains are a door of their own.
    for chain in reads
        .claim_histories(&author)
        .await
        .expect("the chains read")
        .into_values()
    {
        for write in chain {
            served.push(write.content);
            served.extend(write.details);
        }
    }
    // A key's history and a key's backing both carry the note its record carried.
    for write in reads.history(&author, "tabs").await.expect("writes read") {
        served.extend(write.note);
    }
    for held in reads
        .backing(&author)
        .await
        .expect("the backing reads")
        .into_values()
    {
        served.extend(held.note);
    }
    // What points here, and what was built on what: two reads that hand back claims written on
    // something else. A key holding the handle is what the first matches.
    let pointing = capture(
        &harness,
        state(NewFact {
            fields: [("owed_by".to_string(), author.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(
                named.clone(),
                "keeps a tab for @person:contract-mention-bookkeeper",
                date(2026, 4, 18),
            )
        }),
    )
    .await;
    let pointed = reads
        .referring_to(&author)
        .await
        .expect("what points here reads");
    assert!(
        !pointed.is_empty(),
        "nothing points here, so this read proves nothing about how it renders",
    );
    served.extend(pointed.into_iter().map(|fact| fact.content));
    let derived = capture(
        &harness,
        NewFact {
            derived_from: Some(pointing.address()),
            ..NewFact::about(
                named.clone(),
                "so the tab at @place:contract-mention-inn is still open",
                date(2026, 4, 19),
            )
        },
    )
    .await;
    let lineage = reads
        .built_on(&pointing.address())
        .await
        .expect("the lineage reads");
    assert_eq!(
        lineage.iter().map(Fact::address).collect::<Vec<_>>(),
        vec![derived.address()],
        "built_on must serve the seeded derived claim",
    );
    assert!(
        lineage[0].content.contains(named.as_str()),
        "built_on must render the derived claim's mention as the handle",
    );
    served.extend(lineage.into_iter().map(|fact| fact.content));
    let taken_back = harness
        .writes
        .retract(
            &written.address(),
            Some("nobody at @place:contract-mention-inn remembers it"),
            date(2026, 4, 19),
            &other_caller(),
            None,
        )
        .await
        .expect("the retraction lands");
    served.push(taken_back.record.content);
    served.push(taken_back.retracted.content);

    for text in &served {
        assert!(
            !text.contains(MARK),
            "a badge reached a caller, which is a name nothing here accepts back: {text}",
        );
    }
    assert!(
        served
            .iter()
            .filter(|text| text.contains(named.as_str()))
            .count()
            >= 12,
        "some read served text with the mention taken out of it: {served:?}",
    );
}

/// 🚨 **An account jojobot writes from a caller's reason carries that caller's mentions**,
/// stored as a pointer and read back as a handle. A fold and a retraction both write one, and
/// both outlive everybody who remembers the act. Both halves in one read: the State keeps no
/// handle, and the answer carries one.
#[tokio::test]
async fn an_account_written_from_a_reason_stores_its_mentions() {
    let harness = world().await;
    let survivor = EntityId::person("person:contract-mention-kept");
    let folded = EntityId::person("person:contract-mention-gone");
    let named = EntityId("org:contract-mention-guild".into());
    for (handle, name) in [
        (&survivor, "The One Kept"),
        (&folded, "The One Folded"),
        (&named, "The Guild"),
    ] {
        harness
            .writes
            .add_entity(NewEntity::new(handle.clone(), name, "the roster"))
            .await
            .expect("the fixture is written")
            .written()
            .expect("nothing collides with it");
    }

    let done = harness
        .writes
        .merge(
            &folded,
            &survivor,
            Some("both were the same member of @org:contract-mention-guild"),
            date(2026, 4, 18),
            &other_caller(),
            None,
        )
        .await
        .expect("the fold lands");
    assert!(
        done.record.content.contains(named.as_str())
            || done
                .record
                .details
                .as_deref()
                .is_some_and(|d| d.contains(named.as_str())),
        "the account handed back carries no handle: {:?}",
        done.record,
    );
    let kept = raw(&harness, &done.record.address());
    let stored = format!("{}{}", kept.content, kept.details.unwrap_or_default());
    assert!(
        !stored.contains(named.as_str()) && stored.contains(MARK),
        "the account was stored with the handle in it, so a rename spoils the one record that \
         outlives everybody who remembers the fold: {stored}",
    );

    // A retraction writes the same kind of account, so its reason is asked the same question.
    let claim = capture(
        &harness,
        NewFact::about(survivor.clone(), "paid the subscription", date(2026, 4, 18)),
    )
    .await;
    let taken_back = harness
        .writes
        .retract(
            &claim.address(),
            Some("@org:contract-mention-guild says otherwise"),
            date(2026, 4, 19),
            &other_caller(),
            None,
        )
        .await
        .expect("the retraction lands");
    assert!(
        taken_back
            .record
            .details
            .as_deref()
            .is_some_and(|d| d.contains(named.as_str()))
            || taken_back.record.content.contains(named.as_str()),
        "the retraction handed back carries no handle: {:?}",
        taken_back.record,
    );
    let kept = raw(&harness, &taken_back.record.address());
    let stored = format!("{}{}", kept.content, kept.details.unwrap_or_default());
    assert!(
        !stored.contains(named.as_str()) && stored.contains(MARK),
        "the retraction was stored with the handle in it: {stored}",
    );
}
