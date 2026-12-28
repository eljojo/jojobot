//! `update_entity` — Edit what an entity is called, and its other metadata, in place.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

use super::*;

/// Arguments to `update_entity`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct UpdateEntityArgs {
    // The accepted input preserves omitted keys and explicit nulls for core construction.
    #[serde(skip)]
    #[schemars(skip)]
    pub(crate) receipt_input: Option<serde_json::Map<String, serde_json::Value>>,
    /// The entity's handle. It says which entity to edit; this verb does not
    /// edit it. **With `reviewed`, several handles joined by commas** mark each
    /// thing reviewed in one call (at most 50), and take nothing else.
    pub(crate) handle: String,
    /// New display name.
    #[serde(default)]
    pub(crate) name: Option<String>,
    /// The whole alias set, replaced. Omit to leave it alone; pass `[]` to clear
    /// it. No commas.
    #[serde(default)]
    pub(crate) aliases: Option<Vec<String>>,
    /// New source.
    #[serde(default)]
    pub(crate) source: Option<String>,
    /// New cross-link to this entity in the task layer, in whatever form that
    /// layer addresses things. One reference, no space and no comma.
    #[serde(default)]
    pub(crate) crm: Option<String>,
    /// The token a previous call's refusal handed you, sent back after you read
    /// its candidates for the name or alias you are claiming here and judged
    /// them a different entity. It lifts only the refusal that minted it. Any
    /// change to what this entity is CALLED is screened exactly as a creation
    /// is.
    #[serde(default)]
    pub(crate) override_token: Option<String>,
    /// **Why you insist**, sent beside `override_token` when the refusal rests
    /// on the name alone: the same name under another kind, a name that holds or
    /// sits inside another, a known nickname of another, or two rare words shared
    /// with another of the same kind. Without it that refusal stands. The reason is
    /// kept on this entity as `told_apart_by`, shown beside its name.
    #[serde(default)]
    pub(crate) override_reason: Option<String>,
    /// **What this call sets on the thing**, as key/value pairs, written as one
    /// claim about it in the same act as the edit. The claim says what was set
    /// and carries these keys in its setting bag, and it faces every guard a
    /// `capture` does: a key the kind declares is held to what it declares, and a
    /// key that holds a handle must name a thing that exists. **Whole or not at
    /// all**: a key that is refused refuses the call, and the edit is not made.
    /// A call that sends only `sets` leaves the entity itself alone.
    ///
    /// **Sending again the keys your own earlier "Set ... on" claim holds, and no
    /// other claim does, rewrites that claim in place** rather than adding one;
    /// its earlier values stay readable in its history. Any other write adds a claim.
    ///
    /// The claim is `inference`, as a capture's is when it says nothing. To put
    /// the operator's own word behind a key, write it with `capture`.
    /// Setting `status` to `now` on work your bot owns also points your bot's
    /// `working_on` at it.
    /// A write whose status words could not be read from `topic:instance` still lands. Its receipt names each step it could not work out under `reads_left.not_worked_out`: `due_on`, `working_on_fill` or `status_word_note`, with the read named `instance_fields`.
    #[serde(default)]
    pub(crate) sets: Option<std::collections::BTreeMap<String, String>>,
    /// **Mark the thing reviewed, and change nothing else.** Only the bot
    /// `defrag` may send it, and only `true`: jojobot stamps the thing with the
    /// moment, and it leaves the review queue (`recall` with `unreviewed`) until
    /// somebody else writes to it. Any other bot is refused. The mark is ONE
    /// standing claim per thing, rewritten in place by every later mark, and it
    /// takes no slot under a claim ceiling.
    ///
    /// **Several things at once**: send their handles joined by commas in
    /// `handle`. Each is marked as one handle would be, and the receipt's
    /// `reviewed` names how many and which. A handle that names nothing, or that
    /// cannot be edited (a voucher), refuses the call before any thing is marked.
    /// A list takes a `request_id`: if a store failure cuts it, send the same call
    /// again with the same `request_id` and it marks the rest and none twice. To
    /// read the queue one container at a time, `recall` with `unreviewed` and
    /// `parent`.
    #[serde(default)]
    pub(crate) reviewed: Option<bool>,
    #[schemars(description = concat!(crate::arguments::clauses::sid_clause!(), " Receipt: `success`, `id`, any claim address, `derived`, `changed` and warnings; the calling bot's setting_token_saving=on (off by default) tightens the optional-layer budget and keeps the receipt core; set it with capture sets on that bot and read claims with recall facts:true."))]
    #[serde(default)]
    pub(crate) sid: Option<String>,
    #[schemars(description = crate::arguments::clauses::request_id_clause!())]
    // Read by the dispatch from the raw arguments, before the verb runs; the field
    // is here so the verb publishes the argument.
    #[allow(dead_code)]
    #[serde(default)]
    pub(crate) request_id: Option<String>,
}

/// **A deliberate, visible act**: this verb's own refusal is allowed to
/// promise an override because this impl says its `Args` really carries
/// one. See [`AcceptsOverride`].
impl AcceptsOverride for UpdateEntityArgs {
    fn override_token(&self) -> Option<&str> {
        self.override_token.as_deref()
    }
    fn override_reason(&self) -> Option<&str> {
        self.override_reason.as_deref()
    }
}

/// Edit an entity's metadata in place. The handle itself never changes, and
/// any change to what it is CALLED — name or aliases — is screened by the
/// write guard just as a creation is.
impl Jojobot {
    pub(crate) fn update_entity_router() -> ToolRouter<Self> {
        ToolRouter::new().with_input_route((
            Self::update_entity_tool_attr(),
            Self::update_entity_with_input,
        ))
    }

    fn update_entity_with_input(
        &self,
        mut args: Parameters<UpdateEntityArgs>,
        input: serde_json::Map<String, serde_json::Value>,
    ) -> crate::answer::routes::Answered<'_> {
        args.0.receipt_input = Some(input);
        self.update_entity(args)
    }

    #[tool(
        description = "Edit what an entity is called and where it came from (name/aliases/source/\
                       crm), in place. This verb does not edit the handle — its slug, kind or \
                       parent — use `rename_entity` for that. It does \
                       not touch mailboxes: a box belongs to the bot it is named for and opens \
                       with it in add_entity (the operator's: first post or code request). Any change to what it is CALLED — name or aliases — faces the same \
                       check a creation does, because an alias is a name: it can come back \
                       status: blocked with candidates, and the override_token that refusal \
                       carries is how you confirm a genuinely shared name — a token lifts the one \
                       refusal that minted it and no other. A refusal on the name alone also \
                       needs override_reason, shown beside the name. Passing `aliases` REPLACES the whole \
                       set ([] clears \
                       it); source and crm edits are never questioned. `sets` sets keys on the \
                       thing in the same call, through a claim of inference; a call that sends \
                       only `sets` leaves the entity itself alone, and a key that needs the \
                       operator's word is written with capture. A rule's `starred` mark stays \
                       on its claim, so it is not set here: update_fact on the rule's address \
                       with fields {starred: \"true\"} or {starred: \"false\"} stars or unstars it. On a record the \
                       build supplies (a shipped view), `name` and `aliases` are yours, laid over \
                       the build's: once you name it, the shipped name no longer answers (it \
                       returns only as an alias you list), so a new thing may take it; your \
                       aliases ADD to the build's and `[]` clears only yours; an upgrade leaves \
                       yours on top. `source` and `crm` stay the build's, refused with no \
                       token. A handle that names \
                       nothing comes back blocked with the nearest handles — it never creates. Aliases or `sets` that would grow the thing, or its claim, past what one answer \
                       can read back whole are refused with nothing written. The receipt's `changed` lists changes."
    )]
    pub(crate) async fn update_entity(
        &self,
        Parameters(mut args): Parameters<UpdateEntityArgs>,
    ) -> Result<Answer, McpError> {
        let sent = args.receipt_input.take().unwrap_or_default();
        Halt::settle(self.rename_or_set(args, sent).await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::with_args;
    use crate::harness::*;
    use crate::memory::testing::*;
    use jojobot_domain::testing::*;
    use serde_json::json;

    #[tokio::test]
    async fn a_set_with_other_keys_another_writer_or_a_counter_appends() {
        for case in ["own", "other_keys", "other_writer", "counter"] {
            let jojobot = handler();
            ensure(&jojobot, "person:alpha").await;
            ensure(&jojobot, "bot:gamma").await;
            ensure(&jojobot, "bot:marge").await;
            let ours = booted(&jojobot, "gamma").await;
            let theirs = booted(&jojobot, "marge").await;
            let key = if case == "counter" { "donuts" } else { "agent" };
            if case == "counter" {
                jojobot.call("declare_type", serde_json::json!({
                    "name": "snacking", "fields": [{"key": "donuts", "folds": "sum"}], "sid": ours
                })).await.unwrap();
            }
            let second = if case == "other_writer" {
                &theirs
            } else {
                &ours
            };
            for (at, sid) in [&ours, second].into_iter().enumerate() {
                let mut sets = serde_json::json!({(key): if case == "counter" { "1" } else if at == 0 { "a1" } else { "a2" }});
                if at == 0 && case == "other_keys" {
                    sets["seat"] = "front".into();
                }
                let answer = json_of(
                    &jojobot
                        .call(
                            "update_entity",
                            serde_json::json!({
                                "handle": "person:alpha", "sets": sets, "sid": sid
                            }),
                        )
                        .await
                        .unwrap(),
                );
                assert_ne!(answer["status"], "blocked", "{answer}");
            }
            let held = jojobot
                .reads
                .recall(&EntityId("person:alpha".into()))
                .unwrap();
            let records: Vec<_> = held.iter().filter(|f| f.fields.contains_key(key)).collect();
            assert_eq!(
                records.len(),
                if case == "own" { 1 } else { 2 },
                "{records:?}"
            );
            if case == "counter" {
                assert_eq!(
                    jojobot
                        .reads
                        .fields(&EntityId("person:alpha".into()))
                        .unwrap()[key],
                    "2"
                );
            } else if case != "own" {
                assert!(records.iter().any(|f| f.fields[key] == "a1"));
            }
        }
    }

    /// 🚨 **A bare handle is read as a person, and the receipt says so.**
    ///
    /// `capture` already announces this same substitution on its subject. It
    /// was silent here, so the identical conversion was a documented one on one
    /// verb and invisible on another — and a caller that meets one unannounced
    /// substitution has to price every write at its worst case.
    ///
    /// **Paired with a handle that needed no reading.** A caller sending the
    /// qualified form gets nothing back about it: a line on every call is one a
    /// reader learns to skip.
    #[tokio::test]
    async fn a_bare_handle_is_reported_as_read_and_a_qualified_one_is_not() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        ensure(&jojobot, "person:alpha").await;
        let rename =
            |handle: &str, name: &str| json!({"handle": handle,"name": name,"sid": sid.clone()});

        let bare = json_of(
            &jojobot
                .call("update_entity", rename("alpha", "Alpha the first"))
                .await
                .expect("update_entity ok"),
        );
        assert_eq!(bare["id"], "person:alpha", "{bare}");
        assert_eq!(bare["derived"]["handle"], "person:alpha", "{bare}");

        let qualified = json_of(
            &jojobot
                .call("update_entity", rename("person:alpha", "Alpha the second"))
                .await
                .expect("update_entity ok"),
        );
        assert_eq!(qualified["id"], "person:alpha", "{qualified}");
        assert!(
            qualified["derived"]["handle"].is_null(),
            "a handle that needed no reading is not said back: {qualified}",
        );
    }

    /// `update_entity` edits metadata and leaves the handle alone.
    #[tokio::test]
    async fn update_entity_edits_metadata() {
        let jojobot = handler();
        jojobot
            .call("add_entity", add_args("thing", "red-bike", "Red Bike"))
            .await
            .expect("add ok");
        let updated = jojobot
            .call("update_entity", json!({"handle": "thing:red-bike","name": "Red Bike (the gravel one)","crm": "card:551","sid": crate::harness::TEST_SID}))
            .await
            .expect("update ok");
        let body = with_stored_entity(&jojobot, json_of(&updated), "claim");
        assert_eq!(body["id"], "thing:red-bike", "the handle is immutable");
        assert_eq!(body["name"], "Red Bike (the gravel one)");
        assert_eq!(
            body["source"], "user-named",
            "an omitted field is left alone"
        );
    }

    /// A rename onto a name the index already holds comes back as the same
    /// error-flagged candidates response a blocked creation does — the guard
    /// cannot be side-stepped by creating under a throwaway name and renaming.
    #[tokio::test]
    async fn a_rename_onto_an_existing_name_is_blocked() {
        let jojobot = handler();
        jojobot
            .call("add_entity", add_args("person", "alpha", "Alpha"))
            .await
            .expect("add ok");
        jojobot
            .call("add_entity", add_args("person", "zenith", "Zenith"))
            .await
            .expect("add ok");

        let rename = |override_token: Option<String>| json!({"handle": "person:zenith","name": "Alpha","override_token": override_token,"sid": crate::harness::TEST_SID});

        let result = jojobot
            .call("update_entity", rename(None))
            .await
            .expect("the call succeeds; the guard answers in the body");
        let body = blocked(&result);
        assert_eq!(body["attempted"], "person:zenith");
        assert_eq!(body["candidates"][0]["handle"], "person:alpha");
        let token = token_in(body["how_to_proceed"].as_str().expect("advice is a string"));

        // …and the name did not move.
        let listed = json_of(
            &jojobot
                .call(
                    "list_entities",
                    json!({"kind": "person","sid": crate::harness::TEST_SID}),
                )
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

        // A token nobody minted must not move it. Without this half, the
        // assertion below holds identically on a build that accepts any string.
        let invented = with_stored_entity(
            &jojobot,
            json_of(
                &jojobot
                    .call("update_entity", rename(Some("0000000000000000".into())))
                    .await
                    .expect("the call succeeds; the guard answers in the body"),
            ),
            "claim",
        );
        assert_eq!(
            invented["status"], "blocked",
            "a token nobody minted moves nothing: {invented}"
        );

        let forced = with_stored_entity(
            &jojobot,
            json_of(
                &jojobot
                    .call("update_entity", rename(Some(token)))
                    .await
                    .expect("confirmed rename ok"),
            ),
            "claim",
        );
        assert_ne!(forced["status"], "blocked");
        assert_eq!(forced["name"], "Alpha");
    }

    /// **The token as a caller gets it: out of the refusal's own advice.**
    ///
    /// Recomputing it from the guard would prove the guard agrees with itself
    /// and would pass on a build that mints a token and tells nobody, which is
    /// a secret rather than a mechanism (rule 68). Sixteen hex digits is the
    /// token's shape, not a sentence somebody wrote, so this survives the
    /// advice being reworded.
    fn token_in(advice: &str) -> String {
        let chars: Vec<char> = advice.chars().collect();
        chars
            .windows(16)
            .find(|w| w.iter().all(char::is_ascii_hexdigit))
            .map(|w| w.iter().collect())
            .unwrap_or_else(|| panic!("the refusal must carry the token it minted: {advice}"))
    }

    /// The guard's last door, through the real handler: a patch carrying
    /// only aliases renames nothing, so it must still be screened, and the
    /// advice it gets back must not describe a rename the caller never made.
    #[tokio::test]
    async fn an_alias_onto_a_taken_name_is_blocked_and_says_so_in_its_own_words() {
        let jojobot = handler();
        for (handle, name) in [("homer-simpson", "Homer Simpson"), ("zenith", "Zenith")] {
            jojobot
                .call("add_entity", add_args("person", handle, name))
                .await
                .expect("add ok");
        }

        let result = jojobot
            .call("update_entity", json!({"handle": "person:zenith","aliases": ["Homer Simpson"],"sid": crate::harness::TEST_SID}))
            .await
            .expect("the call succeeds; the guard answers in the body");
        let body = blocked(&result);
        assert_eq!(body["attempted"], "person:zenith");
        assert_eq!(body["candidates"][0]["handle"], "person:homer-simpson");
        let advice = body["how_to_proceed"].as_str().expect("advice is a string");
        assert!(
            advice.contains("alias"),
            "the advice must name the thing that was actually refused: {advice}"
        );
        assert!(
            !advice.contains("renamed"),
            "nothing was renamed — telling them so sends them hunting for a rename: {advice}"
        );

        // …and the alias did not land.
        let listed = json_of(
            &jojobot
                .call(
                    "list_entities",
                    json!({"kind": "person","sid": crate::harness::TEST_SID}),
                )
                .await
                .expect("list ok"),
        );
        let zenith = listed["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == "person:zenith")
            .expect("zenith is still there");
        assert_eq!(
            zenith["alternateName"].as_array().map(Vec::len),
            Some(0),
            "a blocked alias write lands nothing: {zenith}"
        );
    }

    /// **Alternate names go in and come back**, under schema.org's word for
    /// them. `update_entity` replaces the set whole — including with nothing,
    /// because "it has none" is a thing a caller must be able to say.
    #[tokio::test]
    async fn an_entity_carries_its_alternate_names_through_the_handler() {
        let jojobot = handler();
        let added = with_stored_entity(
            &jojobot,
            json_of(
                &jojobot
                    .call(
                        "add_entity",
                        with_args(
                            add_args("person", "homer-simpson", "Homer Simpson"),
                            json!({"aliases": ["Max Power", "H."]}),
                        ),
                    )
                    .await
                    .expect("add ok"),
            ),
            "first_claim",
        );
        assert_eq!(added["alternateName"][0], "Max Power");
        assert_eq!(added["alternateName"][1], "H.");

        let patch = |aliases: Vec<String>| json!({"handle": "person:homer-simpson","aliases": aliases,"sid": crate::harness::TEST_SID});

        let replaced = with_stored_entity(
            &jojobot,
            json_of(
                &jojobot
                    .call("update_entity", patch(vec!["Max Power".into()]))
                    .await
                    .expect("update ok"),
            ),
            "claim",
        );
        assert_eq!(
            replaced["alternateName"].as_array().expect("a list").len(),
            1,
            "the set is replaced, not appended to: {replaced}"
        );

        let cleared = with_stored_entity(
            &jojobot,
            json_of(
                &jojobot
                    .call("update_entity", patch(Vec::new()))
                    .await
                    .expect("update ok"),
            ),
            "claim",
        );
        assert!(
            cleared["alternateName"]
                .as_array()
                .expect("a list")
                .is_empty()
        );

        // An alias carrying the separator is refused, not silently split — and
        // refused as a blocked answer, because it is the caller's mistake
        // (rule 68).
        let refused = blocked(
            &jojobot
                .call(
                    "add_entity",
                    with_args(
                        add_args("person", "contract-comma-carrier", "Comma Carrier"),
                        json!({"aliases": ["one, two"]}),
                    ),
                )
                .await
                .expect("a caller mistake is an answer, not a protocol failure"),
        );
        assert_eq!(refused["wrote"], false, "{refused}");
    }

    /// Updating an entity that isn't there is a client error naming near misses
    /// — it never creates one.
    #[tokio::test]
    async fn update_entity_unknown_handle_is_a_client_error() {
        let jojobot = handler();
        jojobot
            .call("add_entity", add_args("thing", "red-bike", "Red Bike"))
            .await
            .expect("add ok");
        let err = jojobot
            .call(
                "update_entity",
                json!({"handle": "thing:red-bikee","name": "nope","sid": crate::harness::TEST_SID}),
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
    /// The call a caller sends to edit a record: only the pieces it names.
    fn edit(handle: &str) -> serde_json::Value {
        json!({"handle": handle,"sid": crate::harness::TEST_SID})
    }

    /// A run of sixteen hex digits, the shape of the token a refusal mints.
    /// Asked of the shape and not of a sentence, so a refusal reworded still
    /// answers the question: does this refusal hand out a token.
    fn carries_a_token(advice: &str) -> bool {
        advice
            .chars()
            .collect::<Vec<_>>()
            .windows(16)
            .any(|w| w.iter().all(char::is_ascii_hexdigit))
    }

    /// 🚨 **A refusal on a record the build ships never offers a token, and names
    /// the write that works.** The source and crm are the build's own, so no token
    /// lifts the refusal. One that carried a token sent the caller round a loop:
    /// the resend was refused again, with a new token, for ever. (The name and
    /// aliases are the operator's to set: see
    /// `the_operator_names_a_shipped_record_and_it_reads_and_searches_by_both`.)
    ///
    /// **Three things at once.** Every field of the edit that the build keeps is
    /// refused with no token; a resend with a token the caller invented, which is
    /// the move the old advice asked for, is refused the same way and writes
    /// nothing; and the write the refusal names lands on the same record, so the
    /// way forward exists. Without the last, a refusal that named nothing real
    /// would pass the first two.
    #[tokio::test]
    async fn a_shipped_records_source_and_crm_refusal_offers_no_token_and_names_a_write_that_lands()
    {
        let jojobot = handler_shipped();
        let sid = writing_as(&jojobot);

        let calls = [
            (
                "source",
                with_args(edit("view:loops"), json!({"source": "me"})),
            ),
            (
                "crm",
                with_args(edit("view:loops"), json!({"crm": "ref-1"})),
            ),
            (
                "a token nobody minted",
                with_args(
                    edit("view:loops"),
                    json!({"source": "me","override_token": "0123456789abcdef"}),
                ),
            ),
        ];
        for (label, args) in calls {
            let result = jojobot
                .call("update_entity", args)
                .await
                .expect("a shipped record's refusal is an answer");
            let body = blocked(&result);
            let way = body["how_to_proceed"].as_str().expect("advice is a string");
            assert!(
                !way.contains("override_token") && !carries_a_token(way),
                "{label}: a refusal nothing can lift offers no token: {body}",
            );
            assert!(
                way.contains("capture"),
                "{label}: the refusal names the write that works: {body}",
            );
            assert_eq!(body["fix_by"], "change", "{label}: {body}");
        }

        // Nothing moved: the name the build ships is the name that reads back.
        let read = json_of(
            &jojobot
                .call(
                    "recall",
                    with_args(recall_args("view:loops"), json!({"sid": sid.clone()})),
                )
                .await
                .expect("recall answers"),
        );
        assert_eq!(read["objects"][0]["name"], "The Loops", "{read}");

        // The write the refusal names, made on the same record, lands.
        let wrote = json_of(
            &jojobot
                .call(
                    "capture",
                    with_args(
                        capture_args("view:loops", "A caller's own note on the loops view"),
                        json!({"sid": sid,"sets": {"note": "kept on top"}}),
                    ),
                )
                .await
                .expect("a write to a shipped record answers"),
        );
        assert_ne!(wrote["status"], "blocked", "{wrote}");
    }

    /// **A sets-only edit of a record the build ships lands on top of it**, as a
    /// capture with sets does, and what the build ships stays under it.
    ///
    /// Paired with the same call on a stored entity, which behaves as it always
    /// did, and with an edit that names a piece the build keeps beside the sets:
    /// that one is refused whole, so the sets do not land either.
    #[tokio::test]
    async fn a_sets_only_edit_of_a_shipped_record_lands_on_top_of_what_ships() {
        // **A record the store has adopted holds a row**, so the edit is the
        // stored one's: the claim is written inside the store's own transaction.
        // The overlay branch of a record with no row is covered by the story
        // `a_sets_only_edit_of_a_shipped_view_lands_through_the_surface_like_one_of_a_stored_view`.
        let jojobot = crate::harness::handler_shipped_over_stored_rows(&["view:loops"]).await;
        let sid = writing_as(&jojobot);

        let landed = with_stored_entity(
            &jojobot,
            json_of(
                &jojobot
                    .call(
                        "update_entity",
                        with_args(edit("view:loops"), json!({"sets": {"note": "kept on top"}})),
                    )
                    .await
                    .expect("a sets-only edit answers"),
            ),
            "claim",
        );
        assert_ne!(landed["status"], "blocked", "{landed}");
        assert_eq!(landed["id"], "view:loops", "{landed}");
        assert!(landed["claim"]["address"].is_string(), "{landed}");

        let read = json_of(
            &jojobot
                .call(
                    "recall",
                    with_args(recall_args("view:loops"), json!({"sid": sid.clone()})),
                )
                .await
                .expect("recall answers"),
        );
        let loops = &read["objects"][0];
        assert_eq!(loops["fields"]["note"], "kept on top", "{read}");
        assert!(
            loops["fields"]["selects"].is_string(),
            "what the build ships is still there under the edit: {read}",
        );
        assert_eq!(
            loops["name"], "The Loops",
            "the build keeps the name: {read}"
        );

        // The same call on a stored entity still lands, as before.
        jojobot
            .call("add_entity", add_args("thing", "red-bike", "Red Bike"))
            .await
            .expect("add ok");
        let stored = with_stored_entity(
            &jojobot,
            json_of(
                &jojobot
                    .call(
                        "update_entity",
                        with_args(edit("thing:red-bike"), json!({"sets": {"colour": "red"}})),
                    )
                    .await
                    .expect("a stored entity's sets-only edit answers"),
            ),
            "claim",
        );
        assert_ne!(stored["status"], "blocked", "{stored}");
        assert_eq!(stored["id"], "thing:red-bike", "{stored}");
    }

    /// **A piece the build keeps, beside sets, is refused whole**: a record the
    /// build supplies and the store holds no row for takes no edit of its source,
    /// and the sets sent with it do not land either.
    #[tokio::test]
    async fn sets_beside_a_piece_the_build_keeps_are_refused_whole_and_none_land() {
        let jojobot = handler_shipped();
        let sid = writing_as(&jojobot);
        let whole = json_of(
            &jojobot
                .call(
                    "update_entity",
                    with_args(
                        edit("view:loops"),
                        json!({"source": "me","sets": {"other": "x"}}),
                    ),
                )
                .await
                .expect("answers"),
        );
        assert_eq!(whole["status"], "blocked", "{whole}");
        let after = json_of(
            &jojobot
                .call(
                    "recall",
                    with_args(recall_args("view:loops"), json!({"sid": sid})),
                )
                .await
                .expect("recall answers"),
        );
        assert!(
            after["objects"][0]["fields"]["other"].is_null(),
            "a refused edit writes none of its sets: {after}",
        );
    }

    /// **The operator names a shipped record and gives it another name, and a
    /// recall, a search and the creation screen all answer to both.** The edit goes
    /// through the verb a caller uses, over the real index.
    ///
    /// Paired three ways: the record read before the edit is the build's; a name
    /// another thing holds is refused rather than taken; and the build's source
    /// is unmoved by the edit that moved the name.
    #[tokio::test]
    async fn the_operator_names_a_shipped_record_and_it_reads_and_searches_by_both() {
        let jojobot = crate::harness::handler_shipped();
        let sid = writing_as(&jojobot);
        let recall = |sid: String| {
            let jojobot = &jojobot;
            async move {
                json_of(
                    &jojobot
                        .call(
                            "recall",
                            with_args(recall_args("view:loops"), json!({"sid": sid})),
                        )
                        .await
                        .expect("recall answers"),
                )
            }
        };
        let before = recall(sid.clone()).await;
        assert_eq!(before["objects"][0]["name"], "The Loops", "{before}");

        let named = with_stored_entity(
            &jojobot,
            json_of(
                &jojobot
                    .call(
                        "update_entity",
                        with_args(
                            edit("view:loops"),
                            json!({"name": "Weekly rounds","aliases": ["Orbit"]}),
                        ),
                    )
                    .await
                    .expect("a name on a shipped record answers"),
            ),
            "claim",
        );
        assert_ne!(named["status"], "blocked", "{named}");
        assert_eq!(named["name"], "Weekly rounds", "{named}");

        let after = recall(sid.clone()).await;
        let loops = &after["objects"][0];
        assert_eq!(loops["name"], "Weekly rounds", "{after}");
        assert_eq!(
            loops["source"], "jojobot",
            "the build keeps the source: {after}"
        );
        assert!(
            loops["fields"].get("overlay_name").is_none(),
            "the overlay's keys are not shown as fields: {after}"
        );

        for word in ["Orbit", "Weekly"] {
            let found = json_of(
                &jojobot
                    .call(
                        "search",
                        with_args(search_args(), json!({"query": word,"sid": sid.clone()})),
                    )
                    .await
                    .expect("search answers"),
            );
            // The RECORD is the hit, not only the claim that carries the words:
            // the index took the operator's name from the record's own document.
            assert!(
                found["results"].as_array().is_some_and(|hits| hits
                    .iter()
                    .any(|hit| hit["hit"] == "entity" && hit["id"] == "view:loops")),
                "a search for {word} finds the record itself: {found}"
            );
        }

        let created = with_stored_entity(
            &jojobot,
            json_of(
                &jojobot
                    .call("add_entity", add_args("view", "orbit", "Orbit"))
                    .await
                    .expect("add answers"),
            ),
            "first_claim",
        );
        assert_eq!(
            created["status"], "blocked",
            "a new thing under the operator's alias is refused: {created}"
        );

        jojobot
            .call("add_entity", add_args("thing", "red-bike", "Red Bike"))
            .await
            .expect("add ok");
        let taken = with_stored_entity(
            &jojobot,
            json_of(
                &jojobot
                    .call(
                        "update_entity",
                        with_args(edit("thing:red-bike"), json!({"name": "Weekly rounds"})),
                    )
                    .await
                    .expect("answers"),
            ),
            "claim",
        );
        assert_eq!(
            taken["status"], "blocked",
            "another thing cannot take the operator's name: {taken}"
        );
    }

    /// **A rename of `person:zenith` onto Alpha's name, as the call a caller sends
    /// once the near miss handed it a token**, with the reason given for it.
    fn forced_onto_alpha(token: Option<String>, reason: Option<&str>) -> serde_json::Value {
        with_args(
            edit("person:zenith"),
            json!({"name": "Alpha","override_token": token,"override_reason": reason.map(str::to_string)}),
        )
    }

    /// Alpha and Zenith, Zenith already holding one reason under `told_apart_by`.
    async fn zenith_told_apart_by(jojobot: &Jojobot, held: &str) {
        for (slug, name) in [("alpha", "Alpha"), ("zenith", "Zenith")] {
            jojobot
                .call("add_entity", add_args("person", slug, name))
                .await
                .expect("add ok");
        }
        let set = json_of(
            &jojobot
                .call(
                    "update_entity",
                    with_args(
                        edit("person:zenith"),
                        json!({"sets": {(guard::TOLD_APART_BY.to_string()): held.to_string()}}),
                    ),
                )
                .await
                .expect("a sets-only edit answers"),
        );
        assert_ne!(set["status"], "blocked", "{set}");
        assert_eq!(
            fields_of(jojobot, "person:zenith").await[guard::TOLD_APART_BY],
            held
        );
    }

    /// **A `told_apart_by` the caller sends beside an override is kept**, with the
    /// reason the thing held and the override's own reason, in that order. The
    /// store reads, so the merge is what it reads.
    #[tokio::test]
    async fn a_told_apart_by_sent_beside_an_override_joins_the_held_reasons() {
        let jojobot = handler();
        zenith_told_apart_by(&jojobot, "the first one").await;
        let refused = json_of(
            &jojobot
                .call("update_entity", forced_onto_alpha(None, None))
                .await
                .expect("the guard answers in the body"),
        );
        let token = token_in(refused["how_to_proceed"].as_str().expect("advice"));

        let forced = json_of(
            &jojobot
                .call(
                    "update_entity",
                    with_args(
                        forced_onto_alpha(Some(token), Some("the second one")),
                        json!({"sets": {(guard::TOLD_APART_BY.to_string()): "the sent one"}}),
                    ),
                )
                .await
                .expect("the forced edit answers"),
        );
        assert_ne!(forced["status"], "blocked", "{forced}");
        assert_eq!(
            fields_of(&jojobot, "person:zenith").await[guard::TOLD_APART_BY],
            "the first one | the sent one | the second one"
        );
    }

    /// 🚨 **The record a key is set again in is the one holding the key's newest
    /// write, never the last one a store lists.** A store that files records
    /// under ids of different lengths lists `f10` before `f9`, so the last record
    /// listed is not the newest. Gamma's record `f9` holds the first `mood`, and
    /// marge's `f10` the later one. Gamma setting `mood` again reads the newest
    /// write, which is marge's, so it appends and leaves `f9` as it was.
    ///
    /// **The listing order is the State's own.** The old fixture also listed the same
    /// two records in id text order; a State lists a thing's claims one way, so the case
    /// holds the choice of record by key backing and not by what a listing ends with.
    #[tokio::test]
    async fn the_record_set_again_is_the_one_holding_the_keys_newest_write_in_any_listing_order() {
        {
            let (jojobot, world) = handler_staged();
            ensure(&jojobot, "person:alpha").await;
            seed_bot_in(&world, "gamma").await;
            seed_bot_in(&world, "marge").await;
            let alpha = EntityId("person:alpha".into());
            // The next two records are `f9` and `f10`.
            let day = jiff::civil::date(2026, 10, 23);
            loop {
                let filler = build_new_fact(alpha.clone(), "a filler claim".to_string(), day);
                let Ok(Guarded::Written(filler)) = world.writes.capture(filler).await else {
                    panic!("a filler claim lands");
                };
                if filler.id.ordinal() == Some(8) {
                    break;
                }
            }
            let gamma = booted(&jojobot, "gamma").await;
            let marge = booted(&jojobot, "marge").await;
            let set_mood = |sid: &str, mood: &str| json!({"handle": "person:alpha","sets": {"mood": mood.to_string()},"sid": sid.to_string()});
            for (sid, mood) in [(&gamma, "calm"), (&marge, "restless")] {
                let written = json_of(
                    &jojobot
                        .call("update_entity", set_mood(sid, mood))
                        .await
                        .expect("update_entity ok"),
                );
                assert_ne!(written["status"], "blocked", "{written}");
            }
            let listed = world.reads.recall(&alpha).expect("the store answers");
            let mut ids: Vec<&str> = listed
                .iter()
                .filter(|fact| fact.fields.contains_key("mood"))
                .map(|fact| fact.id.as_str())
                .collect();
            ids.sort();
            assert_eq!(ids, ["f10", "f9"], "the two records are the ones intended");

            let third = json_of(
                &jojobot
                    .call("update_entity", set_mood(&gamma, "tired"))
                    .await
                    .expect("update_entity ok"),
            );
            assert_ne!(third["status"], "blocked", "{third}");
            let held = world.reads.recall(&alpha).expect("the store answers");
            let mut moods: Vec<(String, String)> = held
                .iter()
                .filter(|fact| fact.fields.contains_key("mood"))
                .map(|fact| (fact.id.as_str().to_string(), fact.fields["mood"].clone()))
                .collect();
            moods.sort_by_key(|(id, _)| id.trim_start_matches('f').parse::<u64>().unwrap_or(0));
            assert_eq!(
                moods,
                [
                    ("f9".to_string(), "calm".to_string()),
                    ("f10".to_string(), "restless".to_string()),
                    ("f11".to_string(), "tired".to_string()),
                ],
                "gamma's older record was rewritten in place behind marge's newer one"
            );
        }
    }

    /// **A failed read while a repeated set looks for its own record appends, and the
    /// value is still the one set.** The borrow of this bot's own "Set ... on" record
    /// is an economy (rule 396), so a read that fails answers "no record to rewrite"
    /// and the write appends a record of its own: the thing reads the same either
    /// way, and no receipt claim depends on the choice, so nothing is named
    /// unchecked. Each read fails once in turn; the new value stands after every one.
    #[tokio::test]
    async fn a_failed_read_while_a_repeated_set_looks_for_its_record_still_sets_the_value() {
        let (mut landed_through_a_failure, mut refused) = (0, 0);
        for failing in 0..40 {
            let (healthy, blind, reads) =
                crate::memory::testing::healthy_and_failing_reads(move |read| read == failing);
            let sid = writing_as(&healthy);
            ensure(&healthy, "person:alpha").await;
            let set = |value: &str| {
                with_args(
                    serde_json::from_value(serde_json::json!({"handle": "person:alpha"}))
                        .expect("arguments"),
                    json!({"handle": "person:alpha","sets": {"mood": value.to_string()},"sid": sid.clone()}),
                )
            };
            healthy
                .call("update_entity", set("calm"))
                .await
                .expect("the first set lands");
            let answered = blind.call("update_entity", set("restless")).await;
            let mood = fields_of(&healthy, "person:alpha").await["mood"].clone();
            // The read counter passed the failing index: the injected failure happened.
            let injected = reads.load(std::sync::atomic::Ordering::SeqCst) > failing;
            let answered = answered
                .ok()
                .is_some_and(|answer| json_of(&answer)["status"] != "blocked");
            if answered {
                landed_through_a_failure += usize::from(injected);
                assert_eq!(
                    mood, "restless",
                    "read {failing} failed and the value was not set"
                );
            } else {
                refused += 1;
                assert_eq!(
                    mood, "calm",
                    "read {failing} refused the call and wrote anyway"
                );
            }
        }
        // A sweep in which no injected failure landed would prove nothing about the
        // borrow: the failures that refuse are the guards', and are checked above to
        // leave the old value.
        assert!(
            landed_through_a_failure > 0,
            "no injected failure let the set land: {refused} refusals"
        );
    }
}

#[cfg(test)]
mod surface_tests;
