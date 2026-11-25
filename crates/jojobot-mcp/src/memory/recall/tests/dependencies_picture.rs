//! **The dependency picture, as a caller reaches it**: the `ready` and `plan` views asked of one
//! named piece of work. Nothing else carries it.
use super::*;

/// A release `theta` over `sigma` and `tau`, which both need `phi`; `sigma` also needs
/// `omega`. One board of work a caller recognises, none of it finished.
async fn the_release(jojobot: &Jojobot, omega_status: &str) {
    work_with(jojobot, "work:phi", &[("status", "next")]).await;
    work_with(jojobot, "work:omega", &[("status", omega_status)]).await;
    work_with(
        jojobot,
        "work:sigma",
        &[("status", "next"), ("depends_on", "work:phi, work:omega")],
    )
    .await;
    work_with(
        jojobot,
        "work:tau",
        &[("status", "next"), ("depends_on", "work:phi")],
    )
    .await;
    work_with(
        jojobot,
        "work:theta",
        &[("status", "next"), ("depends_on", "work:sigma, work:tau")],
    )
    .await;
}

fn nodes_of(body: &serde_json::Value) -> Vec<String> {
    body["dependencies"]["nodes"]
        .as_array()
        .unwrap_or_else(|| panic!("the answer carries a picture: {body}"))
        .iter()
        .map(|node| node["handle"].as_str().expect("a handle").to_string())
        .collect()
}

fn node<'a>(body: &'a serde_json::Value, handle: &str) -> &'a serde_json::Value {
    body["dependencies"]["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .find(|node| node["handle"] == handle)
        .unwrap_or_else(|| panic!("{handle} is in the picture: {body}"))
}

/// **One read of the release answers every unfinished node once, with what frees what.** Phi is
/// under both parents and listed once; finishing it frees tau and, once omega is finished,
/// sigma too. The plan view answers the same picture as the ready view.
#[tokio::test]
async fn a_release_read_answers_the_whole_picture_once() {
    let jojobot = crate::harness::handler_shipped();
    the_release(&jojobot, "next").await;
    let body = ready_view(&jojobot, Some("work:theta")).await;
    assert_eq!(
        nodes_of(&body),
        [
            "work:theta",
            "work:sigma",
            "work:tau",
            "work:phi",
            "work:omega"
        ],
        "{body}"
    );
    assert_eq!(node(&body, "work:phi")["frees"], 1, "{body}");
    assert_eq!(node(&body, "work:omega")["frees"], 0, "{body}");
    assert_eq!(
        node(&body, "work:sigma")["needs"],
        serde_json::json!(["work:phi", "work:omega"]),
        "{body}"
    );
    assert_eq!(
        body["dependencies"]["leaves"],
        serde_json::json!(["work:phi", "work:omega"]),
        "{body}"
    );
    assert_eq!(
        body["dependencies"]["cycles"],
        serde_json::json!([]),
        "{body}"
    );

    let plan = recall_json(
        &jojobot,
        RecallArgs {
            view: Some("plan".into()),
            subject: Some("work:theta".into()),
            facts: None,
            sid: Some(writing_as(&jojobot)),
            ..recall_args("work:phi")
        },
    )
    .await;
    assert_eq!(
        plan["dependencies"], body["dependencies"],
        "the ready and the plan view answer one picture"
    );
}

/// **Finished work leaves the picture, and a freed dependant is counted.** With omega finished,
/// phi frees both sigma and tau.
#[tokio::test]
async fn finishing_a_dependency_changes_what_phi_frees() {
    let jojobot = crate::harness::handler_shipped();
    the_release(&jojobot, "done").await;
    let body = ready_view(&jojobot, Some("work:theta")).await;
    assert!(
        !nodes_of(&body).contains(&"work:omega".to_string()),
        "{body}"
    );
    assert_eq!(node(&body, "work:phi")["frees"], 2, "{body}");
}

/// **No picture unless one piece of work is named**, and none on any other view: the list of
/// ready work carries no `dependencies`, so no other read pays for it.
#[tokio::test]
async fn a_list_of_ready_work_carries_no_picture() {
    let jojobot = crate::harness::handler_shipped();
    the_release(&jojobot, "next").await;
    let body = ready_view(&jojobot, None).await;
    assert!(body.get("dependencies").is_none(), "{body}");
    let plain = recall_subject(&jojobot, "work:theta").await;
    assert!(plain.get("dependencies").is_none(), "{plain}");
}

/// A claims lender that counts how many times the State is asked.
struct CountedState {
    inner: std::sync::Arc<dyn jojobot_domain::log::claims::ClaimsLender>,
    lends: std::sync::atomic::AtomicUsize,
}

impl jojobot_domain::log::claims::ClaimsLender for CountedState {
    fn lend(&self, read: &mut dyn FnMut(&jojobot_domain::log::claims::State)) -> bool {
        self.lends.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.lend(read)
    }
}

/// **The picture of `root` over a store that has `chain` in order (each needs the next), with the
/// State reads it took.** `finished` names the handles that are done.
async fn picture_and_reads(
    chain: &[&str],
    finished: &[&str],
    bound: usize,
) -> (jojobot_domain::memory::dependencies::Picture, usize) {
    let jojobot = crate::harness::handler_shipped();
    for (at, handle) in chain.iter().enumerate().rev() {
        let status = if finished.contains(handle) {
            "done"
        } else {
            "next"
        };
        match chain.get(at + 1) {
            // Done is strict over needs, so work cannot be made done over a need that is
            // open: it is finished first and given the need afterwards, as work finished
            // before it came to need something is.
            Some(next) if finished.contains(handle) => {
                work_with(&jojobot, handle, &[("status", status)]).await;
                capture_ok(
                    &jojobot,
                    CaptureArgs {
                        provenance: Some("testimony".into()),
                        sets: Some([("depends_on".to_string(), next.to_string())].into()),
                        ..capture_args(handle, "needs the next one")
                    },
                )
                .await;
            }
            Some(next) => {
                work_with(
                    &jojobot,
                    handle,
                    &[("status", status), ("depends_on", next)],
                )
                .await
            }
            None => work_with(&jojobot, handle, &[("status", status)]).await,
        }
    }
    let counted = std::sync::Arc::new(CountedState {
        inner: jojobot
            .reads
            .claims_lender()
            .expect("the store lends a State"),
        lends: std::sync::atomic::AtomicUsize::new(0),
    });
    let reads =
        jojobot_domain::log::claims::Reads::new(counted.clone(), std::sync::Arc::new(|| Ok(())));
    let picture = crate::memory::needs::picture_of(
        &reads,
        &jojobot_domain::memory::EntityId(chain[0].into()),
        bound,
    )
    .await
    .expect("the picture reads")
    .expect("the root exists");
    (
        picture,
        counted.lends.load(std::sync::atomic::Ordering::SeqCst),
    )
}

/// **A cut picture reads only what it enters, and finished work is read once and not walked
/// through.** In a chain of six with room for two, the walk reads the two it enters and the one
/// they need, and names the third as unread. With the second one finished, the walk reads it to
/// learn that and goes no further.
#[tokio::test]
async fn a_cut_picture_and_finished_work_cost_only_what_the_walk_enters() {
    let chain = [
        "work:sigma",
        "work:tau",
        "work:upsilon",
        "work:omega",
        "work:theta",
        "work:phi",
    ];
    let (cut, reads) = picture_and_reads(&chain, &[], 2).await;
    assert_eq!(
        cut.nodes
            .iter()
            .map(|node| node.handle.as_str())
            .collect::<Vec<_>>(),
        ["work:sigma", "work:tau"]
    );
    assert_eq!(cut.unread, ["work:upsilon"]);
    assert_eq!(reads, 4, "the status words and three pieces of work");

    let (past, reads) = picture_and_reads(&chain, &["work:tau"], 100).await;
    assert_eq!(past.nodes.len(), 1, "{past:?}");
    assert_eq!(
        reads, 3,
        "the status words, sigma, and tau to learn it is done"
    );
}

/// **A finished root unblocks nothing, and the walk reads nothing of its dependants to say so.**
/// Five pieces of work need a finished one; the answer is empty and costs the status words and
/// the root, never the dependants.
#[tokio::test]
async fn a_finished_root_is_read_alone_and_unblocks_nothing() {
    let jojobot = crate::harness::handler_shipped();
    work_with(&jojobot, "work:phi", &[("status", "done")]).await;
    for dependant in ["omega", "theta", "upsilon", "tau", "sigma"] {
        work_with(
            &jojobot,
            &format!("work:{dependant}"),
            &[("status", "next"), ("depends_on", "work:phi")],
        )
        .await;
    }
    let counted = std::sync::Arc::new(CountedState {
        inner: jojobot
            .reads
            .claims_lender()
            .expect("the store lends a State"),
        lends: std::sync::atomic::AtomicUsize::new(0),
    });
    let reads =
        jojobot_domain::log::claims::Reads::new(counted.clone(), std::sync::Arc::new(|| Ok(())));
    let found = crate::memory::needs::unblocks_of(
        &reads,
        &jojobot_domain::memory::EntityId("work:phi".into()),
        100,
    )
    .await
    .expect("the walk reads")
    .expect("the root exists");
    assert!(found.nodes.is_empty(), "{found:?}");
    assert_eq!(
        counted.lends.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "the status words and the root, and nothing of the five that need it"
    );
}

/// **A release of `count` pieces of work under one root, read once**: how many pieces of work the
/// picture holds and how many times the State was asked to build it.
async fn state_reads_of_a_release(count: u64) -> (usize, usize) {
    let jojobot = crate::harness::handler_shipped();
    let parts = hostile_dependencies(&jojobot, count).await;
    work_with(
        &jojobot,
        "work:theta",
        &[("status", "next"), ("depends_on", &parts.join(", "))],
    )
    .await;
    let counted = std::sync::Arc::new(CountedState {
        inner: jojobot
            .reads
            .claims_lender()
            .expect("the store lends a State"),
        lends: std::sync::atomic::AtomicUsize::new(0),
    });
    let reads =
        jojobot_domain::log::claims::Reads::new(counted.clone(), std::sync::Arc::new(|| Ok(())));
    let picture = crate::memory::needs::picture_of(
        &reads,
        &jojobot_domain::memory::EntityId("work:theta".into()),
        1_000,
    )
    .await
    .expect("the picture reads")
    .expect("the root exists");
    (
        picture.nodes.len(),
        counted.lends.load(std::sync::atomic::Ordering::SeqCst),
    )
}

/// **The State is asked in proportion to the pieces of work, not their square.** A release of 30
/// and one of 79 under a root (31 and 80 nodes) are read, and each piece of work costs the same
/// number of State reads whichever release it is in.
#[tokio::test]
async fn a_release_costs_state_reads_in_proportion_to_its_size() {
    let (small_nodes, small) = state_reads_of_a_release(30).await;
    let (large_nodes, large) = state_reads_of_a_release(79).await;
    assert_eq!((small_nodes, large_nodes), (31, 80));
    assert_eq!(
        (small, large),
        (small_nodes + 1, large_nodes + 1),
        "one State read for each piece of work and one for the instance's status words"
    );
}

/// **What finishing a piece of work lets start**, read from that work as the root: sigma needs
/// phi and tau needs sigma, so finishing phi frees sigma and not tau; upsilon needs phi and omega,
/// so it is held by omega as well.
#[tokio::test]
async fn finishing_the_root_unblocks_the_first_dependant_and_not_one_with_a_second_input() {
    let jojobot = crate::harness::handler_shipped();
    work_with(&jojobot, "work:phi", &[("status", "next")]).await;
    work_with(&jojobot, "work:omega", &[("status", "next")]).await;
    work_with(
        &jojobot,
        "work:sigma",
        &[("status", "next"), ("depends_on", "work:phi")],
    )
    .await;
    work_with(
        &jojobot,
        "work:tau",
        &[("status", "next"), ("depends_on", "work:sigma")],
    )
    .await;
    work_with(
        &jojobot,
        "work:upsilon",
        &[("status", "next"), ("depends_on", "work:phi, work:omega")],
    )
    .await;
    let body = ready_view(&jojobot, Some("work:phi")).await;
    let unblocks = &body["dependencies"]["unblocks"];
    assert_eq!(
        unblocks["nodes"],
        serde_json::json!([
            {"handle": "work:sigma", "depth": 1, "freed": true},
            {"handle": "work:upsilon", "depth": 1, "freed": false},
            {"handle": "work:tau", "depth": 2, "freed": false},
        ]),
        "{body}"
    );
    assert_eq!(
        unblocks["freed"],
        serde_json::json!(["work:sigma"]),
        "{body}"
    );
    assert!(unblocks.get("unread").is_none(), "{body}");
}

/// **A claims lender and its reads, over a store that holds `noise` unrelated pieces of work and
/// one root with five dependants.** Returns how many times the State was asked to say what
/// finishing the root unblocks.
async fn state_reads_to_unblock(noise: u64) -> usize {
    let jojobot = crate::harness::handler_shipped();
    hostile_dependencies(&jojobot, noise).await;
    work_with(&jojobot, "work:phi", &[("status", "next")]).await;
    for dependant in ["sigma", "tau", "upsilon", "omega", "theta"] {
        work_with(
            &jojobot,
            &format!("work:{dependant}"),
            &[("status", "next"), ("depends_on", "work:phi")],
        )
        .await;
    }
    let counted = std::sync::Arc::new(CountedState {
        inner: jojobot
            .reads
            .claims_lender()
            .expect("the store lends a State"),
        lends: std::sync::atomic::AtomicUsize::new(0),
    });
    let reads =
        jojobot_domain::log::claims::Reads::new(counted.clone(), std::sync::Arc::new(|| Ok(())));
    let found = crate::memory::needs::unblocks_of(
        &reads,
        &jojobot_domain::memory::EntityId("work:phi".into()),
        1_000,
    )
    .await
    .expect("the walk reads")
    .expect("the root exists");
    assert_eq!(found.nodes.len(), 5);
    counted.lends.load(std::sync::atomic::Ordering::SeqCst)
}

/// **The State is asked in proportion to the dependants, not the corpus.** The same root with
/// the same five dependants costs the same State reads among 10 other pieces of work as among 60.
#[tokio::test]
async fn unblocking_costs_state_reads_by_dependants_and_not_by_corpus() {
    let small = state_reads_to_unblock(10).await;
    let large = state_reads_to_unblock(60).await;
    assert_eq!(small, large, "the corpus changed the cost");
    assert_eq!(
        small,
        3 + 2 * 5,
        "the status words, the root and who needs it, then each dependant and who needs it"
    );
}
