//! **A store that holds every saved form, and what the old build serves over it.** It grows a
//! copy of the shared recording, so that no other case meets the forms added here.
//!
//! The old build answers over a restore of the finished dump, which is what the new build
//! is given. Reading writes: a boot begins a run. Both sides write the same ones.
use std::path::Path;
use std::time::Duration;

use jojobot_exercise::surface::Surface;
use serde_json::json;

use super::{RecordingSurface, dump_the_store, old_binary, store};
#[path = "../upgrade_sweep/mod.rs"]
mod upgrade_sweep;

async fn serve(
    binary: &str,
    state_dir: &Path,
    store_port: u16,
    sink_url: &str,
) -> (tokio::process::Child, RecordingSurface) {
    let mut child = old_binary(binary, state_dir, store_port, sink_url, None);
    let serving = jojobot_adapters::testing::wait_for_serving_line(
        &mut child,
        jojobot_exercise::room::READY_TIMEOUT,
        "serving http://",
    )
    .await
    .unwrap_or_else(|failure| panic!("the old binary over the everything store {failure}"));
    let http_port = serving.port();
    let mut lines = serving.stdout;
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
    let surface = Surface::connect(&format!("http://127.0.0.1:{http_port}/mcp"))
        .await
        .expect("connecting to the old binary");
    (
        child,
        RecordingSurface {
            surface,
            handles: Default::default(),
            states_the_day: true,
        },
    )
}

async fn stop(mut child: tokio::process::Child, surface: RecordingSurface) {
    surface.surface.finish().await;
    let _ = child.start_kill();
    let _ = child.wait().await;
    // The store's lock is held until the server's process is gone.
    tokio::time::sleep(Duration::from_millis(500)).await;
}

/// The saved forms the shared recording does not make.
async fn seed(surface: &RecordingSurface) {
    let booted = surface
        .must(
            "start_here",
            json!({"bot": "assistant", "brief": true, "resume": "new"}),
        )
        .await
        .expect("a session to seed with");
    let sid = booted["session"]["sid"].clone();
    super::add_screened(
        surface,
        json!({"kind": "thing", "handle": "epsilon", "name": "Epsilon",
               "aliases": ["Zeta"], "source": "test", "sid": sid}),
    )
    .await
    .expect("a thing with an alias");
    super::add_screened(
        surface,
        json!({"kind": "list", "handle": "upsilon", "name": "Upsilon", "source": "test",
               "sid": sid}),
    )
    .await
    .expect("a list");
    let entry = surface
        .must(
            "capture",
            json!({"subject": "list:upsilon", "content": "kappa", "sid": sid}),
        )
        .await
        .expect("a list entry");
    surface
        .must(
            "capture",
            json!({"subject": "list:upsilon", "content": "lambda",
                   "tick": {"entry": entry["address"], "act": "done"}, "sid": sid}),
        )
        .await
        .expect("a tick");
    let taken_back = surface
        .must(
            "capture",
            json!({"subject": "thing:epsilon", "content": "omicron happened", "sid": sid}),
        )
        .await
        .expect("a claim to take back");
    surface
        .must(
            "retract",
            json!({"address": taken_back["address"], "reason": "sigma", "sid": sid}),
        )
        .await
        .expect("a retraction");
    surface
        .must(
            "wrap_session",
            json!({"sid": sid, "story": "seeded the remaining saved forms"}),
        )
        .await
        .expect("the seeding run wraps");
}

/// Record `everything_dump.sql` and `everything.json` beside the shared dump. A release that
/// keeps its runs in rows is not the last deploy, so nothing is recorded for it.
pub(super) async fn record(binary: &str, fixture_dir: &Path, sink_url: &str) {
    let shared = fixture_dir.join("doltdump.sql");
    let (scratch, port) = upgrade_sweep::restore(&shared, "seed").await;
    let mut probe = jojobot_adapters::dolt::Dolt::start(&scratch.0.join("db"), port)
        .await
        .expect("the restored store comes up");
    let in_rows = store::has_table(probe.pool(), "session").await;
    probe.stop().await;
    if in_rows {
        eprintln!("a session table: no everything recording is made");
        return;
    }
    let (child, surface) = serve(binary, &scratch.0, port, sink_url).await;
    seed(&surface).await;
    // The names the seeds used, so that a name a listing leaves out is still asked for.
    let mut seeds = surface.handles.lock().expect("seed inventory lock").clone();
    let fields: serde_json::Value = serde_json::from_slice(
        &std::fs::read(fixture_dir.join("served_fields.json")).expect("the shared field oracle"),
    )
    .expect("the field oracle is JSON");
    seeds.extend(
        fields["handles"]
            .as_array()
            .expect("the seed handles")
            .iter()
            .map(|handle| handle.as_str().expect("a handle").to_string()),
    );
    stop(child, surface).await;
    let dump = dump_the_store(&scratch.0).await;
    let grown = fixture_dir.join("everything_dump.sql");
    std::fs::copy(dump, &grown).expect("the grown dump is kept");

    let (scratch, port) = upgrade_sweep::restore(&grown, "old").await;
    let today = jiff::Timestamp::now()
        .to_zoned(jiff::tz::TimeZone::UTC)
        .date()
        .to_string();
    let (child, surface) = serve(binary, &scratch.0, port, sink_url).await;
    let answers = upgrade_sweep::sweep(&surface.surface, &today, &seeds).await;
    stop(child, surface).await;
    record_freeze(binary, fixture_dir, &grown, sink_url).await;
    std::fs::write(
        fixture_dir.join("everything.json"),
        serde_json::to_vec_pretty(&json!({"today": today, "seeds": seeds, "answers": answers}))
            .expect("the answers are JSON"),
    )
    .expect("the answers are recorded beside the dump");
}

/// Record `proofs_dump.sql` and `proofs.json`: what the freeze proofs read, in a store of
/// their own, so that the comparison of everything does not move.
///
/// It holds a bot with unread mail that is folded into another bot, and one request that
/// writes in two parts. **The request is the last write**, so that a case can cut the log
/// between the parts, which is what a stop between them leaves.
async fn record_freeze(binary: &str, fixture_dir: &Path, grown: &Path, sink_url: &str) {
    let (scratch, port) = upgrade_sweep::restore(grown, "freeze").await;
    let (child, surface) = serve(binary, &scratch.0, port, sink_url).await;
    let booted = surface
        .must(
            "start_here",
            json!({"bot": "assistant", "brief": true, "resume": "new"}),
        )
        .await
        .expect("a session for the freeze proofs");
    let sid = booted["session"]["sid"].clone();
    for (handle, name) in [("rho", "A Folded Bot"), ("tau", "A Surviving Bot")] {
        super::add_screened(
            &surface,
            json!({"kind": "bot", "handle": handle, "name": name, "source": "test",
                   "sid": sid}),
        )
        .await
        .expect("a bot for the fold");
    }
    let posted = surface
        .must(
            "post_message",
            json!({"to": "rho", "body": "sigma waits", "sid": sid}),
        )
        .await
        .expect("a message the folded bot does not read");
    surface
        .must(
            "merge_entities",
            json!({"duplicate": "bot:rho", "survivor": "bot:tau", "sid": sid}),
        )
        .await
        .expect("the bot with unread mail is folded");
    let halved = json!({"entry": "omicron", "focus": "upsilon", "sid": sid,
                        "request_id": "upgrade-fixture-halved"});
    surface
        .must("journal", halved.clone())
        .await
        .expect("a beat that writes in two parts");
    stop(child, surface).await;
    let dump = dump_the_store(&scratch.0).await;
    std::fs::copy(dump, fixture_dir.join("proofs_dump.sql")).expect("the proofs dump is kept");
    std::fs::write(
        fixture_dir.join("proofs.json"),
        serde_json::to_vec_pretty(&json!({
            "survivor": "tau",
            "message_id": posted["id"],
            "halved": halved,
        }))
        .expect("the proofs are JSON"),
    )
    .expect("the proofs are recorded beside the dump");
}
