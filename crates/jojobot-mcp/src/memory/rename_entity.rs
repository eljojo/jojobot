//! `rename_entity` — Move a handle: a new slug, a new kind, a new parent, or any two together.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

pub(crate) mod descriptions;

use jojobot_domain::log::claims::turn::Turn;
use jojobot_domain::log::claims::{RenameInputs, RenameRequest};
use serde_json::{Map, Value, json};

use super::declined::TokenSlot;
use super::thing::member;
use super::writing::{Halt, Writing};
use super::written::*;
use super::*;
use crate::changed::Changed;

mod args;
pub use args::RenameEntityArgs;

impl Jojobot {
    pub(crate) fn rename_entity_router() -> ToolRouter<Self> {
        ToolRouter::new().with_route((Self::rename_entity_tool_attr(), Self::rename_entity))
    }

    #[tool]
    #[doc = descriptions::description!()]
    pub(crate) async fn rename_entity(
        &self,
        Parameters(args): Parameters<RenameEntityArgs>,
    ) -> Result<Answer, McpError> {
        Halt::settle(self.rename_entity_call(args).await)
    }

    async fn rename_entity_call(&self, args: RenameEntityArgs) -> Result<Answer, Halt> {
        let mut call = self.writing("rename_entity", args.sid.as_deref()).await?;
        let named = self.row_handle(&EntityId::person(&args.handle)).await;
        let from = named.map_err(|e| call.declined(e))?;
        // **Always fully qualified — no bare-slug convenience here.** A
        // capture's subject reads a bare slug as `person:` because that is
        // the ordinary case; a rename's destination has no ordinary case, so
        // guessing a kind would be guessing the caller's intent about the
        // one thing this call exists to let them state.
        let to = EntityId(args.to.trim().to_string());
        let parent = args.parent.as_deref().map(EntityId::person);
        let date = call.day(args.recorded_at.as_deref()).await?;
        call.watch(&from).await;
        let allowed = jojobot_domain::memory::Override::new(
            args.override_token.as_deref(),
            args.override_reason.as_deref(),
        );
        let run = Some(call.caller.sid.as_str());
        let actor = jojobot_domain::actor::Actor::Bot(call.caller.bot.clone());
        let job = self.capture_job(&actor, std::sync::Arc::clone(&call.reads));
        let renaming = self
            .writes
            .rename_entity(&from, &to, parent, date, allowed, run);
        let renaming = jojobot_domain::log::claims::job::within(job, renaming);
        let renamed = renaming.await.map_err(|e| call.declined(e))?;
        match renamed {
            Guarded::Written(entity) => self.renamed(call, &from, entity).await,
            // **A parent refusal is not a near miss, and saying it is offers
            // a way forward that leads back to the same wall.** Neither of
            // these is overridable: a parent must already exist, because
            // nothing is created as a side effect of renaming something
            // else, and nothing is its own parent. The near-miss sentence
            // tells a caller to re-call with a token, and a caller who does
            // is refused again and minted another. Rule 68 is about a way
            // FORWARD. Mirrors `add_entity`'s own two arms below.
            Guarded::Blocked {
                attempted,
                candidates,
            } if candidates
                .iter()
                .any(|c| c.reason == guard::MatchReason::SelfParent) =>
            {
                Ok(blocked_body(
                    "RenameEntity",
                    &attempted,
                    &candidates,
                    format!(
                        "Nothing was renamed. '{attempted}' names itself as its parent, and \
                         nothing is its own parent. No override_token lifts this. Name the \
                         entity this one sits under, or leave parent off to leave the current \
                         parent alone."
                    ),
                ))
            }
            Guarded::Blocked {
                attempted,
                candidates,
            } if attempted != to => Ok(blocked_body(
                "RenameEntity",
                &attempted,
                &candidates,
                format!(
                    "Nothing was renamed. '{attempted}' is the parent this call named, and it \
                     is not an entity jojobot knows. No override_token lifts this: nothing is \
                     created as a side effect of renaming something else. Create '{attempted}' \
                     with its own add_entity call first, then re-call this one — or drop the \
                     parent to leave '{from}' under its current parent."
                ),
            )),
            Guarded::Blocked {
                attempted,
                candidates,
            } => {
                // **Each candidate carries what tells it apart**, when anyone said.
                let near = candidates.clone();
                let candidates = self
                    .reads
                    .at(|state| told_apart(state, candidates))
                    .unwrap_or(near);
                Ok(blocked_result(
                    &attempted,
                    &candidates,
                    Blocked::Renaming(TokenSlot::from(&args)),
                ))
            }
        }
    }

impl Jojobot {
    async fn renamed(
        &self,
        call: super::writing::Writing<'_>,
        from: &EntityId,
        entity: Entity,
    ) -> Result<Answer, Halt> {
        call.beat(entity.id.as_str()).await;
        // **The other half of a rename**: every handle THIS PROCESS already holds for `from` has to move
        // too, or it keeps attributing everything it does to the
        // identity that just stopped answering to that name.
        // Nothing on the write path knows this registry exists, so
        // it is not something `Memory::rename_entity` could have
        // done for us.
        self.registry.rebind_bot(from, &entity.id);
        let mut body = entity_json(&entity);
        if let Some(obj) = body.as_object_mut() {
            if entity.kind == EntityKind::BOT {
                obj.insert(
                    "mailbox".into(),
                    jojobot_domain::mailbox::box_name(&entity.id).into(),
                );
            }
            // **A rename moves the handle and never the display name**, so a
            // reslug leaves the old words on the thing. Said only when the name
            // does not already spell the new slug: then nothing was left behind.
            if from.slug() != entity.id.slug()
                && jojobot_domain::memory::guard::slugify(&entity.name) != entity.id.slug()
            {
                obj.insert(
                    "name_note".into(),
                    format!(
                        "The slug changed and the display name did not: it still reads \
                         '{}'. update_entity's `name` changes it.",
                        entity.name
                    )
                    .into(),
                );
            }
        }
        call.receipt(body, changed.layers())
    }
}

/// **The whole rename, over one State**: the handle, the reason it was let through and the box.
fn renamed_thing(
    turn: &mut Turn<'_>,
    mut request: RenameRequest,
    slot: TokenSlot,
) -> Result<(Renamed, String), Refused> {
    let was = turn.now.clone();
    // A number names the member that holds it, and every other name is kept as sent.
    let from = member(&was, &request.from)?;
    // A thing that cannot be read is renamed all the same, and the receipt says
    // what moved on it was not read.
    let before = scan(&was, &from).ok();
    request.from = from.clone();
    request.inputs.mailboxes = Some(Ok(turn.boxes()));
    let entity = turn
        .rename(&request)
        .map_err(|refused| not_renamed(&was, refused, &request, slot))?;
    let mailbox = turn.move_box(&entity.id)?;
    let changed = match (before, scan(&turn.now, &entity.id)) {
        (Some(before), Ok(after)) => Changed::of_thing(before.as_ref(), after.as_ref()),
        _ => Changed::not_read(),
    };
    let mut landed: Map<String, Value> = [("handle".to_string(), json!(entity.id.as_str()))]
        .into_iter()
        .collect();
    if let Some(mailbox) = &mailbox {
        landed.insert("mailbox".into(), mailbox.as_str().into());
    }
    let renamed = Renamed {
        from,
        entity,
        mailbox,
        changed,
    };
    Ok((renamed, Value::Object(landed).to_string()))
}

/// **Why a thing was not renamed**: what the new name resembles, or the parent it named.
fn not_renamed(
    state: &jojobot_domain::log::claims::State,
    refused: MemoryError,
    request: &RenameRequest,
    slot: TokenSlot,
) -> Refused {
    let MemoryError::Blocked {
        attempted,
        candidates,
    } = refused
    else {
        return refused.into();
    };
    // **A parent refusal is not a near miss, and saying it is offers a way
    // forward that leads back to the same wall.** Neither of these two is
    // overridable: a parent must already exist, because nothing is created as a
    // side effect of renaming something else, and nothing is its own parent.
    // Rule 68 is about a way FORWARD.
    let why = if candidates
        .iter()
        .any(|near| near.reason == guard::MatchReason::SelfParent)
    {
        format!(
            "Nothing was renamed. '{attempted}' names itself as its parent, and nothing is its \
             own parent. No override_token lifts this. Name the entity this one sits under, or \
             leave parent off to leave the current parent alone."
        )
    } else if attempted != request.to {
        let from = &request.from;
        format!(
            "Nothing was renamed. '{attempted}' is the parent this call named, and it is not an \
             entity jojobot knows. No override_token lifts this: nothing is created as a side \
             effect of renaming something else. Create '{attempted}' with its own add_entity \
             call first, then re-call this one — or drop the parent to leave '{from}' under its \
             current parent."
        )
    } else {
        // **Each candidate carries what tells it apart**, when anyone said.
        let near = told_apart(state, candidates);
        return Refused::Said(blocked_result(&attempted, &near, Blocked::Renaming(slot)));
    };
    Refused::Said(blocked_body("RenameEntity", &attempted, &candidates, why))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::with_args;
    use crate::harness::*;
    use crate::memory::testing::*;
    use serde_json::json;

    fn args(handle: &str, to: &str, sid: &str) -> serde_json::Value {
        json!({"handle": handle,"to": to,"sid": sid})
    }

    /// A rename onto a name the index already holds comes back blocked, the
    /// same shape a creation's or a relabel's collision does — the guard
    /// cannot be side-stepped by renaming onto a contested handle.
    #[tokio::test]
    async fn a_rename_onto_an_existing_handle_is_blocked() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        jojobot
            .call("add_entity", add_args("person", "alpha", "Alpha"))
            .await
            .expect("add ok");
        jojobot
            .call("add_entity", add_args("person", "zenith", "Zenith"))
            .await
            .expect("add ok");

        let result = jojobot
            .call("rename_entity", args("person:zenith", "person:alpha", &sid))
            .await
            .expect("the call succeeds; the guard answers in the body");
        let body = blocked(&result);
        assert_eq!(body["attempted"], "person:alpha");
        assert_eq!(body["candidates"][0]["handle"], "person:alpha");
        assert_eq!(body["candidates"][0]["reason"], "exact-handle");

        // …and nothing moved.
        let listed = json_of(
            &jojobot
                .call("list_entities", json!({"kind": "person"}))
                .await
                .expect("list ok"),
        );
        let names: Vec<&str> = listed["entities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["Alpha", "Zenith"]);
    }

    /// **The positive `a_rename_onto_an_existing_handle_is_blocked` needs**:
    /// a near miss on the DESTINATION, not an exact collision, is the
    /// refusal that IS overridable, and its own token really lifts it.
    /// Without this, `Blocked::Renaming`'s promising arm was proven to
    /// refuse correctly but never proven to keep the promise it makes —
    /// only its exact-collision sibling and its two unoverridable parent
    /// refusals had a round trip.
    #[tokio::test]
    async fn a_rename_near_miss_on_the_destination_is_lifted_by_its_own_token() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        jojobot
            .call("add_entity", add_args("person", "alpha", "Alpha"))
            .await
            .expect("add ok");
        jojobot
            .call("add_entity", add_args("person", "beta", "Beta"))
            .await
            .expect("add ok");

        let rename = |token: Option<String>| {
            with_args(
                args("person:beta", "person:alphaa", &sid),
                json!({"override_token": token}),
            )
        };

        let result = jojobot
            .call("rename_entity", rename(None))
            .await
            .expect("the call succeeds; the guard answers in the body");
        let body = blocked(&result);
        assert_eq!(body["attempted"], "person:alphaa");
        assert_eq!(body["candidates"][0]["handle"], "person:alpha");
        assert_eq!(body["candidates"][0]["reason"], "near-slug");
        let how = body["how_to_proceed"]
            .as_str()
            .expect("a blocked answer says how to proceed");
        assert!(
            how.contains(OFFERS_A_TOKEN),
            "a near miss on the destination is lifted by a token: {body}",
        );
        let token = how
            .split_once(OFFERS_A_TOKEN)
            .and_then(|(_, rest)| rest.split_once('"'))
            .expect("the advice hands over the token it mints")
            .0
            .to_string();

        // A token nobody minted must not move it — without this half, the
        // assertion below holds identically on a build that accepts any
        // string.
        let invented = json_of(
            &jojobot
                .call("rename_entity", rename(Some("0000000000000000".into())))
                .await
                .expect("the call succeeds; the guard answers in the body"),
        );
        assert_eq!(
            invented["status"], "blocked",
            "a token nobody minted moves nothing: {invented}"
        );

        let forced = json_of(
            &jojobot
                .call("rename_entity", rename(Some(token)))
                .await
                .expect("confirmed rename ok"),
        );
        assert_ne!(forced["status"], "blocked");
        assert_eq!(forced["id"], "person:alphaa");
    }

    /// `rename_entity` moves the handle and leaves the metadata alone.
    #[tokio::test]
    async fn rename_entity_moves_the_handle_through_the_handler() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        jojobot
            .call("add_entity", add_args("thing", "red-bike", "Red Bike"))
            .await
            .expect("add ok");

        let renamed = json_of(
            &jojobot
                .call(
                    "rename_entity",
                    args("thing:red-bike", "work:red-bike", &sid),
                )
                .await
                .expect("rename ok"),
        );
        assert_eq!(renamed["id"], "work:red-bike", "{renamed}");
        assert_eq!(renamed["name"], "Red Bike", "the metadata rides along");
    }

    /// **A reslug leaves the display name as it was, and the receipt says so.**
    /// The note names the verb that changes it. The negative half rides in the
    /// next two cases: a retype that keeps the slug, and a reslug onto the
    /// slug the name already spells, both say nothing.
    #[tokio::test]
    async fn a_reslug_that_leaves_the_name_behind_says_how_to_change_it() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        jojobot
            .call("add_entity", add_args("thing", "red-bike", "Red Bike"))
            .await
            .expect("add ok");

        let renamed = json_of(
            &jojobot
                .call(
                    "rename_entity",
                    args("thing:red-bike", "thing:road-bike", &sid),
                )
                .await
                .expect("rename ok"),
        );
        assert_eq!(renamed["id"], "thing:road-bike", "{renamed}");
        assert_eq!(renamed["name"], "Red Bike", "the name stays: {renamed}");
        let note = renamed["name_note"]
            .as_str()
            .unwrap_or_else(|| panic!("a reslug that left the name says so: {renamed}"));
        assert!(note.contains("update_entity"), "{renamed}");
    }

    /// The negative half of the case above: a rename that changes no slug, and
    /// a reslug onto the slug the display name already spells, leave the name
    /// where the caller wants it, so the receipt carries no note.
    #[tokio::test]
    async fn a_rename_that_matches_the_name_or_keeps_the_slug_says_nothing_of_it() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        jojobot
            .call("add_entity", add_args("thing", "fat-bike", "Gravel Bike"))
            .await
            .expect("add ok");

        let reslugged = json_of(
            &jojobot
                .call(
                    "rename_entity",
                    args("thing:fat-bike", "thing:gravel-bike", &sid),
                )
                .await
                .expect("rename ok"),
        );
        assert_eq!(reslugged["id"], "thing:gravel-bike", "{reslugged}");
        assert!(reslugged.get("name_note").is_none(), "{reslugged}");

        // The name here does NOT spell the slug, so only the unchanged slug
        // keeps the note away.
        jojobot
            .call("add_entity", add_args("thing", "red-bike", "Crimson Cycle"))
            .await
            .expect("add ok");
        let retyped = json_of(
            &jojobot
                .call(
                    "rename_entity",
                    args("thing:red-bike", "work:red-bike", &sid),
                )
                .await
                .expect("rename ok"),
        );
        assert_eq!(retyped["id"], "work:red-bike", "{retyped}");
        assert_eq!(retyped["name"], "Crimson Cycle", "{retyped}");
        assert!(retyped.get("name_note").is_none(), "{retyped}");
    }

    /// 🚨 **A handle minted before a rename keeps working under the NEW
    /// identity, for the rest of the process — not just on the next
    /// restart.**
    ///
    /// Nothing in the write path touches this process's own cache of who a
    /// handle answers to, so a `sid` the door handed out before the rename
    /// used to go on attributing everything it did to the bot that had just
    /// stopped answering to that name. Proven the same way the mailbox case
    /// is: by what the OLD `sid` can still reach, never by inspecting the
    /// registry directly. `read_mailbox` is the read that makes the drift
    /// visible — it resolves the caller's OWN box by `caller.bot`, so a
    /// stale identity reads as "no box" the moment the old name's box has
    /// already moved.
    #[tokio::test]
    async fn a_renamed_bots_old_sid_keeps_working_as_the_new_identity() {
        let jojobot = handler();
        jojobot
            .call("add_entity", add_args("bot", "gamma", "Gamma"))
            .await
            .expect("add ok");
        let writer = booted(&jojobot, "gamma").await;

        let renamed = json_of(
            &jojobot
                .call("rename_entity", args("bot:gamma", "bot:sigma", &writer))
                .await
                .expect("rename ok"),
        );
        assert_eq!(renamed["id"], "bot:sigma", "{renamed}");

        // Somebody else posts to the NEW handle, after the rename.
        crate::mailboxes::testing::ensure_bot(&jojobot, "otto").await;
        let other = writing_as(&jojobot);
        let posted = jojobot
            .call(
                "post_message",
                json!({"to": "sigma","body": "mail sent after the rename","sid": other}),
            )
            .await
            .expect("post ok");
        assert_ne!(
            json_of(&posted)["status"],
            "blocked",
            "{}",
            text_of(&posted)
        );

        // The SAME handle the door gave out before the rename reads it —
        // proof that this process now attributes it to sigma, not gamma.
        let mail = json_of(
            &jojobot
                .call("read_mailbox", json!({"counts_only": true,"sid": writer}))
                .await
                .expect("read_mailbox ok"),
        );
        assert_eq!(
            mail["mailbox"], "sigma",
            "the old handle must open sigma's box, not gamma's, which no longer exists: {mail}",
        );
        assert_eq!(
            mail["counts"]["new"], 1,
            "and it must be sigma's actual mail, not an empty or broken box: {mail}",
        );
    }

    /// 🚨 **A rename survives a RESTART: the renamed bot's session is still
    /// found and still resumable under its new name, on a fresh registry
    /// that never saw the rename happen.**
    ///
    /// This is the one thing `a_renamed_bots_old_sid_keeps_working_as_the_
    /// new_identity` cannot prove: that test's registry lives through the
    /// rename in memory, which is exactly what a restart throws away. Here
    /// the session store is wrapped in the real production decorator
    /// (`session::mention::Mentioning`) instead of the bare fake `handler()`
    /// uses, because the bare fake is what every other verb test wants —
    /// isolated from mention/badge resolution — and this is the one case
    /// that is ABOUT that resolution surviving the trip through a card.
    #[tokio::test]
    async fn a_renamed_bots_session_survives_a_restart() {
        use crate::session::testing::journal_entry;

        let (jojobot, memory) = crate::session::testing::with_sessions_port_and_memory();
        crate::harness::seed_bot_in(&memory, "gamma").await;

        let writer = booted(&jojobot, "gamma").await;
        journal_entry(&jojobot, &writer, "before the rename").await;

        jojobot
            .call("rename_entity", args("bot:gamma", "bot:sigma", &writer))
            .await
            .expect("rename ok");

        // A restart: the same log, a FRESH registry that never observed the rename — exactly
        // what the composition root builds after a process restart, per
        // `sid::SessionRegistry::rebuild_from_log`. The bot of each run is read back as the
        // handle it wears now, never the bare badge the run itself carries.
        let restarted = crate::session::testing::connection_sharing(memory, Arc::default());

        // Booted under the NEW name, offered the OLD handle as the resume
        // answer — and it resumes, with the OLD story intact.
        let name = run_name(&jojobot, &writer);
        let resumed = boot_answering(&restarted, "sigma", &writer).await;
        assert_eq!(
            run_of(&resumed),
            Some(name),
            "the same run, still addressed by the same name after a restart: {resumed}",
        );
        assert_ne!(
            sid_of(&resumed).as_deref(),
            Some(writer.as_str()),
            "a resume hands the run a new key: {resumed}",
        );
        assert_eq!(
            resumed["session"]["session"]["chronology"][0]["text"], "before the rename",
            "{resumed}",
        );
    }

    /// How a refusal HANDS OVER a token, which is the thing a caller can act
    /// on — as against merely naming the argument to say no token applies.
    const OFFERS_A_TOKEN: &str = "override_token: \"";

    /// **A refusal about the PARENT says what repairs it, and does not offer
    /// a token that cannot lift it.**
    ///
    /// Mirrors `add_entity`'s own
    /// `a_parent_refusal_does_not_offer_a_token_that_cannot_lift_it`: before
    /// this fix, every `Guarded::Blocked` from `rename_entity` — the
    /// destination colliding, or the parent being unusable — wore the same
    /// near-miss sentence, which tells a caller to re-call with an
    /// `override_token`. Neither parent refusal is overridable: a parent
    /// must exist, because nothing is created as a side effect of renaming
    /// something else, and nothing is its own parent. A caller following
    /// that advice is refused again and minted another token, forever — a
    /// way forward that leads back to the same wall.
    ///
    /// Paired with the positive: a parent that DOES exist still reparents,
    /// asserted in the same read.
    #[tokio::test]
    async fn a_rename_parent_refusal_does_not_offer_a_token_that_cannot_lift_it() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        ensure(&jojobot, "thing:kettle").await;
        jojobot
            .call("add_entity", add_args("thing", "tau", "Tau"))
            .await
            .expect("add ok");

        let missing = json_of(
            &jojobot
                .call("rename_entity", json!({"handle": "thing:tau","to": "work:sigma","parent": "thing:no-such-bike","sid": sid.clone()}))
                .await
                .expect("a refusal is an answer, not a failure"),
        );
        assert_eq!(missing["status"], "blocked");
        assert_eq!(missing["attempted"], "thing:no-such-bike");
        let how = missing["how_to_proceed"]
            .as_str()
            .expect("a blocked answer says how to proceed");
        assert!(
            !how.contains(OFFERS_A_TOKEN),
            "no token lifts a parent that does not exist: {how}",
        );
        assert!(
            how.contains("add_entity"),
            "and the repair is to create it first: {how}",
        );
        assert_eq!(
            missing["candidates"].as_array().map(Vec::len),
            Some(0),
            "no candidate resembles it: {missing}",
        );

        // Self-parent: the destination named as its own parent.
        let itself = json_of(
            &jojobot
                .call("rename_entity", json!({"handle": "thing:tau","to": "work:sigma","parent": "work:sigma","sid": sid.clone()}))
                .await
                .expect("a refusal is an answer, not a failure"),
        );
        assert_eq!(itself["status"], "blocked");
        let how = itself["how_to_proceed"]
            .as_str()
            .expect("a blocked answer says how to proceed");
        assert!(
            !how.contains(OFFERS_A_TOKEN),
            "nothing is its own parent, and no token changes that: {how}",
        );

        // **And a token does not lift it, which is what the old advice sent a
        // caller to find out.** The near-miss sentence told them to re-call
        // with one; doing that is refused again, so the loop the advice
        // opened is pinned shut here rather than only described.
        let forced = json_of(
            &jojobot
                .call("rename_entity", json!({"handle": "thing:tau","to": "work:sigma","parent": "thing:no-such-bike","override_token": guard::override_token(
                        &EntityId::person("thing:no-such-bike"),
                        &[],
                    ),"sid": sid.clone()}))
                .await
                .expect("a refusal is an answer, not a failure"),
        );
        assert_eq!(
            forced["status"], "blocked",
            "a token cannot create the parent it names: {forced}",
        );

        // The positive: a parent that DOES exist still reparents.
        let ok = json_of(
            &jojobot
                .call("rename_entity", json!({"handle": "thing:tau","to": "work:sigma","parent": "thing:kettle","sid": sid}))
                .await
                .expect("a real parent must still let the rename through"),
        );
        assert_eq!(ok["id"], "work:sigma", "{ok}");
        assert_eq!(
            ok["parent"], "thing:kettle",
            "a real parent still reparents: {ok}",
        );
    }

    /// **A stale handle refuses as an answer, never a protocol error** — the
    /// verb's own argument documentation already promises this ("given here, a
    /// stale handle is refused with the name it moved to, rather than a bare
    /// miss"), and until this fix `memory_declined` let
    /// `MemoryError::HandleMoved` fall through to a plain `McpError`, making
    /// the promise false for the one case it names.
    #[tokio::test]
    async fn a_stale_handle_rename_is_blocked_rather_than_a_client_error() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        jojobot
            .call("add_entity", add_args("thing", "red-bike", "Red Bike"))
            .await
            .expect("add ok");
        jojobot
            .call(
                "rename_entity",
                args("thing:red-bike", "work:red-bike", &sid),
            )
            .await
            .expect("rename ok");

        // "thing:red-bike" is now stale: it answers to "work:red-bike".
        let result = jojobot
            .call("rename_entity", args("thing:red-bike", "work:sigma", &sid))
            .await
            .expect("a stale handle is an answer, not a protocol failure");
        let body = blocked(&result);
        assert_eq!(body["attempted"], "thing:red-bike");
        assert_eq!(body["wrote"], false);
        assert!(
            body["how_to_proceed"]
                .as_str()
                .unwrap()
                .contains("work:red-bike"),
            "the way forward names what it is called now: {body}",
        );
    }

    /// **A rename to the handle it already wears refuses as an answer**, not
    /// a protocol error — `MemoryError::NothingToRename` fell through to
    /// `lane_error` exactly as `HandleMoved` and `SuppliedHandle` did.
    #[tokio::test]
    async fn renaming_to_the_same_handle_is_blocked_rather_than_a_client_error() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        jojobot
            .call("add_entity", add_args("thing", "red-bike", "Red Bike"))
            .await
            .expect("add ok");

        let result = jojobot
            .call(
                "rename_entity",
                args("thing:red-bike", "thing:red-bike", &sid),
            )
            .await
            .expect("renaming to itself is an answer, not a protocol failure");
        let body = blocked(&result);
        assert_eq!(body["attempted"], "thing:red-bike");
        assert_eq!(body["wrote"], false);
    }

    /// **A build-supplied handle's rename refuses as an answer**, not a
    /// protocol error. Built on a bare store that knows what the build
    /// supplies directly (the shape `Memory::rename_entity`'s own
    /// `MemoryError::SuppliedHandle` names), with no seeded kinds or shipped
    /// views beside it.
    #[tokio::test]
    async fn a_supplied_handles_rename_is_blocked_rather_than_a_client_error() {
        let mail_world = crate::harness::Served::bare_supplying(&crate::provisions());
        let jojobot = Jojobot::new(
            mail_world.ports(),
            std::sync::Arc::new(SpySearch::default()),
            mail_world.teachings(),
            seeded_registry(),
        );
        let sid = writing_as(&jojobot);

        let result = jojobot
            .call(
                "rename_entity",
                args("view:loops", "view:contract-supplied-rename-target", &sid),
            )
            .await
            .expect("a build-supplied handle is an answer, not a protocol failure");
        let body = blocked(&result);
        assert_eq!(body["attempted"], "view:loops");
        assert_eq!(body["wrote"], false);
    }

    /// **A build-supplied record's rename, through the shipped stack, is
    /// refused as the build's own record** — the refusal `archive_entity` and
    /// `merge` give — and never as a parent that is unknown.
    ///
    /// The shipped stack matters: the sentence a supplied handle once
    /// borrowed was the one for a parent the call named. Told apart by the
    /// refusal's structure: that sentence rides a candidate that is the
    /// handle itself, while the build's-own-record refusal names no
    /// candidate.
    #[tokio::test]
    async fn a_supplied_records_rename_through_the_shipped_stack_is_the_supplied_refusal() {
        let jojobot = handler_shipped();
        let sid = writing_as(&jojobot);

        let result = jojobot
            .call(
                "rename_entity",
                args("view:loops", "view:contract-supplied-rename-target", &sid),
            )
            .await
            .expect("a supplied record's rename is an answer, not a protocol failure");
        let body = blocked(&result);
        assert_eq!(body["attempted"], "view:loops", "{body}");
        assert_eq!(
            body["candidates"],
            serde_json::json!([]),
            "no candidate: the handle is the build's own record, not a near miss or a parent: {body}",
        );
    }

    /// **The paired positive: a stored view still renames.** The supplied
    /// refusal is for the build's own record, not for the kind.
    #[tokio::test]
    async fn a_stored_view_still_renames_through_the_shipped_stack() {
        let jojobot = handler_shipped();
        let sid = writing_as(&jojobot);
        jojobot
            .call("add_entity", add_args("view", "my-bikes", "My Bikes"))
            .await
            .expect("add ok");

        let renamed = json_of(
            &jojobot
                .call("rename_entity", args("view:my-bikes", "view:my-pets", &sid))
                .await
                .expect("rename ok"),
        );
        assert_eq!(renamed["id"], "view:my-pets", "{renamed}");
    }

    /// A `handle` naming nothing jojobot ever held is a client error naming
    /// near misses, exactly as the other verbs answer one — never a create.
    #[tokio::test]
    async fn rename_entity_unknown_handle_is_a_client_error() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        jojobot
            .call("add_entity", add_args("thing", "red-bike", "Red Bike"))
            .await
            .expect("add ok");
        let err = jojobot
            .call(
                "rename_entity",
                args("thing:red-bikee", "work:red-bike", &sid),
            )
            .await
            .expect("an unknown handle is an answer, not a protocol failure");
        let body = blocked(&err);
        assert_eq!(body["attempted"], "thing:red-bikee");
        assert_eq!(
            body["candidates"][0]["handle"], "thing:red-bike",
            "must name the near miss: {body}"
        );
    }

    /// **A rename names the new handle with the old one beside it**, and
    /// nothing else: the claims the thing holds move with it and did not
    /// change.
    #[tokio::test]
    async fn a_rename_lists_the_handle_from_and_to_and_nothing_else() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        capture_ok(&jojobot, capture_args("thing:red-bike", "has a bell")).await;

        let renamed = json_of(
            &jojobot
                .call(
                    "rename_entity",
                    args("thing:red-bike", "thing:road-bike", &sid),
                )
                .await
                .expect("rename ok"),
        );
        let changed = renamed["changed"]
            .as_array()
            .unwrap_or_else(|| panic!("a list of changes: {renamed}"));
        assert_eq!(changed.len(), 1, "{renamed}");
        assert_eq!(changed[0]["on"], "thing:road-bike", "{renamed}");
        assert_eq!(changed[0]["what"], "handle", "{renamed}");
        assert_eq!(changed[0]["from"], "thing:red-bike", "{renamed}");
        assert_eq!(changed[0]["to"], "thing:road-bike", "{renamed}");
    }

    /// **A reason a rename was let through is added beside the ones the thing already
    /// holds**, never written over them. The store reads the held reasons and writes
    /// the claim in the same act as the rename, so there is no step between them to
    /// fail.
    #[tokio::test]
    async fn a_rename_past_a_near_miss_adds_its_reason_beside_the_held_ones() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        jojobot
            .call("add_entity", add_args("person", "person:ralph", "Moes"))
            .await
            .expect("add ok");
        jojobot
            .call(
                "add_entity",
                with_args(
                    add_args("place", "place:leftorium", "Leftorium"),
                    json!({"sets": {(guard::TOLD_APART_BY.to_string()): "a shop"}}),
                ),
            )
            .await
            .expect("add ok");

        let rename = |token: Option<String>, reason: Option<&str>| {
            with_args(
                args("place:leftorium", "place:moes", &sid),
                json!({"override_token": token,"override_reason": reason.map(str::to_string)}),
            )
        };
        let refused = json_of(
            &jojobot
                .call("rename_entity", rename(None, None))
                .await
                .expect("the guard answers in the body"),
        );
        let token = refused["how_to_proceed"]
            .as_str()
            .and_then(|how| how.split_once("override_token: \""))
            .and_then(|(_, rest)| rest.split_once('"'))
            .expect("the advice hands over the token it mints")
            .0
            .to_string();

        let renamed = json_of(
            &jojobot
                .call(
                    "rename_entity",
                    rename(Some(token), Some("a place, not a person")),
                )
                .await
                .expect("the rename answers"),
        );
        assert_eq!(renamed["id"], "place:moes", "{renamed}");
        let held = fields_of(&jojobot, "place:moes").await[guard::TOLD_APART_BY]
            .as_str()
            .expect("a reason is held")
            .to_string();
        assert!(
            held.contains("a shop") && held.contains("a place, not a person"),
            "the reasons held and the new one: {held}"
        );
    }
}
