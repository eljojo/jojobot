//! Live historical shapes read together after the native claims import.
//! Completed merge headers preserve the ledger claims. Lease renewal uses the
//! real heartbeat home while all historical lease rows stay unchanged.
use super::old_shapes::{badge, entity, field, record, record_id};
use super::*;
use jojobot_adapters::dolt::memory::DoltMemory;
use jojobot_domain::memory::{EntityId, NewFact};
use serde_json::Value;

const TAU: &str = "thing:tau";
const HOLDER: &str = "thing:upgrade-fixture-holder";
const HUSK: &str = "thing:upgrade-fixture-husk";
const HEIR: &str = "thing:upgrade-fixture-heir";
const LEASE: &str = "role:upgrade-fixture-holder";
const MAIL: &str = "0ldquot";
const WORDS: &str = "you said @thing:upgrade-fixture-thing#f1 once";
const NOTE_BOT: &str = "bot:upgrade-fixture-ledger";
const HELD_NOTE: &str = "release-notes";
const NEW_NOTE: &str = "search-matching-passages";

type LeaseRows = Vec<(i64, String, Option<String>)>;

struct Planted {
    restored: Restored,
    holder: String,
    old: String,
    tail_before: LeaseRows,
}

async fn old_mail(pool: &sqlx::MySqlPool, holder: &str) {
    let sender = badge(pool, "bot:assistant").await;
    sqlx::query(
        "INSERT INTO message (id, mailbox, ordinal, body, sender, sent_at, state,
                              sender_mail_waiting_at_send, posted_by_session)
         SELECT ?, 'assistant', COALESCE(MAX(ordinal), 0) + 1, ?, ?,
                '2026-10-08T13:55:00Z', 'new', 0, ? FROM message WHERE mailbox = 'assistant'",
    )
    .bind(MAIL)
    .bind(WORDS)
    .bind(sender)
    .bind(holder)
    .execute(pool)
    .await
    .expect("mail written before address quotations");
    sqlx::query("DELETE FROM store_pass WHERE name = 'mail mentions'")
        .execute(pool)
        .await
        .expect("the old body has not been lowered yet");
}

async fn old_classes(pool: &sqlx::MySqlPool) {
    entity(pool, TAU, "kstau1", None).await;
    record(pool, "kstau1", "the old bags and the newer bag beside them").await;
    for class in ["legacy", "own", "sets", "stays"] {
        field(pool, "kstau1", &format!("bag_{class}"), class, class).await;
    }
    field(pool, "kstau1", "donuts", "2", "sets").await;
}

async fn unstamped(pool: &sqlx::MySqlPool) {
    field(pool, "kstau1", "unstamped", "kept", "sets").await;
    sqlx::query(
        "UPDATE field_write SET written_at = NULL WHERE entity = 'kstau1'
                 AND `key` = 'unstamped'",
    )
    .execute(pool)
    .await
    .expect("a write from before the store stamped writes");
    sqlx::query("UPDATE fact_write SET written_at = NULL WHERE entity = 'kstau1'")
        .execute(pool)
        .await
        .expect("the record's write was unstamped too");
}

async fn forwarded(pool: &sqlx::MySqlPool) {
    for (handle, key) in [(HOLDER, "kshold"), (HUSK, "kshusk"), (HEIR, "ksheir")] {
        entity(pool, handle, key, None).await;
    }
    sqlx::query("UPDATE entity SET merged_into = ? WHERE id = ?")
        .bind(HEIR)
        .bind(HUSK)
        .execute(pool)
        .await
        .expect("the old fold's forwarding row");
    // The old link is stale; the fold itself is a complete, recorded merge.
    let event: Option<Option<i64>> = sqlx::query_scalar("SELECT MAX(merge_no) FROM merge_event")
        .fetch_optional(pool)
        .await
        .expect("the last recorded merge number");
    sqlx::query(
        "INSERT INTO merge_event (merge_no, ordinal, folded, survivor, merged_at)
                 VALUES (?, 0, 'kshusk', 'ksheir', '2026-10-08T14:02:10Z')",
    )
    .bind(event.flatten().unwrap_or(0) + 1)
    .execute(pool)
    .await
    .expect("the old fold's event, with no claims to map");
    record(
        pool,
        "kshold",
        "points at a thing an older fold left behind",
    )
    .await;
    field(pool, "kshold", "watches", "@#kshusk", "sets").await;
    // The index agrees with the old write; only the forward-repair pass can fix it.
    sqlx::query(
        "INSERT INTO field_link (entity, `key`, ordinal, target)
                 VALUES ('kshold', 'watches', 1, 'kshusk')",
    )
    .execute(pool)
    .await
    .expect("the old link row");
}

async fn describing(pool: &sqlx::MySqlPool) {
    for (name, key, holds, folds) in [
        ("legacy-starry", "starred", "number", "sum"),
        ("legacy-pantry", "subject", "text", "newest"),
        ("legacy-clean", "donuts", "number", "newest"),
    ] {
        sqlx::query(
            "INSERT INTO type_field (type_name, key_name, ordinal, holds, origin, folds,
                                            owner, required)
                     VALUES (?, ?, 1, ?, 'declared', ?, 'type', 0)",
        )
        .bind(name)
        .bind(key)
        .bind(holds)
        .bind(folds)
        .execute(pool)
        .await
        .expect("the declaration an older build accepted");
        sqlx::query(
            "INSERT INTO type_write (name, ordinal, written_at, fields)
                     VALUES (?, 1, '2026-08-01T00:00:00Z', ?)",
        )
        .bind(name)
        .bind(
            json!([{"key": key, "holds": holds, "folds": folds, "required": false,
                         "one_of": null}])
            .to_string(),
        )
        .execute(pool)
        .await
        .expect("the declaration's history");
    }
    field(pool, "kstau1", "starred", "3", "own").await;
}

async fn lease_tail(pool: &sqlx::MySqlPool, old: &str) -> Vec<(i64, String, Option<String>)> {
    let role = badge(pool, LEASE).await;
    let (newest, fact, class): (i64, String, String) = sqlx::query_as(
        "SELECT ordinal, fact_id, write_class FROM field_write WHERE entity = ?
                                         AND `key` = 'claimed_at' ORDER BY ordinal DESC LIMIT 1",
    )
    .bind(&role)
    .fetch_one(pool)
    .await
    .expect("the recorded lease's claim");
    let baseline: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM field_write WHERE entity = ? AND `key` = 'claimed_at'",
    )
    .bind(&role)
    .fetch_one(pool)
    .await
    .expect("the recording's lease history count");
    // Retain the recording's history and make room immediately below its newest row.
    sqlx::query(
        "UPDATE field_write SET ordinal = ordinal + 20, value = ?, written_at = ?
                 WHERE entity = ? AND `key` = 'claimed_at' AND ordinal = ?",
    )
    .bind(old)
    .bind(old)
    .bind(&role)
    .bind(newest)
    .execute(pool)
    .await
    .expect("the newest moment moves up, aged to require a renewal");
    let latest: jiff::Timestamp = old.parse().expect("the planted lease moment");
    for ordinal in 0..20_i64 {
        let moment = (latest - jiff::SignedDuration::from_mins(3 * (20 - ordinal))).to_string();
        sqlx::query(
            "INSERT INTO field_write (entity, `key`, ordinal, value, fact_id, written_at,
                                            write_class)
                     VALUES (?, 'claimed_at', ?, ?, ?, ?, ?)",
        )
        .bind(&role)
        .bind(newest + ordinal)
        .bind(&moment)
        .bind(&fact)
        .bind(&moment)
        .bind(&class)
        .execute(pool)
        .await
        .expect("a renewal the appending build left behind");
    }
    let rows = lease_rows(pool, &role).await;
    assert_eq!(
        rows.len() as i64,
        baseline + 20,
        "the planted tail adds twenty writes"
    );
    rows
}

async fn lease_rows(pool: &sqlx::MySqlPool, role: &str) -> Vec<(i64, String, Option<String>)> {
    sqlx::query_as(
        "SELECT ordinal, value, written_at FROM field_write
                    WHERE entity = ? AND `key` = 'claimed_at' ORDER BY ordinal",
    )
    .bind(role)
    .fetch_all(pool)
    .await
    .expect("each lease row's identity, value and stamp")
}

async fn rewritten_list(pool: &sqlx::MySqlPool) {
    let project = badge(pool, "project:upgrade-fixture-project").await;
    for (handle, key) in [
        ("work:theta", "ksthet"),
        ("work:iota", "ksiota"),
        ("work:kappa", "kskapp"),
        ("work:lambda", "kslamb"),
    ] {
        entity(pool, handle, key, Some(&project)).await;
    }
    let lists: [&[&str]; 3] = [
        &["ksiota", "kskapp", "kslamb"],
        &["kskapp", "kslamb"],
        &["kslamb"],
    ];
    for (at, members) in lists.into_iter().enumerate() {
        let ordinal = (at + 1) as i64;
        let id = format!("f{ordinal}");
        record_id(pool, "ksthet", &id, "the dependency list was shortened").await;
        let value = members
            .iter()
            .map(|id| jojobot_domain::memory::marked_stored_handle(id))
            .collect::<Vec<_>>()
            .join(", ");
        sqlx::query(
            "INSERT INTO field_write
            (entity, `key`, ordinal, value, fact_id, written_at, write_class)
            VALUES ('ksthet', 'depends_on', ?, ?, ?, '2026-10-08T14:02:10Z', 'sets')",
        )
        .bind(ordinal)
        .bind(value)
        .bind(id)
        .execute(pool)
        .await
        .expect("a whole list write");
        for target in members {
            sqlx::query(
                "INSERT INTO field_link (entity, `key`, ordinal, target)
                         VALUES ('ksthet', 'depends_on', ?, ?)",
            )
            .bind(ordinal)
            .bind(*target)
            .execute(pool)
            .await
            .expect("the list write's index");
        }
    }
}

async fn note_ledger(pool: &sqlx::MySqlPool) {
    entity(pool, NOTE_BOT, "ksnote", None).await;
    sqlx::query("INSERT INTO mailbox (name, owner) VALUES ('upgrade-fixture-ledger', ?)")
        .bind(NOTE_BOT)
        .execute(pool)
        .await
        .expect("the old bot's empty box");
    record(
        pool,
        "ksnote",
        "jojobot keeps here the release notes this bot has been told.",
    )
    .await;
    // These tags keep the earlier build's stored spelling.
    field(pool, "ksnote", "engine_record", "release_notes", "stays").await;
    field(pool, "ksnote", "release_notes_told", HELD_NOTE, "sets").await;
    // No message can mask a broken ledger reader by recovering this id from mail.
    let messages: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM message
                                          WHERE mailbox = 'upgrade-fixture-ledger'",
    )
    .fetch_one(pool)
    .await
    .expect("the new box's count");
    assert_eq!(messages, 0);
}

async fn unmarked_link(pool: &sqlx::MySqlPool) {
    let target = badge(pool, "bot:assistant").await;
    // The preceding rule stored a bare badge under a declared reference key.
    field(pool, "ksnote", "reports_to", &target, "sets").await;
    sqlx::query(
        "INSERT INTO field_link (entity, `key`, ordinal, target)
                 VALUES ('ksnote', 'reports_to', 1, ?)",
    )
    .bind(&target)
    .execute(pool)
    .await
    .expect("the preceding rule's link row");
    field(pool, "kstau1", "marked_control", "@#ksheir", "sets").await;
    sqlx::query(
        "INSERT INTO field_link (entity, `key`, ordinal, target)
                 VALUES ('kstau1', 'marked_control', 1, 'ksheir')",
    )
    .execute(pool)
    .await
    .expect("the already marked control");
}

fn reached(answer: &Value) -> Vec<String> {
    let mut handles: Vec<_> = answer["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|o| o["connected"].as_array().into_iter().flatten())
        .filter_map(|o| o["id"].as_str().map(str::to_string))
        .collect();
    handles.sort();
    handles
}

async fn read(surface: &Surface, verb: &str, args: Value) -> Value {
    let raw = surface.call(verb, args).await;
    serde_json::from_str(&raw).unwrap_or_else(|_| panic!("{verb} did not answer JSON"))
}

async fn completed_merges(pool: &sqlx::MySqlPool) {
    let memory = DoltMemory::open(pool.clone());
    for chain in [
        [
            ("thing:zeta", "ksmra1"),
            ("thing:eta", "ksmrb1"),
            ("thing:theta", "ksmrc1"),
        ],
        [
            ("thing:phi", "ksctla"),
            ("thing:chi", "ksctlb"),
            ("thing:psi", "ksctlc"),
        ],
    ] {
        for (handle, key) in chain {
            entity(pool, handle, key, None).await;
        }
        let [old, middle, last] = chain.map(|(handle, _)| EntityId(handle.into()));
        for content in ["kept the first ledger", "kept the second ledger"] {
            memory
                .seed_capture(NewFact::about(
                    middle.clone(),
                    content,
                    jiff::civil::date(2026, 9, 1),
                ))
                .await
                .expect("the historical claim rows")
                .written()
                .expect("the claim lands");
        }
        for (gone, kept) in [(&old, &middle), (&middle, &last)] {
            memory
                .seed_merge(
                    gone,
                    kept,
                    Some("filed twice"),
                    jiff::civil::date(2026, 9, 2),
                    &EntityId("bot:assistant".into()),
                    None,
                )
                .await
                .expect("the completed historical merge rows");
        }
    }
}

async fn prepared(label: &str) -> Planted {
    let restored = restore_the_fixture(label).await;
    let holder = std::fs::read_to_string(format!("{}/role_holder.txt", fixture_dir()))
        .expect("the recorded holder")
        .trim()
        .to_string();
    let old = (jiff::Timestamp::now() - jiff::SignedDuration::from_mins(10)).to_string();
    let mut store = open_the_store(&restored.state_dir, restored.store_port).await;
    let pool = store.pool();
    jojobot_adapters::dolt::migrate::run(pool)
        .await
        .expect("the planting schema");
    old_mail(pool, &holder).await;
    old_classes(pool).await;
    unstamped(pool).await;
    forwarded(pool).await;
    describing(pool).await;
    let tail_before = lease_tail(pool, &old).await;
    rewritten_list(pool).await;
    note_ledger(pool).await;
    unmarked_link(pool).await;
    completed_merges(pool).await;
    store.stop().await;
    Planted {
        restored,
        holder,
        old,
        tail_before,
    }
}

#[tokio::test]
async fn the_kitchen_sink_boots_once_and_reads_every_tolerated_shape() {
    let Planted {
        restored,
        holder,
        old,
        tail_before,
    } = prepared("kitchen-sink").await;
    let Restored {
        scratch,
        state_dir,
        store_port,
        git_ref,
        holder_key,
        held_before,
        ..
    } = restored;

    let booted = boot_current(&state_dir, store_port, &git_ref).await;
    let surface = Surface::connect(&format!("http://127.0.0.1:{}/mcp", booted.http_port))
        .await
        .expect("the one head boot");
    // Taking delivery can renew every role this run holds. Observe the boot's
    // old tail before making an authenticated call.
    let before = read(
        &surface,
        "recall",
        json!({"subject": LEASE, "history": "claimed_at", "history_most": 100}),
    )
    .await;
    let sid = holder_key.expect("the recording is of a build that keys its runs");
    // Collect independent observations before asserting, so a fault names its family
    // and also proves which other families still answered on the same boot.
    let mut results = Vec::new();
    let mail = read(
        &surface,
        "read_message",
        json!({"message_id": MAIL, "sid": sid}),
    )
    .await;
    results.push(("old-mail-address", mail["body"] == WORDS));
    let tau = read(&surface, "recall", json!({"subject": TAU})).await;
    let fields = &tau["objects"][0]["fields"];
    let claim = read(
        &surface,
        "recall",
        json!({"subject": TAU, "history_record": format!("{TAU}#f1"), "facts": false}),
    )
    .await;
    results.push((
        "legacy-write-classes",
        fields["bag_legacy"] == "legacy"
            && fields["bag_own"] == "own"
            && fields["bag_sets"] == "sets"
            && fields.get("bag_stays").is_none(),
    ));
    let holder_read = read(&surface, "recall", json!({"subject": HOLDER})).await;
    results.push((
        "forwarded-field-link",
        holder_read["objects"][0]["fields"]["watches"] == HEIR,
    ));
    let starry = read(&surface, "recall", json!({"answers_type": "legacy-starry"})).await;
    let pantry = read(&surface, "recall", json!({"answers_type": "legacy-pantry"})).await;
    let clean = read(&surface, "search", json!({"fits_type": "legacy-clean"})).await;
    results.push((
        "stored-describing-key",
        starry["status"] != "blocked"
            && starry["count"] == 0
            && starry.to_string().contains("starred")
            && pantry["status"] != "blocked"
            && pantry.to_string().contains("subject")
            && clean.to_string().contains(TAU),
    ));
    let out = read(
        &surface,
        "recall",
        json!({"subject": "work:theta",
        "follow": {"relation": "depends_on", "direction": "out"}}),
    )
    .await;
    let mut list_ok = reached(&out) == ["work:lambda"]
        && out["objects"][0]["fields"]["depends_on"] == "work:lambda";
    for (target, wanted) in [
        ("work:iota", false),
        ("work:kappa", false),
        ("work:lambda", true),
    ] {
        let answer = read(
            &surface,
            "recall",
            json!({"subject": target,
            "follow": {"relation": "depends_on", "direction": "in"}}),
        )
        .await;
        list_ok &= reached(&answer).contains(&"work:theta".to_string()) == wanted;
    }
    let ready = read(
        &surface,
        "recall",
        json!({"view": "ready", "subject": "work:theta"}),
    )
    .await;
    let blockers: Vec<_> = ready["objects"][0]["blocked_by"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| b["handle"].as_str())
        .collect();
    results.push((
        "rewritten-reference-list",
        list_ok && blockers == ["work:lambda"],
    ));
    let repaired = read(
        &surface,
        "recall",
        json!({"subject": "thing:theta", "facts": true}),
    )
    .await;
    let ledger_history = ["kept the first ledger", "kept the second ledger"]
        .iter()
        .all(|content| repaired.to_string().contains(*content));
    results.push(("retained-merge-history", ledger_history));
    let renewed = read(
        &surface,
        "journal",
        json!({"entry": "renewed the old lease tail", "sid": sid}),
    )
    .await;
    let after = read(
        &surface,
        "recall",
        json!({"subject": LEASE, "history": "claimed_at", "history_most": 100}),
    )
    .await;
    let rival = read(
        &surface,
        "start_here",
        json!({"bot": "assistant", "claim": "upgrade-fixture-holder",
                                                 "resume": "new", "brief": true}),
    )
    .await;
    results.push((
        "appended-lease-tail",
        before["objects"][0]["fields"]["claimed_at"] == old
            && before["objects"][0]["history"]["count"] == tail_before.len()
            && renewed["status"] != "blocked"
            && after["objects"][0]["fields"]["claimed_at"] != old
            && after["objects"][0]["history"]["count"] == tail_before.len()
            && rival["session"]["claim"]["status"] == "refused"
            && rival["session"]["claim"]["holder"] == holder,
    ));
    let unchanged: Vec<_> = held_before
        .into_iter()
        .filter(|(handle, key, _)| !(handle == LEASE && key == "claimed_at"))
        .collect();
    for (case, okay) in &results {
        if !okay {
            eprintln!("kitchen-sink {case}: RED");
        }
    }
    assert_every_thing_holds_what_it_held(&surface, &git_ref, &unchanged).await;
    surface.finish().await;
    booted.stop().await;

    let mut store = open_the_store(&state_dir, store_port).await;
    let (folded, _) = jojobot_adapters::testing::legacy::through_a_writer(store.pool()).await;
    let reads = folded.reads();
    let trail = reads
        .history(&EntityId(TAU.into()), "unstamped")
        .await
        .expect("the unstamped history");
    results.push((
        "null-written-at",
        fields["unstamped"] == "kept"
            && trail.len() == 1
            && trail[0].written_at.is_none()
            && claim["objects"][0]["record_history"]["writes"]
                .as_array()
                .is_some_and(|writes| {
                    writes.len() == 1
                        && writes[0]["nth"] == 1
                        && writes[0]["content"] == "the old bags and the newer bag beside them"
                        && writes[0].get("written_at").is_none()
                }),
    ));
    let role = badge(store.pool(), LEASE).await;
    let tail = lease_rows(store.pool(), &role).await;
    // Rule 743 keeps every old lease row and renews in the real heartbeat home.
    let older_intact = tail == tail_before;
    let heartbeats: Vec<(String,)> =
        sqlx::query_as("SELECT moment FROM role_lease_heartbeat WHERE role = ?")
            .bind(&role)
            .fetch_all(store.pool())
            .await
            .expect("the real heartbeat rows");
    let renewed_home = heartbeats.len() == 1
        && heartbeats[0].0 != old
        && after["objects"][0]["fields"]["claimed_at"].as_str() == Some(heartbeats[0].0.as_str());
    if let Some((_, okay)) = results
        .iter_mut()
        .find(|(case, _)| *case == "appended-lease-tail")
    {
        *okay &= older_intact && renewed_home;
    }
    let messages: Vec<String> = sqlx::query_scalar(
        "SELECT body FROM message
        WHERE mailbox = 'upgrade-fixture-ledger' AND sender = 'jojobot'",
    )
    .fetch_all(store.pool())
    .await
    .expect("the new messages in the old ledger's box");
    let sent: std::collections::BTreeSet<_> = messages
        .iter()
        .filter_map(|body| {
            body.trim_end()
                .lines()
                .last()
                .and_then(|line| line.strip_prefix("Notes: "))
        })
        .flat_map(|line| line.split(',').map(str::trim))
        .collect();
    let ledger = reads
        .fields(&EntityId(NOTE_BOT.into()))
        .await
        .expect("the retained ledger");
    results.push((
        "release-note-ledger",
        !sent.contains(HELD_NOTE)
            && sent.contains(NEW_NOTE)
            && ledger["release_notes_told"]
                .split(',')
                .map(str::trim)
                .any(|id| id == HELD_NOTE),
    ));
    store.stop().await;
    for (case, okay) in &results {
        eprintln!(
            "kitchen-sink {case}: {}",
            if *okay { "GREEN" } else { "RED" }
        );
    }
    assert_eq!(results.len(), 9, "every live tolerated family was observed");
    assert!(
        results.iter().all(|(_, okay)| *okay),
        "kitchen-sink observations: {results:?}; claim history={}",
        claim["objects"][0]["record_history"],
    );
    drop(scratch);
}
