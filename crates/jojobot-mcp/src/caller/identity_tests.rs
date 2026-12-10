//! Identity policy at the caller boundary.

use crate::*;

/// **A memory write carries an identity, or it does not land.**
///
/// Every tool schema says the `sid` rides every call because it is what tells
/// jojobot which bot is asking, and rule 19 says the same. The memory writes
/// accepted `None` anyway and stored the write unattributed: `attributable`
/// resolves through `caller`, which answers Ok for a missing sid. A vanilla
/// session found this by trying, because nothing said it was allowed and
/// nothing said what it cost.
///
/// It sits under the trust machinery rather than beside it. `provenance`
/// answers who BACKS a claim; this is the separate question of who WROTE it,
/// and the answer could be nobody.
///
/// **There is no exemption, `add_entity` included.** The bootstrap loop that
/// once made one necessary is gone: every jojobot arrives with its default
/// identity, so the state where no bot exists to create the first bot is not
/// reachable.
///
/// **Reads are deliberately not here.** Rule 19 wants the sid on a read so
/// jojobot knows who is asking, and a read with no sid stays legal and
/// unattributed — it changes nothing, so there is nothing to attribute.
#[cfg(test)]
mod a_write_needs_an_identity {
    use super::*;
    use crate::harness::*;
    use crate::memory::testing::*;
    use crate::memory::{
        AddEntityArgs, CaptureArgs, ListEntitiesArgs, RetractArgs, SetCharterArgs, UpdateEntityArgs,
    };
    use rmcp::handler::server::wrapper::Parameters;

    /// What an anonymous write must come back with: a blocked answer naming the
    /// door, never a bare error and never a silent success (rule 68).
    fn refused(result: &crate::Answer, verb: &str) {
        let body = json_of(result);
        assert_eq!(
            body["status"], "blocked",
            "{verb} without a sid must be blocked, not an error and not a success: {body}"
        );
        assert_eq!(body["wrote"], false, "{verb} must not have written: {body}");
        assert!(
            body["how_to_proceed"]
                .as_str()
                .unwrap_or_default()
                .contains("start_here"),
            "{verb} must name the door a caller who has never booted can walk through: {body}"
        );
    }

    #[tokio::test]
    async fn every_memory_write_refuses_an_anonymous_caller() {
        let jojobot = handler();

        // The positive first, and everything below leans on it: with an
        // identity these same writes land. Without it the refusals could be
        // any other failure wearing the same shape.
        let sid = writing_as(&jojobot);
        let made = jojobot
            .add_entity(Parameters(add_args("place", "springfield", "Springfield")))
            .await
            .expect("an identified add_entity answers");
        assert_ne!(json_of(&made)["status"], "blocked", "{:?}", json_of(&made));
        let captured = jojobot
            .capture(Parameters(capture_args(
                "place:springfield",
                "has a water tower",
            )))
            .await
            .expect("an identified capture answers");
        let address = address_of(&json_of(&captured));

        // **Retract needs an input it would otherwise accept**, so that the arm
        // below refuses for one reason and a deleted gate cannot hide behind a
        // second one. A record nothing has taken back is such an input, and
        // identity is then the only thing left to refuse it for.
        let second = jojobot
            .capture(Parameters(capture_args(
                "place:springfield",
                "the inspector came by",
            )))
            .await
            .expect("a second identified capture answers");
        let second_address = address_of(&json_of(&second));

        // …and now the same writes with nobody behind them. **Every one is
        // built explicitly rather than through a builder**, because the
        // builders carry the fixture identity — reaching for one here is how
        // the first version of this test came to pass while proving nothing.
        refused(
            &jojobot
                .add_entity(Parameters(AddEntityArgs {
                    sid: None,
                    ..add_args("place", "shelbyville", "Shelbyville")
                }))
                .await
                .expect("add_entity answers"),
            "add_entity",
        );
        refused(
            &jojobot
                .capture(Parameters(CaptureArgs {
                    sid: None,
                    ..capture_args("place:springfield", "has a monorail")
                }))
                .await
                .expect("capture answers"),
            "capture",
        );
        refused(
            &jojobot
                .update_fact(Parameters(UpdateFactArgs {
                    sid: None,
                    ..update_args(&address)
                }))
                .await
                .expect("update_fact answers"),
            "update_fact",
        );
        refused(
            &jojobot
                .update_entity(Parameters(UpdateEntityArgs {
                    receipt_input: None,
                    reviewed: None,
                    request_id: None,
                    handle: "place:springfield".into(),
                    name: Some("Springfield Renamed".into()),
                    aliases: None,
                    source: None,
                    crm: None,
                    sets: None,
                    override_token: None,
                    override_reason: None,
                    sid: None,
                }))
                .await
                .expect("update_entity answers"),
            "update_entity",
        );
        refused(
            &jojobot
                .retract(Parameters(RetractArgs {
                    request_id: None,
                    address: second_address.clone(),
                    reason: None,
                    sid: None,
                    recorded_at: None,
                }))
                .await
                .expect("retract answers"),
            "retract",
        );
        refused(
            &jojobot
                .set_charter(Parameters(SetCharterArgs {
                    request_id: None,
                    bot: "bot:otto".into(),
                    prose: "a charter".into(),
                    sid: None,
                }))
                .await
                .expect("set_charter answers"),
            "set_charter",
        );

        // **The refusals wrote nothing**, which is the half a status check
        // cannot see — paired against the identified writes above, which are.
        let listed = json_of(
            &jojobot
                .list_entities(Parameters(ListEntitiesArgs {
                    kind: Some("place".into()),
                    parent: None,
                    offset: None,
                    sid: Some(sid.clone()),
                    reship: None,
                }))
                .await
                .expect("list_entities answers"),
        )
        .to_string();
        assert!(
            listed.contains("place:springfield"),
            "the identified write is on the board: {listed}"
        );
        assert!(
            !listed.contains("place:shelbyville"),
            "the anonymous write must have left nothing behind: {listed}"
        );
    }

    /// A merge needs identity even when both handles would otherwise be valid.
    #[tokio::test]
    async fn merge_refuses_an_anonymous_caller_without_folding_either_handle() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        for handle in [
            "person:milhouse",
            "person:alpha",
            "person:bart",
            "person:nelson",
        ] {
            let made = jojobot
                .add_entity(Parameters(add_args("person", handle, handle)))
                .await
                .expect("the fixture entity is created");
            assert_ne!(json_of(&made)["status"], "blocked", "{handle}");
        }
        let args =
            |duplicate: &str, survivor: &str, sid| crate::memory::merge_entities::MergeArgs {
                duplicate: duplicate.into(),
                survivor: survivor.into(),
                sid,
                reason: None,
                recorded_at: None,
                request_id: None,
            };
        let identified = jojobot
            .merge_entities(Parameters(args(
                "person:milhouse",
                "person:alpha",
                Some(sid.clone()),
            )))
            .await
            .expect("the identified merge answers");
        assert_ne!(
            json_of(&identified)["status"],
            "blocked",
            "{:?}",
            json_of(&identified)
        );
        let folded = json_of(
            &jojobot
                .recall(Parameters(crate::memory::RecallArgs {
                    sid: Some(sid.clone()),
                    ..recall_args("person:milhouse")
                }))
                .await
                .expect("the merged handle can be read"),
        );
        assert_eq!(folded["objects"][0]["status"], "merged", "{folded}");
        assert_eq!(
            folded["objects"][0]["merged_into"], "person:alpha",
            "{folded}"
        );

        let anonymous = jojobot
            .merge_entities(Parameters(args("person:bart", "person:nelson", None)))
            .await
            .expect("the anonymous merge answers");
        refused(&anonymous, "merge_entities");
        for handle in ["person:bart", "person:nelson"] {
            let body = json_of(
                &jojobot
                    .recall(Parameters(crate::memory::RecallArgs {
                        sid: Some(sid.clone()),
                        ..recall_args(handle)
                    }))
                    .await
                    .expect("the untouched handle can be read"),
            );
            let object = &body["objects"][0];
            assert_eq!(object["id"], handle, "{body}");
            assert!(object.get("merged_into").is_none(), "{body}");
            assert_ne!(object["status"], "merged", "{body}");
        }
    }

    /// **Every unidentified write refuses through ONE constructor.**
    ///
    /// The refusal has to separate two problems a caller cannot tell apart —
    /// "you have not booted", which `start_here` fixes, and "the session world
    /// is down", which nothing the caller does fixes. That separation lives in
    /// the wording, so a test cannot hold it without pinning our own prose,
    /// and a test that pins prose goes red when somebody improves a sentence.
    ///
    /// What IS structural is that there is one source for it. Pin that: a
    /// verb's refusal is byte-identical to [`session_unbound`], so no verb can
    /// grow a refusal of its own that says less. Improving the sentence moves
    /// both sides at once, which is the point.
    #[tokio::test]
    async fn an_unidentified_write_refuses_through_the_one_constructor() {
        let jojobot = handler();
        let body = json_of(
            &jojobot
                .capture(Parameters(CaptureArgs {
                    sid: None,
                    ..capture_args("place:springfield", "something")
                }))
                .await
                .expect("capture answers"),
        );
        assert_eq!(
            body,
            json_of(&crate::caller::session_unbound()),
            "a verb must refuse an unidentified write through the shared constructor: {body}"
        );
    }

    /// **Reads stay open, and this is the pair to the test above rather than an
    /// afterthought.** Rule 19 asks for the sid on a read so jojobot knows who
    /// is asking, not so it can refuse.
    #[tokio::test]
    async fn a_read_without_an_identity_is_still_answered() {
        let jojobot = handler();
        jojobot
            .add_entity(Parameters(add_args("place", "springfield", "Springfield")))
            .await
            .expect("setup");

        let body = json_of(
            &jojobot
                .list_entities(Parameters(ListEntitiesArgs {
                    kind: Some("place".into()),
                    parent: None,
                    offset: None,
                    sid: None,
                    reship: None,
                }))
                .await
                .expect("an anonymous read answers"),
        );
        assert_ne!(
            body["status"], "blocked",
            "an anonymous read must still be served: {body}"
        );
        assert!(
            body.to_string().contains("place:springfield"),
            "…and must actually carry the answer: {body}"
        );
    }
}
