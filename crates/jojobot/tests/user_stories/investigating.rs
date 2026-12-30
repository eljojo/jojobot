//! "Four of my machines stopped in the night. Work out why — and don't make me
//! re-run what the last session already ruled out."
//!
//! `// GAP —` marks what a beat needed and could not have. The commented-out
//! call is the missing capability, written the way it would be asked for, and
//! an assertion beside it goes red on the day the capability lands.
//!
//! `// NOTE —` marks something a SESSION did not do. jojobot answers nothing
//! about it, so no assertion can hold it and none pretends to — and it
//! proposes no call either, because there is no verb that would fix it.

use serde_json::json;

use super::dsl::Story;

#[tokio::test]
async fn an_investigation_keeps_what_it_ruled_out() {
    let (story, s) = Story::begin_with_session("bot:otto").await;
    // ── session 1 · the fleet, and what an earlier run believed ─────────────

    // **A machine is a kind of its own**, so the four are the same sort of
    // object rather than four possessions filed beside the bike pump. The kind
    // names the OBJECT and not a role it plays: two of these four turn out to
    // be guests running on the other two, and a guest is still a machine.
    for machine in [
        "machine:sigma",
        "machine:tau",
        "machine:upsilon",
        "machine:phi",
    ] {
        s.add(machine, machine.split_once(':').expect("kind:slug").1)
            .await;
    }

    // The possession that makes the listing mean something: without it, "the
    // listing gave back the fleet" and "the listing gave back everything" are
    // one answer.
    s.add("thing:floor-pump", "The Floor Pump").await;
    s.list("machine")
        .await
        .says("machine:sigma")
        .says("machine:tau")
        .says("machine:upsilon")
        .says("machine:phi")
        .never_says("thing:floor-pump");

    // The hypothesis this investigation inherits — and HOW it was reached rides
    // with it, under a key of its own, because every record carries fields.
    // What the next investigator needs is not that somebody guessed, but that
    // the guess came off three samples that moved together.
    let bursty = s
        .call(
            "capture",
            json!({
                "subject": "machine:sigma",
                "content": "hangs seem to track bursty load",
                "provenance": "inference",
                "fields": {"method": "correlation over three samples"},
            }),
        )
        .await
        .field("address");

    // The hunch beside it, reached from nothing in particular. It is what makes
    // the read below mean anything: without a claim carrying no method, "the
    // method is on the record" and "everything says method" are one answer.
    let rack = s.guess("machine:sigma", "phi may share sigma's rack").await;

    // GAP work:q-derivation-and-trust — and `provenance` says the same word for both. It answers who backs
    // a claim, so a hunch drawn from correlated samples and one drawn from
    // nothing arrive as `inference` alike; the key above tells them apart and
    // it is this session's invention, agreed with nobody and asked for by no
    // read. What is stored is not what is served.
    //   s.unbacked().weighing("method").await;
    let inherited = s.recall("machine:sigma").await;
    inherited
        .claim(&bursty)
        .says("correlation over three samples")
        .says("\"provenance\":\"inference\"");
    inherited
        .claim(&rack)
        .says("\"provenance\":\"inference\"")
        .never_says("\"method\"");

    // A session writes its own beats as it goes, and this one is wrong in a
    // detail the moment after it is written. The newest entry is the one a
    // session may rewrite; everything older is what happened.
    s.journal("ruled out the power supply on sigma").await;
    s.call(
        "amend_journal",
        json!({"entry": "ruled out the power supply on sigma and tau, not sigma alone"}),
    )
    .await
    .says("not sigma alone")
    .never_says("\"text\":\"ruled out the power supply on sigma\"");

    // That answer carries the one entry and no chronology, so it reads exactly
    // the same whether the beat was rewritten or a second one was pushed beside
    // it — and an append leaves the wrong wording standing on the record. The
    // wrap serves the whole chronology: the amended wording is on it, the old
    // wording is gone from it rather than outnumbered, and the length is pinned
    // because an appended entry is what a rewrite would not add.
    s.call(
        "wrap_session",
        json!({"story": "read what the last run believed"}),
    )
    .await
    .says("\"entry_count\":4")
    .says("not sigma alone")
    .never_says("\"text\":\"ruled out the power supply on sigma\"");

    // ── session 2 · the incident ────────────────────────────────────────────
    let s = story.session().await;

    s.event(
        "machine:sigma",
        "stopped responding, and came back on a power cycle",
    )
    .await;

    // A record's fields take what prose would have swallowed: when it happened
    // and how long it lasted, as values rather than as a sentence.
    let outage = s
        .event_with(
            "machine:tau",
            "stopped responding",
            json!({"occurred_at": "2026-08-04T02:14:00Z", "down_seconds": "38"}),
            &[],
        )
        .await;

    // A second host went too, and it came back in four seconds. That is the
    // difference between an outage and a blink, and it is the whole reason
    // anybody asks the question below.
    s.event_with(
        "machine:phi",
        "stopped responding",
        json!({"occurred_at": "2026-08-04T02:41:00Z", "down_seconds": "4"}),
        &[],
    )
    .await;

    // `down_seconds` has held a number all along and nothing could order by
    // it: an undeclared key has equality and no more. Declaring `outage` is
    // the whole of what changes — no record is rewritten, and the two records
    // above were written before this call.
    s.call(
        "declare_type",
        json!({
            "name": "outage",
            "fields": [{ "key": "down_seconds", "holds": "number" }],
        }),
    )
    .await
    .says("\"name\":\"outage\"");

    // "Which of them were down long enough to matter" — one read, comparing
    // the numbers where they are stored.
    let long = s
        .shape(
            "the outages that lasted over thirty seconds",
            json!({ "fields": [{ "key": "down_seconds", "compare": "greater", "value": "30" }] }),
        )
        .await;
    long.says("machine:tau");
    // Both negatives, because either alone would be satisfied by an empty
    // answer: the host whose outage is on the record and too short, and the
    // host whose outage carries no such key at all.
    long.never_says("machine:phi");
    long.never_says("machine:sigma");

    // The diagnosis was the bits, so a paraphrase is not re-checkable: the
    // literal status word and the command that produced it are typed fields on
    // the reading, and `refs` names the host they came off.
    let reading = s
        .event_with(
            "machine:sigma",
            "machine-check status word decoded to two flags",
            json!({"ran": "mcelog --client", "got": "0xB200000000010A"}),
            &["machine:sigma"],
        )
        .await;

    s.recall("machine:sigma")
        .await
        .claim(&reading)
        .says("0xB200000000010A")
        .says("mcelog --client");
    s.recall("machine:tau")
        .await
        .claim(&outage)
        .says("\"down_seconds\":\"38\"");

    s.wrap("recorded the outage and the reading").await;

    // ── session 3 · the reading was taken off the wrong host ────────────────
    let s = story.session().await;

    // The record is taken back rather than corrected: it did not happen the
    // way it was written down, so the reading stands as something that was
    // said and is marked withdrawn, where a rewrite would leave one claim
    // reading as current truth with the account of why nowhere. Nothing is
    // removed — the record keeps its address and reads as archived.
    //
    // ⚠️ **A rewrite would keep the old wording**, in the claim's own writes,
    // so the choice here is no longer about whether anything survives. It is
    // about what the record SAYS: archived marks the reading as withdrawn and
    // carries the reason, where a corrected one would read as a measurement
    // somebody stands behind.
    s.retract(&reading, "the status word was read off a different host")
        .await;
    s.recall("machine:sigma")
        .await
        .says("stopped responding")
        .says("archived");

    // GAP work:q-derivation-and-trust — a retraction reaches the record and nothing that was built on it.
    // Anything derived from the measurement still stands, still reads as
    // current, and nothing connects the two, so the reader who acts on the
    // conclusion never learns its evidence was withdrawn.
    //   s.retract(&reading, "…").cascading_to_derivations().await;
    s.has_no_verb("cascade", &["retract", "update_fact"]).await;

    s.wrap("took back a measurement, and its conclusions stayed")
        .await;

    // ── session 4 · a conclusion, and the retraction that is worth more ─────
    let s = story.session().await;

    let deliberate = s
        .guess_from(
            "machine:tau",
            "its reset was a deliberate reboot, since the kernel changed across the boot",
            &bursty,
        )
        .await;

    // Refuted an hour later with direct access. The claim is rewritten in
    // place, so a reader gets one answer rather than two and a judgement — and
    // the REASONING error rides the same edit under a key of its own, because
    // it is the part that generalises: a kernel change across a boot says
    // nothing about whether the boot was deliberate, since a host already
    // switched but not rebooted comes up on the newest generation however it
    // goes down. One call fixes the claim and keeps the lesson.
    s.call(
        "update_fact",
        json!({
            "address": &deliberate,
            "content": "its reset was NOT a deliberate reboot — refuted by direct access",
            "provenance": "inference",
            "fields": {
                "reasoning_error": "a kernel change across a boot does not imply the boot \
                                    was deliberate",
            },
        }),
    )
    .await;
    s.recall("machine:tau")
        .await
        .claim(&deliberate)
        .says("NOT a deliberate reboot")
        .says("does not imply the boot was deliberate")
        .never_says("since the kernel changed across the boot");

    // GAP work:q-derivation-and-trust — and it sits where only somebody already reading this claim will
    // meet it. The lesson is about a class of inference rather than about tau,
    // and nothing carries it to the next investigator about to make it: no read
    // asks for reasoning errors, the key is this session's own, and the claim
    // it hangs on is one host's. What is kept is not what is circulated.
    //   s.unbacked().weighing("reasoning_error").await;
    s.has_no_verb("refute", &["update_fact", "retract"]).await;

    s.wrap("was wrong, and said so").await;

    // ── session 5 · what is already ruled out ───────────────────────────────
    let s = story.session().await;

    // An exclusion is an ordinary dated claim, and all five come back in one
    // read.
    for ruled_out in [
        "not memory — the machine-check flags do not indicate it",
        "not mains power — the other hosts on the same circuit stayed up",
        "not a deploy — nothing shipped in the window",
        "not the watchdog — its log is empty across the window",
        "not a shared kernel bug — the hosts run different generations",
    ] {
        s.fact("machine:sigma", ruled_out).await;
    }
    s.recall("machine:sigma")
        .await
        .says("not memory")
        .says("not mains power")
        .says("not a deploy")
        .says("not the watchdog")
        .says("not a shared kernel bug");

    // NOTE — nothing marks them as exclusions, so nothing directs the next
    // investigator to read them before proposing a test. The most expensive
    // mistake in this work is re-running an experiment somebody already ran,
    // and the record makes it available rather than preventing it.
    //   s.excluded("machine:sigma", "memory", by: "the machine-check flags").await;

    s.wrap("wrote down what it is not").await;

    // ── session 6 · state that was true this morning ────────────────────────
    // Reads machine:upsilon again, unchanged since served, and wants its claim (upsilon#f1) in the answer.
    let s = story.session().await.asking_whole();

    // The shelf life goes on the record, under a key, and the day is one that
    // has already passed by the time this is read.
    let kernel = s
        .call(
            "capture",
            json!({
                "subject": "machine:upsilon",
                "content": "running the previous kernel, with the new one staged for next boot",
                "provenance": "testimony",
                "fields": {"stale_after": "2026-08-05"},
            }),
        )
        .await
        .field("address");
    s.recall("machine:upsilon")
        .await
        .says("staged for next boot");

    // GAP work:q-time-and-nearness — and nothing honours it. The date is a value like any other: it is
    // stored, it is comparable, and no read consults it, so the claim comes
    // back active and current long after the day it named. A session reading a
    // month-old kernel state and acting on it is worse off than one that knew
    // nothing, and the record it read said so in a key nobody asks about.
    //   s.recall("machine:upsilon").says("stale since 2026-08-05").await;
    s.recall("machine:upsilon")
        .await
        .claim(&kernel)
        .says("2026-08-05")
        .says("\"status\":\"active\"");

    s.wrap("recorded state that will quietly stop being true")
        .await;

    // ── session 7 · the questions the record cannot answer ──────────────────
    let s = story.session().await;

    // Per subject, each host's own record is intact and readable.
    s.recall("machine:sigma").await.says("stopped responding");
    s.recall("machine:tau").await.says("deliberate reboot");

    // GAP work:q-time-and-nearness — a window over DAYS is a read now: two filters on one key declared
    // to hold a date, after one day and before another, both holding on one
    // record, and the answer crosses every host at once. This question is an
    // hour wide, and that is the part still missing — a declared date is a
    // calendar date, so a record holding a timestamp does not compare and an
    // instant cannot be asked for. "Did these two fail together" is a question
    // about minutes, and minutes are outside what a key can be declared to
    // hold. The claim's own date is out of reach either way: no filter takes
    // it.
    // What is absent is a value type, so the tripwire asks for one: declaring a
    // key to hold an instant is refused, and the day it is not, the window an
    // hour wide becomes the same read as the window a week wide.
    //   s.shape("what failed between two and three",
    //           json!({"fields": [{"key": "occurred_at", "compare": "after",
    //                             "value": "2026-08-04T02:00:00Z"}]})).await;
    s.refused(
        "declare_type",
        json!({
            "name": "incident-window",
            "fields": [{ "key": "occurred_at", "holds": "timestamp" }],
        }),
    )
    .await
    .says("timestamp");

    // Topology turned a four-host outage into one: two of the four were guests
    // on a third. Of the typed shapes, `location` points at a place,
    // `membership` at an org and `attendance` at an event, so a link between
    // two machines can only be the untyped one.
    s.fact_about(
        "machine:upsilon",
        "runs as a guest on another host",
        "connection",
        "machine:sigma",
    )
    .await;

    // The edge is walkable, and its meaning is nowhere: "runs on", "is stored
    // on" and "is near" are one edge here. The wire name says so.
    s.recall("machine:upsilon")
        .await
        .says("\"type\":\"connection\"")
        .says("\"object\":\"machine:sigma\"");
    s.through("connection", "machine:sigma", "machine")
        .await
        .says("machine:upsilon");

    // GAP work:q-relation-vocabulary — so the walk by SHAPE proves the two hosts are linked and cannot
    // say that one going down takes the other with it, which is the entire
    // content of the finding that collapsed a four-host outage into one.
    // Naming the link is served, and both ends here are entities: a `runs_on`
    // key declared to hold a reference is a relation the query walks from
    // either end, and the guest is then distinguishable from a host that is
    // merely near. The residual is the narrow one — the name lives on a KEY of
    // the record, never on the edge, and the five shapes stay closed.
    //   s.fact_about("machine:upsilon", "…", "runs-on", "machine:sigma").await;
    s.has_no_verb("depends_on", &["capture", "search"]).await;

    // A decision that constrains future work.
    s.add("project:jojobot-server", "The Server Build").await;
    s.fact(
        "project:jojobot-server",
        "do not run the crash test — the operator's call",
    )
    .await;

    // **And the incidents belong to the build**, which is a link a key carries
    // rather than a shape: `part_of` is declared to hold a reference to a
    // project, so the walk from either end is the key's own name.
    //
    // **The kind here is the LONGEST one there is**, and that is the point of
    // choosing it. A narrowed reference crosses to a store as one token — the
    // word, a colon, the kind — so the kinds do not all cost the same number of
    // characters, and a cell wide enough for most of them takes the shortest
    // spellings and refuses this one on the write. Every other declaration on
    // this surface names a shorter kind, so nothing a caller does would have
    // reached the boundary.
    s.call(
        "declare_type",
        json!({
            "name": "incident",
            "fields": [{ "key": "part_of", "holds": "reference:project" }],
        }),
    )
    .await
    .says("\"holds\":\"reference:project\"");
    s.event_with(
        "machine:sigma",
        "counted against the build it happened on",
        json!({ "part_of": "project:jojobot-server" }),
        &[],
    )
    .await;
    // It survived the round trip as written, which a narrowing that did not fit
    // its column could not do.
    // The read also offers the two hosts that stopped with it and are not linked to it.
    s.recall("machine:sigma")
        .await
        .says("\"part_of\":\"project:jojobot-server\"")
        .says("\"id\":\"machine:tau\"")
        .says("\"id\":\"machine:phi\"");

    // GAP work:q-decisions-carry-tradeoffs — it lands as a fact about a project, and a decision CAN have a
    // shape of its own: a declared type names the keys one carries, and a
    // search by type finds every thing answering it whether or not anybody
    // filed it that way. What nothing does is carry it to whoever next
    // proposes that step. A shape is something a reader asks for, so a
    // constraint still gets re-litigated by every session that does not know
    // to look.
    //   s.decided("project:jojobot-server", "do not run the crash test", binds: …).await;
    s.has_no_verb("decision", &["capture", "search"]).await;

    s.wrap("asked what the record could not answer").await;
}
