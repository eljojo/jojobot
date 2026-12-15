//! `add_entity` — Bring a new entity into existence — and, for a bot, the box that comes with it.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.

mod descriptions;

use super::*;
pub(crate) mod write;
use crate::teaching::{
    DUPLICATE_REPAIR_DOMAIN, DUPLICATE_REPAIR_TEACHING, RHYTHM_HISTORY_DOMAIN,
    RHYTHM_HISTORY_TEACHING,
};

/// Arguments to `add_entity`.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct AddEntityArgs {
    // The accepted input preserves omitted keys and explicit nulls for core construction.
    #[serde(skip)]
    #[schemars(skip)]
    pub(crate) receipt_input: Option<serde_json::Map<String, serde_json::Value>>,
    #[doc = descriptions::kind!()]
    pub(crate) kind: String,
    /// The slug half of the handle (`[a-z0-9-]+`), or a full `kind:slug` id
    /// whose kind must match `kind`. The handle is the name this entity is
    /// addressed by, and the only name a caller sends: every claim, message
    /// and journal beat that refers to it carries this string. Choose it with
    /// care.
    pub(crate) handle: String,
    /// Display name, as a human would write it.
    pub(crate) name: String,
    /// The other names this one answers to — nickname, short form, initials.
    /// Screened and searched exactly as `name` is, so a nickname the operator
    /// actually says is both recognized and findable. No commas.
    #[serde(default)]
    pub(crate) aliases: Option<Vec<String>>,
    /// Where this entity came from — **never invented**: the operator named it, or
    /// a real source produced it (e.g. `user-named`, `crm-card`, `calendar`).
    pub(crate) source: String,
    /// Optional cross-link to this entity in the task layer, in whatever form
    /// that layer addresses things. One reference, no space and no comma.
    #[serde(default)]
    pub(crate) crm: Option<String>,
    /// `always` marks this entity as part of the core an assistant loads at
    /// the start of every session; the default `on-demand` is fetched when the
    /// conversation reaches for it. Only the exact token `always` counts.
    #[serde(default)]
    pub(crate) boot: Option<String>,
    /// **The entity this one sits under**, as `kind:slug`. Optional — and **it
    /// must already exist**, exactly as every other handle a write names must: a
    /// parent jojobot does not know comes back blocked with candidates, and
    /// nothing is written. Nothing may be its own parent.
    ///
    /// **Left off, a bot's new thing sits under that bot**, and the receipt says
    /// so and gives the call that moves it. The assistant that holds the
    /// operator's life creates at the root, and so does a call that sends
    /// `root: true`. A `rhythm` or a `promise` is never placed for the caller.
    ///
    /// **Chosen here, and changed by `rename_entity`.** That verb takes a
    /// `parent` and reparents with it (naming the same handle in `to` when only
    /// the parent is moving), so where a thing sits is not final, but choose it
    /// as deliberately as the handle: a reparent is a write like any other.
    ///
    /// A `rhythm` or a `promise` requires one — a rhythm is ON something and a promise is somebody's job, and the parent is
    /// what says on what.
    #[serde(default)]
    pub(crate) parent: Option<String>,
    /// **`true` asks for the root on purpose**: the new thing sits under nothing,
    /// where a bot's call that names no parent would put it under the bot. Sent
    /// with `parent` it is refused, since the two say different things.
    #[serde(default)]
    pub(crate) root: Option<bool>,
    /// **What this call sets on the new thing**, written as its first claim in
    /// the same act, so a piece of work is made and says where it stands in one
    /// call. Capture validation applies, except a NEW bot may name its caller
    /// or a bot below that caller as its manager; adopting an existing unmanaged
    /// bot is the assistant's alone. Declared keys are held to their declarations;
    /// a key that holds a handle must name a thing that exists.
    ///
    /// A key that only labels a claim (`read_from`, `purpose`, `subject`) is never
    /// a property of the thing and is refused by name: create the thing, then
    /// write the label with `capture`.
    ///
    /// **Whole or not at all.** A key that is refused refuses the whole call and
    /// nothing is created, so there is never a half-made thing. Leave it off and
    /// the call creates the thing alone, as before.
    ///
    /// The claim is `inference`, as a capture's is when it says nothing. To put
    /// the operator's own word behind a key, write it with `capture`.
    ///
    /// **A container numbers what it holds** when its `sets` carries `numbers_by`
    /// naming a key, `{numbers_by: "number"}`. Make each member under it with that
    /// key in its own `sets` (`{number: "32"}`) and recall it by the container's
    /// handle, a slash and the number (`topic:all-rules/32`). A number is held by
    /// one member for good, and a repeated one is refused naming its holder.
    ///
    /// Creating work your bot owns with `status` set to `now` also points your
    /// bot's `working_on` at it. A write whose status words could not be read from
    /// `topic:instance` still lands. Its receipt names each step it could not work
    /// out under `reads_left.not_worked_out`: `due_on`, `working_on_fill` or
    /// `status_word_note`, with the read named `instance_fields`.
    #[serde(default)]
    pub(crate) sets: Option<std::collections::BTreeMap<String, String>>,
    /// The token a previous call's refusal handed you, sent back after you read
    /// its candidates and judged them a different entity. It lifts only the
    /// refusal that minted it — a token you made up, or one from another
    /// refusal, lifts nothing — and it never overrides an exact handle
    /// collision.
    #[serde(default)]
    pub(crate) override_token: Option<String>,
    /// **Why you insist**, sent beside `override_token` when the refusal rests
    /// on the name alone: the same name under another kind, a name that holds or
    /// sits inside another, a known nickname of another, or two rare words shared
    /// with another of the same kind. Without it that refusal stands. The reason is
    /// kept on the new thing as `told_apart_by`, shown beside its name.
    #[serde(default)]
    pub(crate) override_reason: Option<String>,
    #[schemars(description = crate::arguments::clauses::sid_clause!())]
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
impl AcceptsOverride for AddEntityArgs {
    fn override_token(&self) -> Option<&str> {
        self.override_token.as_deref()
    }
    fn override_reason(&self) -> Option<&str> {
        self.override_reason.as_deref()
    }
}

impl Jojobot {
    /// The box that comes with a bot, opened in the same act that creates it.
    ///
    /// **Not a side effect, and not a mint.** [`Rule 18`] forbids bringing a
    /// thing into being as a consequence of doing something else — and this is
    /// not that, because the box is not a second thing. An identity that cannot
    /// be written to is not an identity; the box is part of what a bot IS, the
    /// way its handle is. What the rule forbids is a box appearing behind a
    /// caller's back, and there is no back to appear behind here: the caller
    /// asked for a bot, and this is what a bot is made of.
    ///
    /// The name is the handle, so nothing is chosen and nothing can drift. The
    /// screen that would have guarded a box name has already run on the handle,
    /// one layer up, against the entity roster — which is the same screen doing
    /// the same job once instead of twice.
    ///
    /// [`Rule 18`]: creation is an intentional act.
    async fn open_box_with(&self, entity: &Entity) -> OpenedBox {
        if entity.id.kind() != Some(EntityKind::BOT) {
            return OpenedBox::default();
        }
        let name = MailboxName(entity.id.slug().to_string());
        // No token, and none is needed: the box name IS the owner's handle, so
        // the mailbox guard waives its SIMILARITY screen on that ground alone,
        // and never an exact collision. A near-miss box name is a near-miss bot
        // handle, and that was already screened against the roster before this
        // bot existed — re-screening the same string against a different list
        // would block `bot:gamma` for a box called `gamma-2` that the operator
        // deliberately named.
        //
        // **The box is the second of two parts, each written once under a
        // `request_id`.** An earlier call that wrote it left the name in `landed`.
        use jojobot_domain::request::{Part, part};
        match part(
            "box",
            None,
            self.mailboxes.create_mailbox(&name, &entity.id, None),
        )
        .await
        {
            Part::Ran(Ok(mailbox::Guarded::Written(opened))) => OpenedBox {
                answer: vec![("mailbox", opened.name.as_str().into())],
                ..Default::default()
            },
            Part::Recorded(recorded) => OpenedBox {
                answer: serde_json::from_str::<serde_json::Value>(&recorded.landed)
                    .ok()
                    .and_then(|landed| landed.get("mailbox")?.as_str().map(str::to_string))
                    .map(|name| vec![("mailbox", name.into())])
                    .unwrap_or_default(),
                ..Default::default()
            },
            // **The identity is incomplete, and it says so rather than reading
            // as whole.** The bot is written and there is no verb that deletes
            // it, so this cannot be rolled back into a clean refusal — the
            // honest answer is the write that happened plus the part that did
            // not.
            Part::Ran(other) => {
                let error = other.err();
                OpenedBox {
                    answer: vec![
                        ("mailbox", serde_json::Value::Null),
                        (
                            "mailbox_note",
                            format!(
                                "THIS IDENTITY IS INCOMPLETE: the bot exists, but its box '{}' \
                                 could not be opened, so it cannot receive mail and nothing can \
                                 be posted to it. Tell the operator — repairing it takes a \
                                 person.{}",
                                name.as_str(),
                                match &error {
                                    Some(err) => format!(" The mailbox world said: {err}"),
                                    None => String::new(),
                                }
                            )
                            .into(),
                        ),
                    ],
                    failed: true,
                    error,
                }
            }
        }
    }
}

/// **The entity write of `add_entity`.** A bot's creation is the first of two
/// parts (the box is the second), written once under a `request_id`; any other
/// creation is the whole write.
async fn armed_for<F: std::future::Future>(bot: bool, work: F) -> F::Output {
    match bot {
        true => jojobot_domain::request::armed_part("entity", None, work).await,
        false => jojobot_domain::request::armed(work).await,
    }
}

/// **What opening a bot's box left**: the entries the answer carries, and, when
/// the box did not open, that it did not and the store's refusal if it gave one.
#[derive(Default)]
struct OpenedBox {
    answer: Vec<(&'static str, serde_json::Value)>,
    failed: bool,
    error: Option<jojobot_domain::mailbox::MailboxError>,
}

/// **The entity as it will exist once its creation commits**: the one a boot
/// would name, which is what the boot-ceiling check measures.
fn entity_as_it_will_be(new: &NewEntity) -> Entity {
    Entity {
        folded_names: Vec::new(),
        id: new.id.clone(),
        merged_into: None,
        kind: new.id.kind().unwrap_or(EntityKind::THING),
        name: new.name.clone(),
        aliases: new.aliases.clone(),
        source: new.source.clone(),
        crm: new.crm.clone(),
        parent: new.parent.clone(),
        boot: new.boot,
        badge: None,
        archived: None,
    }
}

/// **Where a new thing sits, decided once for both creation paths.**
struct Placed {
    parent: Option<EntityId>,
    /// The caller named no parent and did not ask for the root, so the bot that
    /// made the call is the parent.
    defaulted: bool,
}

/// **A bot is the home of what it creates.** A parent the caller named is kept.
/// `root: true` asks for none. A loop and a promise are never placed for the
/// caller: their parent says whose job they are, and a default would answer
/// that without being asked. The assistant, which holds the operator's life,
/// keeps creating at the root so the operator's things never land under a bot.
fn effective_parent(
    args: &AddEntityArgs,
    kind: Option<EntityKind>,
    caller: &EntityId,
    caller_is_there: bool,
) -> Placed {
    let named = args.parent.as_deref().map(EntityId::person);
    let placed_for_the_caller = named.is_none()
        && args.root != Some(true)
        && !matches!(kind, Some(EntityKind::RHYTHM | EntityKind::PROMISE))
        && caller_is_there
        && caller.as_str() != jojobot_domain::memory::ASSISTANT;
    match placed_for_the_caller {
        true => Placed {
            parent: Some(caller.clone()),
            defaulted: true,
        },
        false => Placed {
            parent: named,
            defaulted: false,
        },
    }
}

/// **What the receipt says about a parent it chose**: where the thing went and
/// the call that moves it, with the new parent left for the caller to fill in.
fn parent_defaulted_json(entity: &Entity) -> serde_json::Value {
    serde_json::json!({
        "parent": entity.parent.as_ref().map(EntityId::as_str),
        "note": "this call named no parent, so the thing sits under the bot that made \
                 it. To put it under something else, call rename_entity with the \
                 `arguments` in `move`, naming that parent. To create at the root, send \
                 root: true on the creation.",
        "move": {
            "tool": "rename_entity",
            "arguments": {
                "handle": entity.id.as_str(),
                "to": entity.id.as_str(),
                "parent": "<the entity it should sit under>",
            },
        },
    })
}

/// Create an entity of any kind. Screened by the write guard, so a handle
/// or name that looks like one jojobot already knows comes back as
/// candidates instead of a second record.
impl Jojobot {
    pub(crate) fn add_entity_router() -> ToolRouter<Self> {
        ToolRouter::new()
            .with_input_route((Self::add_entity_tool_attr(), Self::add_entity_with_input))
    }

    fn add_entity_with_input(
        &self,
        mut args: Parameters<AddEntityArgs>,
        input: serde_json::Map<String, serde_json::Value>,
    ) -> crate::answer::routes::Answered<'_> {
        args.0.receipt_input = Some(input);
        self.add_entity(args)
    }

    #[tool(
        description = "Bring a new entity into existence — the required first step before any \
                       other write may name it. The kinds are the `kind` argument's, which is \
                       the one place they are listed; creating a bot is creating an identity, \
                       and it opens the mailbox that bot owns in the same act. Send `sets` \
                       to set keys on the new thing in the same call: they are written as \
                       its first claim, under every guard a capture faces, and a key that is \
                       refused refuses the whole call and creates nothing. The \
                       claim is inference: a field that needs the operator's own word \
                       (testimony), or one you read in a system of record (observation), is \
                       written with capture. Receipt: `success`, `id`, any claim address, \
                       `derived` values, `changed` keys and warnings; the calling bot's setting_token_saving=on (off by default) tightens the optional-layer budget \
                       and keeps the receipt core; set it with capture sets on that bot \
                       and read claims with recall facts:true. If its handle or any of its names \
                       resembles something jojobot already knows, NOTHING is written: the \
                       result says status: blocked with candidates and how_to_proceed. Use the \
                       candidate you meant, or re-call with the override_token that refusal \
                       carries if this genuinely is a different thing sharing a name — a token \
                       lifts the one refusal that minted it and no other. A refusal on the name \
                       alone (the same name under another kind, a name that holds another, a \
                       known nickname of another, or two rare words shared with another of the \
                       same kind) also needs override_reason, shown beside the name. An exact \
                       handle \
                       collision can never be forced — a handle has exactly one owner. A creation whose aliases, or whose `sets` as a first claim, could not \
                       be read back whole in one answer is refused and nothing is made: send \
                       fewer or shorter aliases, or move the long text onto a claim. A `request_id` makes a resend safe: a repeat returns the first receipt and writes nothing, and a bot whose box did not open is finished by the same call."
    )]
    pub(crate) async fn add_entity(
        &self,
        Parameters(args): Parameters<AddEntityArgs>,
    ) -> Result<Answer, McpError> {
        // Refused here, before anything is written — see
        // [`Jojobot::attributable`].
        let caller = match self.identified_for_write(args.sid.as_deref()).await {
            Ok(caller) => caller,
            Err(refused) => return Ok(refused),
        };
        let day = self.dated(None, args.sid.as_deref()).await?;
        if args.root == Some(true) && args.parent.is_some() {
            return Ok(crate::caller::handle_declined(
                "add_entity",
                "Nothing was written. This call sent both `root: true` and `parent`: root \
                 asks for the thing to sit under nothing and parent names what it sits \
                 under. Send one of them.",
            ));
        }
        // A bot that is not in the store cannot be a parent, so a caller whose
        // bot is absent creates at the root as before. A read that failed says
        // nothing about the bot, so it refuses the call.
        let caller_is_there = match self.reads.scan_entity(&caller.bot).await {
            Ok(found) => found.is_some(),
            Err(e) => return memory_declined("add_entity", e),
        };
        let kinds = match self.reads.kind_set().await {
            Ok(kinds) => kinds,
            Err(e) => return memory_declined("add_entity", e),
        };
        let placed = effective_parent(
            &args,
            entity_id(&kinds, &args.kind, &args.handle)?.kind(),
            &caller.bot,
            caller_is_there,
        );
        let mut writing_args = args.clone();
        writing_args.sid = None;
        writing_args.parent = placed.parent.as_ref().map(|p| p.as_str().to_string());
        let write::Added {
            entity,
            first_claim,
            fold_behind,
            before,
            moves_to_now,
            floor_reads,
            floors_before,
            due_moved,
            opened,
            dropped_keys,
        } = match self
            .add_entity_write(
                jojobot_domain::actor::Attribution::bot(&jojobot_domain::actor::Actor::Bot(
                    caller.bot.clone(),
                )),
                writing_args,
                day,
                Some(caller.sid.as_str()),
                None,
            )
            .await?
        {
            Ok(written) => written,
            Err(refused) => return Ok(refused),
        };
        self.beat("add_entity", entity.id.as_str(), args.sid.as_deref())
            .await;
        let fill_reads = super::reads_left::ReadsLeft::default();
        self.fill_working_on(&caller, &entity.id, &moves_to_now, &fill_reads)
            .await;
        let mut layers = Vec::new();
        let mut body = entity_json(&entity);
        dropped_keys.write_into(&mut body);
        fill_reads.note(&mut body);
        if placed.defaulted
            && let Some(obj) = body.as_object_mut()
        {
            obj.insert("parent_defaulted".into(), parent_defaulted_json(&entity));
        }
        // **The first claim's receipt**, so the claim has an address a
        // later edit goes through, and the answer says the claim exists.
        if let (Some(fact), Some(obj)) = (&first_claim, body.as_object_mut()) {
            obj.insert(
                "first_claim".into(),
                fact_receipt_json(
                    &fill_reads.kinds(&self.reads).await,
                    fact,
                    self.dated(None, args.sid.as_deref()).await?,
                    true,
                    &mut layers,
                ),
            );
        }
        fill_reads.note(&mut body);
        // **The line a write ends with, when it gave the thing a day to
        // fall due on.** A creation holds nothing before it, so no stored
        // day is ever taken off here.
        if !super::receipt_core::single(args.receipt_input.as_ref())
            && let Some(due) = crate::answer::falls_due_sentence(&entity.id, due_moved)
        {
            layers.extend(crate::answer::postcondition_layers(due));
        }
        if let Some(fact) = &first_claim {
            layers.extend(self.status_word_layers(fact, &floor_reads).await);
            self.add_depends_on_read(fact, &caller, &mut body, &mut layers)
                .await;
        }
        let names_a_need = first_claim.as_ref().is_some_and(|fact| {
            let key = jojobot_domain::memory::readiness::DEPENDS_ON;
            fact.sets.contains(key)
                && fact
                    .fields
                    .get(key)
                    .is_some_and(|held| !held.trim().is_empty())
        });
        let needs_join = self.needs_join_layers(&entity.id, names_a_need).await;
        layers.extend(self.teaching_candidates(Some(&caller), needs_join).await);
        let changed = match fold_behind {
            Some(_) => crate::changed::Changed::not_read(),
            None => self.changed_on(&before, &entity.id).await,
        };
        // **A bot's box opens in the same call**, so the receipt names it
        // beside the bot. A box that could not be opened is said by its
        // own note and is not listed as made.
        // **With an id the call is not finished until the box is open**:
        // the same call sent again opens it and makes nothing twice.
        if opened.failed && jojobot_domain::request::carries_an_id() {
            return match opened.error {
                Some(error)
                    if !matches!(
                        crate::stopped::Stopped::of_mailbox(&error),
                        crate::stopped::Stopped::Store
                    ) =>
                {
                    crate::mailboxes::declined::mailbox_declined(error)
                }
                _ => Ok(crate::caller::handle_declined(
                    "add_entity",
                    crate::answer::WayForward::retry(
                        "The bot was made, and its box was not opened. Send the same \
                         call again with the same request_id and it opens the box and \
                         makes the bot once.",
                    ),
                )),
            };
        }
        if !opened.failed {
            jojobot_domain::request::finished();
        }
        let opened = opened.answer;
        let changed = match opened.iter().find(|(key, _)| *key == "mailbox") {
            Some((_, serde_json::Value::String(name))) => changed.and(
                crate::changed::Changed::created_for(name, crate::changed::MAILBOX),
            ),
            _ => changed,
        };
        let resumed = crate::request::resumed_layers();
        let changed = match resumed.is_empty() {
            true => changed,
            false => crate::changed::Changed::not_read(),
        };
        layers.extend(resumed);
        super::receipt_core::changes(&mut body, &mut layers, changed, args.receipt_input.as_ref());
        layers.extend(self.view_narrows_nothing_layers(&entity.id).await);
        layers.extend(
            fold_behind
                .into_iter()
                .flat_map(crate::answer::fold_behind_layers),
        );
        if let Some(obj) = body.as_object_mut() {
            for (key, value) in opened {
                obj.insert(key.into(), value);
            }
        }
        if let Some(before) = floors_before {
            let budget = jojobot_domain::text::BOOT_ANSWER.budget;
            let pushed: Vec<serde_json::Value> = self
                .boot_floors_of_bots(&floor_reads)
                .await
                .into_iter()
                .filter(|(bot, now)| {
                    *now > budget
                        && before
                            .iter()
                            .any(|(then, was)| then == bot && *was <= budget)
                })
                .map(|(bot, now)| {
                    serde_json::json!({
                        "bot": bot.as_str(),
                        "floor": now,
                        "over": now - budget,
                    })
                })
                .collect();
            if !pushed.is_empty()
                && let Some(obj) = body.as_object_mut()
            {
                obj.insert("pushes_over".into(), pushed.into());
                obj.insert(
                    "pushes_over_note".into(),
                    "this bot is created and stays. Each bot named carries more than a \
                     boot may now, so its next write that grows its charter, a starred \
                     rule or its seats is refused until its text is cut. Nothing was \
                     trimmed."
                        .into(),
                );
            }
        }
        floor_reads.note(&mut body);
        // **The parent, not the handle.** This verb composes the
        // handle out of `kind` and the slug half, which is what
        // those arguments say they are. The parent is read as a
        // person when it names no kind, exactly as a capture's
        // subject is, and that is the substitution worth naming.
        super::receipt_core::differences(
            &mut body,
            &mut layers,
            args.receipt_input.as_ref(),
            crate::answer::Difference::between(
                "parent",
                args.parent.as_deref(),
                entity.parent.as_ref().map(EntityId::as_str).unwrap_or(""),
            ),
        );
        // **The teaching that lands before the mistake, not after
        // it.** `capture` cannot be the one to teach this — a rhythm
        // must exist before anything can be captured on it, and the
        // caller who reaches for a hand-typed schedule does so on
        // the very first capture that follows. This is that
        // capture's only chance to have already been told.
        if entity.id.kind() == Some(EntityKind::RHYTHM)
            && self.untaught(RHYTHM_HISTORY_DOMAIN, &caller).await
        {
            layers.push(
                crate::answer::teaching_layer(
                    RHYTHM_HISTORY_DOMAIN,
                    crate::answer::compose::Tier::Medium,
                    "recall",
                    RHYTHM_HISTORY_TEACHING,
                )
                .taught_once(RHYTHM_HISTORY_DOMAIN)
                .outside_the_budget(),
            );
        }
        // **Shares its domain with `capture`'s line about a project**,
        // so whichever write about a project comes first is the one
        // that names the skill, and never both.
        if crate::teaching::is_project_work(entity.id.kind()) {
            layers.extend(
                self.offered_skill_layers(crate::orientation::skills::Act::ProjectWrite, &caller)
                    .await,
            );
        }
        // An ordinary creation must not offer the teaching a forced one is owed.
        if args.override_token.is_some() && self.untaught(DUPLICATE_REPAIR_DOMAIN, &caller).await {
            layers.push(
                crate::answer::teaching_layer(
                    DUPLICATE_REPAIR_DOMAIN,
                    crate::answer::compose::Tier::Medium,
                    "recall",
                    DUPLICATE_REPAIR_TEACHING,
                )
                .taught_once(DUPLICATE_REPAIR_DOMAIN)
                .outside_the_budget(),
            );
        }
        // **A creation that sits beside a thing this session was shown
        // is asked about it, once.** Only a creation that landed gets
        // here, so a guard refusal never doubles up with this.
        //
        // **A word counts only when few other things of the kind carry
        // it**, counted over the store as it stands now with the new
        // thing left out, which is how a search counts too. A store
        // that cannot be read gives an empty count,
        // in which no word is rare, so nothing is asked on a count that
        // was never taken.
        if let Ok(Some(asking)) = self.caller(args.sid.as_deref()) {
            let kind = entity.id.kind().map_or("", |kind| kind.as_token());
            let rarity = match entity.id.kind() {
                Some(of_kind) => match self.reads.list_entities(Some(of_kind)).await {
                    Ok(held) => {
                        let others: Vec<_> = held
                            .into_iter()
                            .filter(|other| other.id != entity.id)
                            .collect();
                        jojobot_domain::memory::words::Rarity::of(&others)
                    }
                    // The creation has landed: the question is not asked, and the
                    // receipt says so rather than read as a creation that
                    // resembles nothing.
                    Err(e) => {
                        super::reads_left::unchecked(
                            &mut body,
                            super::reads_left::NEAR_NAME_QUESTION,
                            "list_entities",
                            &e,
                        );
                        Default::default()
                    }
                },
                None => Default::default(),
            };
            let created = crate::seen::Creation {
                handle: entity.id.as_str(),
                kind,
                name: &entity.name,
                aliases: &entity.aliases,
                parent: entity.parent.as_ref().map(|parent| parent.as_str()),
            };
            if let Some(noticed) =
                self.registry
                    .consult_creation(asking.sid.as_str(), &created, &|word| {
                        rarity.is_rare(kind, word)
                    })
            {
                layers.push(
                    crate::answer::compose::Layer::core(
                        "creation_note",
                        noticed.question(entity.id.as_str()).into(),
                    )
                    .in_slot("teaching"),
                );
            }
        }
        Ok(super::receipt_core::answer(
            "add_entity",
            args.receipt_input.as_ref(),
            body,
            layers,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::*;

    /// The creation receipt describes identifiers and an explicit read of its claim.
    #[test]
    fn the_description_of_what_is_returned_names_the_first_claim() {
        let tools = Jojobot::tool_router().list_all();
        let tool = tools
            .iter()
            .find(|tool| tool.name == "add_entity")
            .expect("add_entity is served");
        let description = tool.description.as_deref().unwrap_or_default();
        for key in ["address", "recall", "facts", "sets"] {
            assert!(description.contains(key), "missing {key}: {description}");
        }
        assert!(
            !description.contains("returns first_claim"),
            "{description}"
        );
    }

    /// **The `kind` description names the keys a `work` or `project` carries**,
    /// and points to the projects skill for the rest. Read off the published
    /// schema and the engine's declaration, never a second copy of either.
    #[test]
    fn the_kind_description_names_the_keys_a_work_or_project_carries() {
        use jojobot_domain::memory::kinds;
        let schema = serde_json::to_value(schemars::schema_for!(AddEntityArgs))
            .expect("the schema serialises");
        let kind = schema["properties"]["kind"]["description"]
            .as_str()
            .expect("kind carries a description");
        let declared: Vec<String> = kinds::keys_of("work").into_iter().map(|f| f.key).collect();
        for key in ["status", "owner", "depends_on", "waiting_on"] {
            assert!(
                declared.iter().any(|d| d == key),
                "the engine no longer declares `{key}` on a piece of work"
            );
            assert!(
                kind.contains(&format!("`{key}`")),
                "the kind description does not name the work key `{key}`"
            );
        }
        assert!(
            kind.contains("projects"),
            "the kind description does not point to the skill that teaches project columns"
        );
    }

    /// **A `boot` token jojobot does not know is a client error, never a silent
    /// default.**
    ///
    /// This field spent a release wearing the DELETED `mailbox` parameter's
    /// description — "the mailbox this entity owns… the box need not exist
    /// yet" — so an agent reading the schema would pass a box name here
    /// intending to claim one. `Boot::from_token` maps anything but the exact
    /// `always` to `on-demand`, so the value vanished: no error, no blocked
    /// answer, the wrong boot tier written, and a caller believing it had
    /// claimed a box.
    ///
    /// A token that is no boot tier is a malformed call, exactly as a token
    /// that is no kind or no status is — the line the orientation essay draws
    /// between an error and a blocked answer.
    #[tokio::test]
    async fn an_unknown_boot_token_is_a_client_error_rather_than_a_silent_default() {
        let jojobot = handler();
        let err = jojobot
            .add_entity(Parameters(AddEntityArgs {
                boot: Some("gamma-inbox".into()),
                ..add_args("bot", "gamma", "Gamma")
            }))
            .await
            .expect_err("a token that is no boot tier is a malformed call");
        assert!(
            err.message.contains("boot") && err.message.contains("always"),
            "the error names the field and the tokens it takes: {}",
            err.message
        );

        // The two it does take still work, and `always` is not swallowed.
        // Distinct handles AND distinct names: two entities called "Alpha"
        // trip the name screen, which would answer blocked and prove nothing.
        for (handle, name, token) in [
            ("alpha-one", "Alpha One", "always"),
            ("alpha-two", "Alpha Two", "on-demand"),
        ] {
            let body = json_of(
                &jojobot
                    .add_entity(Parameters(AddEntityArgs {
                        boot: Some(token.into()),
                        ..add_args("person", handle, name)
                    }))
                    .await
                    .expect("a known token is accepted"),
            );
            assert_eq!(body["boot"], token, "{token} round-trips");
        }
    }

    use crate::memory::testing::*;

    /// 🚨 **A bare PARENT is read as a person, and the receipt says so.**
    ///
    /// ⚠️ **The parent, not the handle.** This verb takes `kind` and the slug
    /// half separately and composes them, which is what the argument says it
    /// does — announcing that on every call would be the noise a reader learns
    /// to skip. The parent is different: it is read as a person when it names
    /// no kind, exactly as `capture`'s subject is, and `capture` announces it.
    ///
    /// **Paired with a parent that needed no reading**, and with no reason
    /// given, for the reasons the sibling case on `update_entity` gives.
    #[tokio::test]
    async fn a_bare_parent_is_reported_as_read_and_a_qualified_one_is_not() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        ensure(&jojobot, "person:alpha").await;

        let bare = json_of(
            &jojobot
                .add_entity(Parameters(AddEntityArgs {
                    parent: Some("alpha".into()),
                    sid: Some(sid.clone()),
                    ..add_args("thing", "red-kite", "Red Kite")
                }))
                .await
                .expect("add_entity ok"),
        );
        assert_eq!(bare["parent"], "person:alpha", "{bare}");
        assert_eq!(bare["delta"][0]["field"], "parent", "{bare}");
        assert_eq!(bare["delta"][0]["sent"], "alpha", "{bare}");
        assert_eq!(bare["delta"][0]["stored"], "person:alpha", "{bare}");
        assert_eq!(
            bare["delta"][0]["because"],
            serde_json::Value::Null,
            "a difference with nothing to explain carries no explanation: {bare}",
        );

        let qualified = json_of(
            &jojobot
                .add_entity(Parameters(AddEntityArgs {
                    parent: Some("person:alpha".into()),
                    sid: Some(sid.clone()),
                    ..add_args("thing", "blue-kite", "Blue Kite")
                }))
                .await
                .expect("add_entity ok"),
        );
        assert_eq!(qualified["parent"], "person:alpha", "{qualified}");
        assert!(
            qualified.get("delta").is_none(),
            "a parent that needed no reading carries no delta: {qualified}",
        );

        // The positive that stops both halves passing on a verb that stopped
        // reporting parents at all: a call naming none says so and carries no
        // delta either.
        let rootless = json_of(
            &jojobot
                .add_entity(Parameters(AddEntityArgs {
                    sid: Some(sid),
                    ..add_args("thing", "green-kite", "Green Kite")
                }))
                .await
                .expect("add_entity ok"),
        );
        assert_eq!(rootless["parent"], serde_json::Value::Null, "{rootless}");
        assert!(rootless.get("delta").is_none(), "{rootless}");
    }

    /// `add_entity` creates any kind, and `list_entities` reads it back — the
    /// two halves of the entity surface, through the MCP path.
    #[tokio::test]
    async fn add_entity_then_list_entities_through_the_handler() {
        let jojobot = handler();
        let added = jojobot
            .add_entity(Parameters(AddEntityArgs {
                crm: Some("card:874".into()),
                ..add_args("project", "atlas", "Atlas")
            }))
            .await
            .expect("add ok");
        let body = json_of(&added);
        assert_eq!(
            body["id"], "project:atlas",
            "the handle keeps its lowercase kind token"
        );
        assert_eq!(
            body["type"], "Project",
            "responses name the type, schema.org-flavored"
        );
        assert_eq!(body["crm"], "card:874");

        let listed = jojobot
            .list_entities(Parameters(ListEntitiesArgs {
                kind: Some("project".into()),
                parent: None,
                offset: None,
                sid: None,
                reship: None,
            }))
            .await
            .expect("list ok");
        let body = json_of(&listed);
        assert_eq!(body["entities"][0]["id"], "project:atlas");
        assert_eq!(body["count"], 1);
    }

    /// **A caller can put an entity under another one, and a rhythm needs it.**
    ///
    /// The tree shipped in the domain and stopped at the door: every write
    /// through this verb was a root, so nothing a caller could send made a
    /// child. A kind that requires a parent then had no reachable way to be
    /// created at all, and every unit test below the door would still be green.
    ///
    /// Both halves. The refusal alone passes on a build where no rhythm can
    /// ever be written, and the child alone passes on a build where the
    /// requirement does nothing.
    #[tokio::test]
    async fn a_caller_can_name_a_parent_and_a_rhythm_is_refused_without_one() {
        let jojobot = handler();
        ensure(&jojobot, "thing:kettle").await;

        for kind in ["rhythm", "promise"] {
            let refused = json_of(
                &jojobot
                    .add_entity(Parameters(add_args(kind, "descale", "Descale")))
                    .await
                    .expect("a refusal is an answer, not a failure"),
            );
            assert_eq!(refused["status"], "blocked");
            assert_eq!(refused["wrote"], false);
            assert!(
                refused["how_to_proceed"]
                    .as_str()
                    .expect("a blocked answer says how to proceed")
                    .contains("parent"),
                "the way forward names the argument that repairs it: {refused}",
            );
        }

        let added = json_of(
            &jojobot
                .add_entity(Parameters(AddEntityArgs {
                    parent: Some("thing:kettle".into()),
                    ..add_args("rhythm", "descale", "Descale")
                }))
                .await
                .expect("add ok"),
        );
        assert_eq!(added["id"], "rhythm:descale");
        assert_eq!(
            added["parent"], "thing:kettle",
            "the parent survives the door and comes back on the entity: {added}",
        );
    }

    /// **A bot is the home of what it creates.** A parent the caller named is
    /// kept and not reported as defaulted, `root: true` asks for none, a loop
    /// and a promise are never placed for the caller, and the assistant creates
    /// at the root.
    #[test]
    fn a_creation_with_no_parent_sits_under_the_calling_bot_except_where_it_must_not() {
        let place = |args: AddEntityArgs, kind: EntityKind, caller: &str| {
            let placed = effective_parent(&args, Some(kind), &EntityId(caller.into()), true);
            (placed.parent.map(|parent| parent.0), placed.defaulted)
        };
        let bell = || add_args("thing", "brass-bell", "Brass Bell");
        let under_marge = (Some("bot:marge".to_string()), true);
        assert_eq!(place(bell(), EntityKind::THING, "bot:marge"), under_marge);
        let named = AddEntityArgs {
            parent: Some("thing:kettle".into()),
            ..bell()
        };
        assert_eq!(
            place(named, EntityKind::THING, "bot:marge"),
            (Some("thing:kettle".to_string()), false)
        );
        let root = AddEntityArgs {
            root: Some(true),
            ..bell()
        };
        assert_eq!(place(root, EntityKind::THING, "bot:marge"), (None, false));
        for kind in [EntityKind::RHYTHM, EntityKind::PROMISE] {
            assert_eq!(place(bell(), kind, "bot:marge"), (None, false));
        }
        assert_eq!(
            place(bell(), EntityKind::THING, "bot:assistant"),
            (None, false)
        );
    }

    /// `root: true` beside a `parent` is refused before anything is written.
    #[tokio::test]
    async fn root_true_beside_a_parent_is_refused_and_writes_nothing() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        ensure(&jojobot, "thing:kettle").await;
        let refused = json_of(
            &jojobot
                .add_entity(Parameters(AddEntityArgs {
                    root: Some(true),
                    parent: Some("thing:kettle".into()),
                    sid: Some(sid),
                    ..add_args("thing", "red-bike", "Red Bike")
                }))
                .await
                .expect("a refusal is an answer, not a failure"),
        );
        assert_eq!(refused["status"], "blocked", "{refused}");
        assert_eq!(refused["wrote"], false, "{refused}");
        let how = refused["how_to_proceed"].as_str().unwrap_or_default();
        assert!(how.contains("root") && how.contains("parent"), "{refused}");
    }

    /// How a refusal HANDS OVER a token, which is the thing a caller can act
    /// on — as against merely naming the argument to say no token applies.
    const OFFERS_A_TOKEN: &str = "override_token: \"";

    /// **A refusal about the PARENT says what repairs it, and does not offer a
    /// token that cannot lift it.**
    ///
    /// Both parent refusals wore the near-miss sentence, which tells a caller
    /// to re-call with an `override_token` when the handle is genuinely a
    /// different thing sharing a name. Neither refusal is overridable: a parent
    /// must exist, because nothing is created as a side effect of creating
    /// something else, and nothing is its own parent ever. A caller following
    /// that advice is refused again, is minted another token, and can repeat it
    /// for ever — a way forward that leads back to the same wall is rule 68
    /// failing while appearing to hold.
    ///
    /// Paired with the positive: the child's OWN handle resembling something
    /// that exists is the near miss, and that one is overridable and still
    /// says so.
    #[tokio::test]
    async fn a_parent_refusal_does_not_offer_a_token_that_cannot_lift_it() {
        let jojobot = handler();
        ensure(&jojobot, "thing:kettle").await;

        let missing = json_of(
            &jojobot
                .add_entity(Parameters(AddEntityArgs {
                    parent: Some("thing:no-such-bike".into()),
                    ..add_args("thing", "tau", "Tau")
                }))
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
        // Nothing resembles it, which is what makes the token minted below the
        // one this refusal would have carried rather than some other token.
        assert_eq!(
            missing["candidates"].as_array().map(Vec::len),
            Some(0),
            "no candidate resembles it: {missing}",
        );

        let itself = json_of(
            &jojobot
                .add_entity(Parameters(AddEntityArgs {
                    parent: Some("thing:sigma".into()),
                    ..add_args("thing", "sigma", "Sigma")
                }))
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
        // with one; doing that is refused again, so the loop the advice opened
        // is pinned shut here rather than only described.
        let forced = json_of(
            &jojobot
                .add_entity(Parameters(AddEntityArgs {
                    parent: Some("thing:no-such-bike".into()),
                    override_token: Some(guard::override_token(
                        &EntityId::person("thing:no-such-bike"),
                        &[],
                    )),
                    ..add_args("thing", "tau", "Tau")
                }))
                .await
                .expect("a refusal is an answer, not a failure"),
        );
        assert_eq!(
            forced["status"], "blocked",
            "a token cannot create the parent it names: {forced}",
        );

        // The positive: a near miss on the child's own handle is the refusal
        // that IS overridable, and it still offers the token. Without this the
        // two above pass on a build that never offers one at all.
        let near_miss = json_of(
            &jojobot
                .add_entity(Parameters(add_args("thing", "kettl", "Kettl")))
                .await
                .expect("a refusal is an answer, not a failure"),
        );
        assert_eq!(near_miss["status"], "blocked");
        let offered = near_miss["how_to_proceed"]
            .as_str()
            .expect("a blocked answer says how to proceed");
        assert!(
            offered.contains(OFFERS_A_TOKEN),
            "a near miss on the handle being created is lifted by a token: {near_miss}",
        );

        // **The control the two refusals above rest on: a token works.**
        // Without it, "blocked with a token" proves nothing — the same result
        // comes back on a build where no token lifts anything at all.
        let token = offered
            .split_once(OFFERS_A_TOKEN)
            .and_then(|(_, rest)| rest.split_once('"'))
            .expect("the advice hands over the token it mints")
            .0
            .to_string();
        let forced = json_of(
            &jojobot
                .add_entity(Parameters(AddEntityArgs {
                    override_token: Some(token),
                    ..add_args("thing", "kettl", "Kettl")
                }))
                .await
                .expect("add ok"),
        );
        assert_eq!(
            forced["id"], "thing:kettl",
            "the token this refusal minted lifts this refusal: {forced}",
        );
    }

    /// An unknown kind is a client error that names the closed set, rather than
    /// a record filed under a noun nobody chose.
    #[tokio::test]
    async fn an_unknown_kind_is_a_client_error() {
        let err = handler()
            .add_entity(Parameters(add_args(
                "receipt",
                "some-slug",
                "An unknown kind",
            )))
            .await
            .expect_err("must reject an unknown kind");
        assert_eq!(err.code, ErrorCode::INVALID_PARAMS);
        assert!(
            err.message.contains("person"),
            "the error must name the kinds: {}",
            err.message
        );
    }

    /// A guarded write comes back as a **successful** result whose body says
    /// nothing was written. "Needs confirmation" is an answer — the guard did its
    /// job and is handing the decision over — not an exception; delivering it as
    /// a protocol error made a working feature look like a broken server, and
    /// clients that retry or unwrap on error handle it exactly wrong.
    #[tokio::test]
    async fn a_blocked_add_returns_the_candidates_in_a_successful_result() {
        let jojobot = handler();
        jojobot
            .add_entity(Parameters(add_args("person", "alpha", "Alpha")))
            .await
            .expect("first add ok");

        let result = jojobot
            .add_entity(Parameters(add_args("person", "alpha", "Alpha Two")))
            .await
            .expect("the call succeeds; the guard answers in the body");
        let body = blocked(&result);
        assert_eq!(body["attempted"], "person:alpha");
        assert_eq!(body["candidates"][0]["handle"], "person:alpha");
        assert_eq!(body["candidates"][0]["reason"], "exact-handle");
        assert_eq!(body["candidates"][0]["source"], "user-named");

        // And nothing was written.
        let listed = json_of(
            &jojobot
                .list_entities(Parameters(ListEntitiesArgs {
                    kind: Some("person".into()),
                    parent: None,
                    offset: None,
                    sid: None,
                    reship: None,
                }))
                .await
                .expect("list ok"),
        );
        assert_eq!(listed["count"], 1);
        assert_eq!(listed["entities"][0]["name"], "Alpha");
    }

    /// **A box is what having an identity MEANS, not a thing you go and make.**
    ///
    /// The operator's ruling, and they gave it twice — once as "an unowned mailbox
    /// should not be creatable at all", and then, when the answer to that was a
    /// mint verb that takes an owner, again and harder: *"it makes no sense for
    /// us to be able to create mailboxes because there's nothing to attach them
    /// to… there should be no ownerless mailboxes and no bot without a
    /// mailbox."* Both directions of one invariant, and a separate verb can only
    /// break them: every call of it is a chance to open a box for nobody, and
    /// every bot stood up without calling it is an identity that cannot receive
    /// mail.
    ///
    /// So there is no mint. A bot's box opens with the bot, in the same act.
    #[tokio::test]
    async fn standing_up_a_bot_opens_its_box_in_the_same_act() {
        let jojobot = handler();
        let created = json_of(
            &jojobot
                .add_entity(Parameters(add_args("bot", "gamma", "Gamma")))
                .await
                .expect("add_entity call ok"),
        );
        assert_ne!(
            created["status"], "blocked",
            "the bot is created: {created}"
        );

        let boxes = jojobot
            .mailboxes
            .list_mailboxes()
            .await
            .expect("list_mailboxes ok");
        let opened = boxes
            .iter()
            .find(|b| b.name.as_str() == "gamma")
            .unwrap_or_else(|| panic!("the bot's box was never opened: {boxes:?}"));
        assert_eq!(
            opened.owner,
            EntityId("bot:gamma".into()),
            "…and it is the bot's own, by construction"
        );
    }

    /// **The name is DERIVED, never stored.** Every bot on the live server
    /// already had a box named for its handle — five for five — so the
    /// `mailbox:` field was a second copy of the handle in every real case, and
    /// a second copy is the thing this codebase names as a disease everywhere
    /// else. Derived, the two cannot drift, and there is no string left for a
    /// caller to pass, mistype, or point at somebody else's box.
    #[tokio::test]
    async fn the_box_is_named_for_its_bot_and_the_answer_says_so() {
        let jojobot = handler();
        let created = json_of(
            &jojobot
                .add_entity(Parameters(add_args("bot", "sigma", "Sigma")))
                .await
                .expect("add_entity call ok"),
        );
        assert_eq!(
            created["mailbox"], "sigma",
            "the creating call says which box it opened: {created}"
        );

        // …and the boot door agrees with it, because both read the same world.
        let booted = boot(&jojobot, "sigma").await;
        assert_eq!(booted["identity"]["owned_mailbox"]["name"], "sigma");
    }

    /// A bot is the only kind that gets one: a person is not an addressee.
    #[tokio::test]
    async fn standing_up_anything_but_a_bot_opens_no_box() {
        let jojobot = handler();
        jojobot
            .add_entity(Parameters(add_args("person", "milhouse", "Milhouse")))
            .await
            .expect("add_entity call ok");
        assert!(
            jojobot
                .mailboxes
                .list_mailboxes()
                .await
                .expect("list_mailboxes ok")
                .is_empty(),
            "only an identity that can be written to gets a box"
        );
    }

    /// **The token as a caller gets it: out of the refusal's own advice.**
    /// Sixteen hex digits is its shape, so this survives the advice being
    /// reworded.
    fn token_in(advice: &str) -> String {
        let chars: Vec<char> = advice.chars().collect();
        chars
            .windows(16)
            .find(|w| w.iter().all(char::is_ascii_hexdigit))
            .map(|w| w.iter().collect())
            .unwrap_or_else(|| panic!("the refusal must carry the token it minted: {advice}"))
    }

    async fn added(jojobot: &Jojobot, args: AddEntityArgs) -> serde_json::Value {
        let sid = args.sid.clone();
        let mut input = serde_json::json!({
            "kind": args.kind,
            "handle": args.handle,
            "name": args.name,
            "source": args.source,
            "aliases": args.aliases,
            "crm": args.crm,
            "boot": args.boot,
            "parent": args.parent,
            "root": args.root,
            "sets": args.sets,
            "override_token": args.override_token,
            "override_reason": args.override_reason,
            "request_id": args.request_id,
            "sid": args.sid,
        });
        let input = input.as_object_mut().expect("creation arguments");
        input.retain(|_, value| !value.is_null());
        let answer = jojobot
            .add_entity_with_input(Parameters(args), input.clone())
            .await
            .expect("add_entity ok");
        delivered(jojobot, answer, sid.as_deref(), "add_entity").await
    }

    /// Create `handle` named `name` past the near-miss refusal, the way a
    /// caller does: refused first, then the same call with the token it was
    /// handed. Returns the receipt of the creation that landed.
    async fn forced_past_a_near_miss(
        jojobot: &Jojobot,
        sid: &str,
        handle: &str,
        name: &str,
    ) -> serde_json::Value {
        let refused = json_of(
            &jojobot
                .add_entity(Parameters(AddEntityArgs {
                    sid: Some(sid.into()),
                    ..add_args("place", handle, name)
                }))
                .await
                .expect("add_entity ok"),
        );
        assert_eq!(refused["status"], "blocked", "{refused}");
        let token = token_in(refused["how_to_proceed"].as_str().expect("advice"));
        added(
            jojobot,
            AddEntityArgs {
                override_token: Some(token),
                sid: Some(sid.into()),
                ..add_args("place", handle, name)
            },
        )
        .await
    }

    /// Whether a receipt carries a teaching that names `needle`.
    fn teaches(receipt: &serde_json::Value, needle: &str) -> bool {
        receipt["teaching"].as_array().is_some_and(|all| {
            all.iter()
                .any(|t| t.as_str().is_some_and(|t| t.contains(needle)))
        })
    }

    /// **A creation forced past a near-miss says what repairs a duplicate,
    /// once per session, and only that creation says it.**
    ///
    /// The moment a deliberate near-duplicate is made is the one moment the
    /// repair can be named before it is needed. Three claims in one run, so
    /// each is the positive the others rest on: an ordinary creation says
    /// nothing and spends nothing; the first forced creation teaches
    /// `merge_entities` and the `archive_entity` limit; the second forced
    /// creation in the same session teaches nothing.
    #[tokio::test]
    async fn a_creation_forced_past_a_near_miss_teaches_the_duplicate_repair_once() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        let plain = json_of(
            &jojobot
                .add_entity(Parameters(AddEntityArgs {
                    sid: Some(sid.clone()),
                    ..add_args("place", "leftorium", "Leftorium")
                }))
                .await
                .expect("add_entity ok"),
        );
        assert!(
            !teaches(&plain, "merge_entities"),
            "an ordinary creation made a duplicate-repair teaching: {plain}",
        );

        let first = forced_past_a_near_miss(&jojobot, &sid, "wharf-road", "Leftorium").await;
        assert_eq!(
            first["id"], "place:wharf-road",
            "the forced creation landed: {first}"
        );
        assert!(
            teaches(&first, "merge_entities") && teaches(&first, "archive_entity"),
            "the first forced creation names the repair and the archive limit: {first}",
        );

        let second = forced_past_a_near_miss(&jojobot, &sid, "wonder-wharf", "Leftorium").await;
        assert_eq!(second["id"], "place:wonder-wharf", "{second}");
        assert!(
            !teaches(&second, "merge_entities"),
            "the teaching fired a second time in one session: {second}",
        );
    }

    /// **The duplicate-repair teaching says what a recall of the merged-away
    /// handle returns now: the `merged` status naming the survivor in
    /// `merged_into`.** A recall of that handle holds nothing and answers as
    /// nothing, so a teaching that says the handle "forwards" sends a caller to
    /// expect the survivor's claims where there are none.
    #[tokio::test]
    async fn the_duplicate_repair_teaching_says_the_merged_handle_names_its_survivor() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        created(&jojobot, &sid, "place", "leftorium", "Leftorium").await;
        let first = forced_past_a_near_miss(&jojobot, &sid, "wharf-road", "Leftorium").await;
        assert!(
            teaches(&first, "merged_into"),
            "the teaching does not say the merged-away handle names its survivor: {first}",
        );
        assert!(
            !teaches(&first, "forwards"),
            "the teaching still says the merged-away handle forwards: {first}",
        );
    }

    /// Read a kind's things through the verb a caller uses, which is what shows
    /// them to the session.
    async fn browsed(jojobot: &Jojobot, sid: &str, kind: &str) {
        let answer = jojobot
            .list_entities(Parameters(crate::memory::list_entities::ListEntitiesArgs {
                kind: Some(kind.into()),
                parent: None,
                offset: None,
                sid: Some(sid.into()),
                reship: None,
            }))
            .await
            .expect("list_entities ok");
        let shown = delivered(jojobot, answer, Some(sid), "list_entities").await;
        assert!(
            !crate::seen::entities_in(&shown).is_empty(),
            "the fixture must show an entity with its name: {shown}"
        );
    }

    /// Create a place named `name` under `handle`, as the session `sid`.
    async fn created(
        jojobot: &Jojobot,
        sid: &str,
        kind: &str,
        handle: &str,
        name: &str,
    ) -> serde_json::Value {
        added(
            jojobot,
            AddEntityArgs {
                sid: Some(sid.into()),
                ..add_args(kind, handle, name)
            },
        )
        .await
    }

    /// **A creation beside a thing this session was just shown is asked about
    /// it, once.**
    ///
    /// The guard compares a creation with the store and cannot see that the
    /// thing sits beside one a read returned a few calls ago. The question names
    /// the thing shown, the fold that would repair it, and what archive would
    /// leave behind. Every other claim rides in the same run, so each is the
    /// positive another rests on: nothing shown is asked nothing; a different
    /// kind is asked nothing; the same thing is not asked about twice.
    #[tokio::test]
    async fn a_creation_beside_a_thing_the_session_was_shown_is_asked_about_it_once() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        let seeded = created(&jojobot, &sid, "place", "wonder-wharf", "Wonder Wharf").await;
        assert!(!teaches(&seeded, "same thing"), "{seeded}");

        // Nothing has been shown to this session yet, so a creation with a
        // shared word is asked nothing.
        let unshown = created(&jojobot, &sid, "place", "leftorium", "Wonder Leftorium").await;
        assert!(!teaches(&unshown, "place:wonder-wharf"), "{unshown}");

        browsed(&jojobot, &sid, "place").await;

        // A different kind sharing the word is asked nothing.
        let other_kind = created(&jojobot, &sid, "thing", "kettle", "Wharf Kettle").await;
        assert!(!teaches(&other_kind, "place:wonder-wharf"), "{other_kind}");

        // The same kind, two shared words (one in the name, one in the handle),
        // and the thing was shown: asked. One shared word alone is not.
        let single = created(&jojobot, &sid, "place", "harbour", "Harbour Wharf").await;
        assert!(!teaches(&single, "place:wonder-wharf"), "{single}");
        let asked = created(
            &jojobot,
            &sid,
            "place",
            "contract-wonder-road",
            "Wharf Road",
        )
        .await;
        assert!(
            teaches(&asked, "place:wonder-wharf")
                && teaches(&asked, "merge_entities")
                && teaches(&asked, "archive_entity"),
            "the creation beside a thing it was shown is not asked about it: {asked}",
        );

        // Asked about once: a second creation beside the same thing is not.
        let again = created(
            &jojobot,
            &sid,
            "place",
            "contract-wonder-lane",
            "Wharf Lane",
        )
        .await;
        assert!(
            !teaches(&again, "place:wonder-wharf"),
            "the same thing was asked about twice: {again}",
        );
    }

    /// **A failed read of the kind's listing is said on the receipt, never a
    /// creation that was asked nothing** (rule 130). The creation has landed either
    /// way. Each read the call makes fails once in turn: where the question is
    /// absent, the receipt says it was not asked.
    #[tokio::test]
    async fn a_failed_listing_is_said_where_the_question_would_have_been_asked() {
        let mut said = false;
        for failing in 0..40 {
            let (healthy, blind, _) =
                crate::memory::testing::healthy_and_failing_reads(move |read| read == failing);
            let sid = writing_as(&healthy);
            created(&healthy, &sid, "place", "wonder-wharf", "Wonder Wharf").await;
            browsed(&healthy, &sid, "place").await;
            let Ok(answered) = blind
                .add_entity(Parameters(AddEntityArgs {
                    sid: Some(sid.clone()),
                    ..add_args("place", "contract-wonder-road", "Wharf Road")
                }))
                .await
            else {
                continue;
            };
            let asked = delivered(&blind, answered, Some(&sid), "add_entity").await;
            if asked["status"] == "blocked" {
                continue;
            }
            let left = left_unworked(&asked).contains(&"near_name_question".to_string());
            assert!(
                teaches(&asked, "place:wonder-wharf") || left,
                "read {failing} failed and the creation was neither asked nor said unchecked: {asked}"
            );
            said |= left;
        }
        assert!(said, "no failed read reached the listing of the kind");
    }

    /// **A word many things of the kind carry is not evidence that a creation
    /// repeats one of them.** The store holds more works than the rarity limit
    /// whose names carry the same two common words, and the session was shown all
    /// of them. A creation that shares only those words is asked nothing. The
    /// positive it rests on: a creation that shares a word only one shown thing
    /// carries is asked, and the question names that word.
    #[tokio::test]
    async fn a_creation_sharing_only_a_common_word_is_asked_nothing_and_a_rare_one_is() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        let crowd = [
            "alpha", "omega", "kappa", "sigma", "theta", "lambda", "epsilon", "iota",
        ];
        let crowded = jojobot_domain::memory::words::COMMON_AT;
        for slug in crowd.iter().take(crowded) {
            let landed =
                created(&jojobot, &sid, "work", slug, &format!("{slug} with batter")).await;
            assert_eq!(landed["id"], format!("work:{slug}"), "{landed}");
        }
        let kept = created(
            &jojobot,
            &sid,
            "work",
            "tau",
            "Tau with batter and kwikmart donutcart",
        )
        .await;
        assert_eq!(kept["id"], "work:tau", "{kept}");
        browsed(&jojobot, &sid, "work").await;

        let common = created(&jojobot, &sid, "work", "sigma", "Sigma with batter").await;
        assert_eq!(common["id"], "work:sigma", "{common}");
        assert!(
            !teaches(&common, "merge_entities"),
            "a creation sharing only common words was asked about a shown thing: {common}",
        );

        let rare = created(&jojobot, &sid, "work", "kwikmart-phi", "Phi donutcart").await;
        assert_eq!(rare["id"], "work:kwikmart-phi", "{rare}");
        assert!(
            teaches(&rare, "work:tau")
                && teaches(&rare, "'kwikmart'")
                && teaches(&rare, "'donutcart'"),
            "a creation sharing a rare word with a shown thing was not asked: {rare}",
        );

        // The limit counts the OTHER things: two others carry the word, so a
        // third creation carrying it is still asked, about the one not yet
        // asked about. A count that included the creation itself would make
        // three of them common and stay silent.
        browsed(&jojobot, &sid, "work").await;
        let third = created(
            &jojobot,
            &sid,
            "work",
            "kwikmart-omicron",
            "Omicron donutcart",
        )
        .await;
        assert_eq!(third["id"], "work:kwikmart-omicron", "{third}");
        assert!(
            teaches(&third, "work:kwikmart-phi"),
            "a word with two other carriers stopped counting: {third}",
        );
    }

    /// Create a thing under `parent`, as the session `sid`.
    async fn created_under(
        jojobot: &Jojobot,
        sid: &str,
        (kind, handle, name): (&str, &str, &str),
        parent: Option<&str>,
    ) -> serde_json::Value {
        added(
            jojobot,
            AddEntityArgs {
                sid: Some(sid.into()),
                parent: parent.map(str::to_string),
                ..add_args(kind, handle, name)
            },
        )
        .await
    }

    /// A session that created a project and one thing under it, then read the
    /// things back, which is what shows the child to the session.
    async fn shown_a_child_of_atlas() -> (Jojobot, String) {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        created(&jojobot, &sid, "project", "atlas", "Atlas").await;
        created_under(
            &jojobot,
            &sid,
            ("work", "atlas-x-donut-stand", "X Donut Stand"),
            Some("project:atlas"),
        )
        .await;
        browsed(&jojobot, &sid, "work").await;
        (jojobot, sid)
    }

    /// **A creation beside a sibling is not asked about the parent's own
    /// word, and is still asked about any other word they share.** Each branch
    /// runs on a session of its own, because a thing is asked about once and the
    /// branches would spend it for one another. The case travels the verb a
    /// caller uses, so a parent that is read and never handed to the question
    /// leaves the first branch asked and fails it.
    #[tokio::test]
    async fn a_creation_beside_a_sibling_is_not_asked_about_the_parents_own_word() {
        // The only word they share is the project's: not asked.
        let (jojobot, sid) = shown_a_child_of_atlas().await;
        let quiet = created_under(
            &jojobot,
            &sid,
            ("work", "atlas-donut-mart", "Kwik E Mart"),
            Some("project:atlas"),
        )
        .await;
        assert_eq!(quiet["id"], "work:atlas-donut-mart", "it landed: {quiet}");
        assert!(
            !teaches(&quiet, "work:atlas-x-donut-stand"),
            "the parent's own word was asked about: {quiet}",
        );

        // A sibling sharing a word the project does not give: asked.
        let (jojobot, sid) = shown_a_child_of_atlas().await;
        let asked = created_under(
            &jojobot,
            &sid,
            ("work", "atlas-donut-stand-cart", "Donut Cart"),
            Some("project:atlas"),
        )
        .await;
        assert!(
            teaches(&asked, "work:atlas-x-donut-stand"),
            "a sibling sharing a word the parent does not give was not asked: {asked}",
        );

        // The same project word with no parent to share it: asked.
        let (jojobot, sid) = shown_a_child_of_atlas().await;
        let rootless = created_under(
            &jojobot,
            &sid,
            ("work", "atlas-donut-mart", "Kwik E Mart"),
            None,
        )
        .await;
        assert!(
            teaches(&rootless, "work:atlas-x-donut-stand"),
            "a creation under no parent sharing the word was not asked: {rootless}",
        );
    }

    /// **The session that was not shown the thing is not asked about it.**
    ///
    /// The ledger is per session. Another session reading the same places leaves
    /// this one with nothing to be asked.
    #[tokio::test]
    async fn another_sessions_reading_is_not_this_sessions_question() {
        let jojobot = handler();
        let reader = writing_as(&jojobot);
        let writer = jojobot
            .registry
            .mint_with(
                &EntityId("bot:otto".into()),
                || "tst2".to_string(),
                jojobot_domain::session::mint_key,
            )
            .expect("a second session")
            .to_string();
        created(&jojobot, &reader, "place", "wonder-wharf", "Wonder Wharf").await;
        browsed(&jojobot, &reader, "place").await;

        // The positive the negative rests on: the session that read them is asked.
        let asked_of_the_reader = created(
            &jojobot,
            &reader,
            "place",
            "contract-wonder-road",
            "Wharf Road",
        )
        .await;
        assert!(
            teaches(&asked_of_the_reader, "place:wonder-wharf"),
            "the session that read the places was not asked: {asked_of_the_reader}",
        );
        let asked_of_the_writer = created(
            &jojobot,
            &writer,
            "place",
            "contract-wonder-lane",
            "Wharf Lane",
        )
        .await;
        assert!(
            !teaches(&asked_of_the_writer, "place:wonder-wharf"),
            "a thing this session never saw was asked about: {asked_of_the_writer}",
        );
    }

    /// Fold `duplicate` into `survivor`, as the session `sid`.
    async fn merged(jojobot: &Jojobot, sid: &str, duplicate: &str, survivor: &str) {
        let landed = json_of(
            &jojobot
                .merge_entities(Parameters(crate::memory::merge_entities::MergeArgs {
                    request_id: None,
                    duplicate: duplicate.into(),
                    survivor: survivor.into(),
                    reason: None,
                    recorded_at: None,
                    sid: Some(sid.into()),
                }))
                .await
                .expect("merge ok"),
        );
        assert_eq!(landed["merged"], duplicate, "the merge landed: {landed}");
    }

    /// **A handle that was merged away is never the thing a creation is asked
    /// about, whether the session was shown it before the merge or reads it
    /// after.** Asking about it suggests a merge that answers `AlreadyMerged`.
    ///
    /// Two sessions, because the two ways the ledger can be handed a folded
    /// handle are different: the one that merged held it as a live thing, and
    /// the one that reads the husk afterwards is shown it as a status. Each
    /// is paired with an unmerged thing shown the same way, which is still
    /// asked about, so an empty ledger cannot pass for a correct one.
    #[tokio::test]
    async fn a_merged_away_handle_is_not_the_thing_a_creation_is_asked_about() {
        let jojobot = handler();
        let merger = writing_as(&jojobot);
        let reader = jojobot
            .registry
            .mint_with(
                &EntityId("bot:otto".into()),
                || "tst2".to_string(),
                jojobot_domain::session::mint_key,
            )
            .expect("a second session")
            .to_string();
        created(&jojobot, &merger, "thing", "teapot", "Mill Race Weir").await;
        created(&jojobot, &merger, "thing", "piano", "Grist Works").await;
        created(&jojobot, &merger, "thing", "canoe", "Mill Pond").await;

        // The merging session was shown all three, then folds the first.
        browsed(&jojobot, &merger, "thing").await;
        merged(&jojobot, &merger, "thing:teapot", "thing:piano").await;
        let asked = created(&jojobot, &merger, "thing", "pond-cross", "Mill Lane Cross").await;
        assert!(
            teaches(&asked, "thing:canoe"),
            "the unmerged thing it was shown is no longer asked about: {asked}",
        );
        assert!(
            !teaches(&asked, "thing:teapot"),
            "the session that merged was asked about the handle it merged away: {asked}",
        );

        // The reading session lists the things, then reads the folded handle's
        // husk, which makes the husk the most recently shown.
        browsed(&jojobot, &reader, "thing").await;
        jojobot
            .recall(Parameters(crate::memory::recall::RecallArgs {
                sid: Some(reader.clone()),
                ..crate::memory::testing::recall_args("thing:teapot")
            }))
            .await
            .expect("recall ok");
        let asked = created(
            &jojobot,
            &reader,
            "thing",
            "backup-drive",
            "Pond Canoe Quay",
        )
        .await;
        // **A live thing the reader was shown, and not one in particular.** The
        // survivor carries the folded handle's name as an alias, so it shares as
        // many words with the creation as the canoe does, and the one shown most
        // recently wins the tie. Which that is depends on the order the listing
        // came in, and this case is about the husk and not about that order.
        assert!(
            teaches(&asked, "thing:canoe") || teaches(&asked, "thing:piano"),
            "a live thing the reader was shown is not asked about: {asked}",
        );
        assert!(
            !teaches(&asked, "thing:teapot"),
            "the session that read the husk was asked about the merged-away handle: {asked}",
        );
    }

    /// **A read's answer is the same whether or not the session is being
    /// remembered.** The ledger changes no read: the same listing, asked with a
    /// session and without one, comes back byte for byte alike.
    #[tokio::test]
    async fn remembering_what_a_read_showed_changes_nothing_the_read_says() {
        let jojobot = handler();
        let sid = writing_as(&jojobot);
        created(&jojobot, &sid, "place", "wonder-wharf", "Wonder Wharf").await;
        let ask = |sid: Option<String>| {
            let jojobot = jojobot.clone();
            async move {
                json_of(
                    &jojobot
                        .list_entities(Parameters(crate::memory::list_entities::ListEntitiesArgs {
                            kind: Some("place".into()),
                            parent: None,
                            sid,
                            offset: None,
                            reship: None,
                        }))
                        .await
                        .expect("list_entities ok"),
                )
            }
        };
        let anonymous = ask(None).await;
        let remembered = ask(Some(sid)).await;
        assert_eq!(anonymous["count"], 1, "{anonymous}");
        assert_eq!(
            anonymous["entities"], remembered["entities"],
            "remembering what was shown changed what the read said",
        );
        assert!(
            remembered.get("teaching").is_none(),
            "a read carries a note: {remembered}",
        );
    }
    /// 🚨 **A guarded key in a creation's `sets` is judged as a capture judges
    /// it.** `reports_to` is written only by whom its declaration licenses, and
    /// a creation that carried it in `sets` once skipped the check, so any
    /// caller could place a new bot under any manager. Only the named manager
    /// or a bot above it may place the new bot; an unrelated caller creates
    /// nothing. This differs from adopting an existing unmanaged bot.
    #[tokio::test]
    async fn a_non_head_creates_a_new_bot_under_itself_or_below() {
        let jojobot = handler();
        ensure(&jojobot, "bot:omega").await;
        ensure(&jojobot, "bot:assistant").await;
        let assistant = as_bot(&jojobot, "assistant");
        capture_as(
            &jojobot,
            &assistant,
            CaptureArgs {
                sets: Some([("reports_to".into(), "bot:assistant".into())].into()),
                ..capture_args("bot:omega", "Omega reports to the assistant")
            },
        )
        .await;
        let placing = |sid: String| AddEntityArgs {
            sid: Some(sid),
            sets: Some(
                [("reports_to".to_string(), "bot:omega".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..add_args("bot", "sigma", "Sigma")
        };

        // `TEST_SID` is bot:otto, who cannot adopt.
        let refused = blocked(
            &jojobot
                .add_entity(Parameters(placing(TEST_SID.into())))
                .await
                .expect("a refusal is an answer, not a failure"),
        );
        assert_eq!(refused["wrote"], false, "{refused}");
        assert!(
            refused["how_to_proceed"]
                .as_str()
                .is_some_and(|how| how.contains("bot:assistant")),
            "the refusal names the bot that may place it: {refused}"
        );
        let after = json_of(
            &jojobot
                .list_entities(Parameters(ListEntitiesArgs {
                    kind: Some("bot".into()),
                    parent: None,
                    offset: None,
                    sid: None,
                    reship: None,
                }))
                .await
                .expect("list ok"),
        );
        assert!(
            !after.to_string().contains("bot:sigma"),
            "a refused creation leaves nothing behind: {after}"
        );

        // The non-head creates the same bot under itself.
        let omega = as_bot(&jojobot, "omega");
        let landed = json_of(
            &jojobot
                .add_entity(Parameters(placing(omega.clone())))
                .await
                .expect("add ok"),
        );
        assert_ne!(landed["status"], "blocked", "{landed}");
        let held = fields_of(&jojobot, "bot:sigma").await;
        assert_eq!(held["reports_to"], "bot:omega", "{held}");
        let below = json_of(
            &jojobot
                .add_entity(Parameters(AddEntityArgs {
                    sid: Some(omega),
                    sets: Some([("reports_to".into(), "bot:sigma".into())].into()),
                    ..add_args("bot", "gamma", "Gamma")
                }))
                .await
                .expect("create under a report"),
        );
        assert_ne!(below["status"], "blocked", "{below}");
        assert_eq!(
            fields_of(&jojobot, "bot:gamma").await["reports_to"],
            "bot:sigma"
        );
    }
    /// **A bot in the chart but beside the named manager creates nothing under
    /// it.** Omega and bart both report to the assistant, so bart is neither the
    /// manager named nor above it. Paired in one read with omega, who names itself
    /// and lands the same bot, so a rule that refused every creation would not pass.
    #[tokio::test]
    async fn a_bot_beside_the_named_manager_creates_nothing_under_it() {
        let jojobot = handler();
        for bot in ["bot:omega", "bot:bart", "bot:assistant"] {
            ensure(&jojobot, bot).await;
        }
        let assistant = as_bot(&jojobot, "assistant");
        for bot in ["bot:omega", "bot:bart"] {
            capture_as(
                &jojobot,
                &assistant,
                CaptureArgs {
                    sets: Some([("reports_to".into(), "bot:assistant".into())].into()),
                    ..capture_args(bot, "reports to the assistant")
                },
            )
            .await;
        }
        let placing = |sid: String| AddEntityArgs {
            sid: Some(sid),
            sets: Some([("reports_to".to_string(), "bot:omega".to_string())].into()),
            ..add_args("bot", "sigma", "Sigma")
        };

        let refused = blocked(
            &jojobot
                .add_entity(Parameters(placing(as_bot(&jojobot, "bart"))))
                .await
                .expect("a refusal is an answer, not a failure"),
        );
        assert_eq!(refused["wrote"], false, "{refused}");
        assert!(
            refused["how_to_proceed"]
                .as_str()
                .is_some_and(|how| how.contains("bot:omega")),
            "the refusal names the manager that may place it: {refused}"
        );

        let landed = json_of(
            &jojobot
                .add_entity(Parameters(placing(as_bot(&jojobot, "omega"))))
                .await
                .expect("add ok"),
        );
        assert_ne!(landed["status"], "blocked", "{landed}");
        assert_eq!(
            fields_of(&jojobot, "bot:sigma").await["reports_to"],
            "bot:omega"
        );
    }
    /// 🚨 **A creation at a handle a renamed thing used to wear is judged as the
    /// NEW thing it makes.** A rename frees the old handle, and a new bot may
    /// take it. The licence check resolves a subject to the handle it answers to
    /// now so a renamed bot cannot raise its own ceiling by its former name, but
    /// a thing being created has no former handle: resolving it found the bot
    /// that used to wear the name, and judged the new bot as that one. Here the
    /// renamed bot creates a new bot at its old handle and sets that new bot's
    /// ceiling, which a different identity may do. Paired with the same write
    /// naming the renamed bot itself, which is refused.
    #[tokio::test]
    async fn a_creation_at_a_handle_a_renamed_thing_used_to_wear_is_judged_as_the_new_thing() {
        let jojobot = handler();
        // Named apart from its slug, so the ordinary same-name screen has
        // nothing to say about the new bot that takes the freed handle.
        jojobot
            .add_entity(Parameters(AddEntityArgs {
                sid: Some(TEST_SID.into()),
                ..add_args("bot", "omega", "The Original")
            }))
            .await
            .expect("add ok");
        let renamed = json_of(
            &jojobot
                .rename_entity(Parameters(crate::memory::rename_entity::RenameEntityArgs {
                    request_id: None,
                    handle: "bot:omega".into(),
                    to: "bot:delta".into(),
                    parent: None,
                    recorded_at: None,
                    override_token: None,
                    override_reason: None,
                    sid: Some(TEST_SID.into()),
                }))
                .await
                .expect("rename ok"),
        );
        assert_ne!(renamed["status"], "blocked", "{renamed}");
        let delta = as_bot(&jojobot, "delta");
        let ceiling = || {
            Some(
                [("thought_capacity".to_string(), "5".to_string())]
                    .into_iter()
                    .collect(),
            )
        };

        // The renamed bot sets a ceiling on a NEW bot at its old handle.
        let created = json_of(
            &jojobot
                .add_entity(Parameters(AddEntityArgs {
                    sid: Some(delta.clone()),
                    sets: ceiling(),
                    ..add_args("bot", "omega", "The Spare")
                }))
                .await
                .expect("add ok"),
        );
        assert_ne!(created["status"], "blocked", "{created}");
        assert_eq!(created["id"], "bot:omega", "{created}");

        // The pair: the same bot setting its OWN ceiling is still refused.
        let own = blocked(
            &jojobot
                .capture(Parameters(CaptureArgs {
                    sid: Some(delta),
                    fields: ceiling(),
                    ..capture_args("bot:delta", "raising my own ceiling")
                }))
                .await
                .expect("a refusal is an answer"),
        );
        assert_eq!(own["wrote"], false, "{own}");
    }

    /// 🚨 **A bot another bot already reports to, as text, is the head of a
    /// chart when it is made, and its creator cannot name itself its manager.**
    /// A manager written before the store checked it can sit as plain text
    /// naming a handle nothing wore yet. The creation reads the chart with that
    /// text in it, so the bot made under that handle already has a report, and
    /// the same bot made under a handle nothing names lands, which the
    /// neighbouring case holds.
    #[tokio::test]
    async fn a_creation_under_a_handle_a_stored_report_names_is_refused_as_a_chart_head() {
        let (jojobot, served) = crate::harness::handler_staged();
        ensure(&jojobot, "bot:omega").await;
        ensure(&jojobot, "bot:alpha").await;
        // The legacy row: alpha's manager is text naming `bot:sigma`, which does
        // not exist. The guard refuses this write, so it is staged past it.
        served.fields_past_the_guard("bot:alpha", &[("reports_to", "bot:sigma")]);
        let placing = |sid: String| AddEntityArgs {
            sid: Some(sid),
            sets: Some(
                [("reports_to".to_string(), "bot:omega".to_string())]
                    .into_iter()
                    .collect(),
            ),
            ..add_args("bot", "sigma", "Sigma")
        };

        let omega = as_bot(&jojobot, "omega");
        let refused = blocked(
            &jojobot
                .add_entity(Parameters(placing(omega)))
                .await
                .expect("a refusal is an answer, not a failure"),
        );
        assert_eq!(refused["wrote"], false, "{refused}");
        // **The way forward is the two steps**, in the words a caller can follow:
        // make it with no manager, then write the manager on it as itself.
        let how = refused["how_to_proceed"].as_str().unwrap_or_default();
        assert!(
            how.contains("bot:sigma")
                && how.contains("create it without reports_to")
                && how.contains("write reports_to on it as itself"),
            "the refusal names the head and the two-step route: {refused}"
        );
        let after = json_of(
            &jojobot
                .list_entities(Parameters(ListEntitiesArgs {
                    kind: Some("bot".into()),
                    parent: None,
                    offset: None,
                    sid: None,
                    reship: None,
                }))
                .await
                .expect("list ok"),
        );
        assert!(
            !after.to_string().contains("bot:sigma"),
            "a refused creation leaves nothing behind: {after}"
        );

        // **The route works.** The bot is made with no manager, and then, as
        // itself, it is placed under the bot that wanted it there.
        let bare = AddEntityArgs {
            sid: Some(as_bot(&jojobot, "omega")),
            ..add_args("bot", "sigma", "Sigma")
        };
        let made = json_of(&jojobot.add_entity(Parameters(bare)).await.expect("add ok"));
        assert_ne!(made["status"], "blocked", "made with no manager: {made}");
        let as_itself = as_bot(&jojobot, "sigma");
        let placed = json_of(
            &jojobot
                .capture(Parameters(CaptureArgs {
                    sid: Some(as_itself),
                    sets: Some(
                        [("reports_to".to_string(), "bot:omega".to_string())]
                            .into_iter()
                            .collect(),
                    ),
                    ..capture_args("bot:sigma", "sigma reports to omega")
                }))
                .await
                .expect("capture ok"),
        );
        assert_ne!(placed["status"], "blocked", "placed as itself: {placed}");
        let held = fields_of(&jojobot, "bot:sigma").await;
        assert_eq!(held["reports_to"], "bot:omega", "{held}");
    }

    /// **A creation names the thing it made, and with `sets` the first claim
    /// and each key**; a key has no `from`, because nothing was there before.
    #[tokio::test]
    async fn a_creation_lists_the_thing_and_with_sets_its_first_claim_and_keys() {
        let jojobot = handler();
        writing_as(&jojobot);

        let bare = json_of(
            &jojobot
                .add_entity(Parameters(add_args("person", "bart", "Bart")))
                .await
                .expect("add ok"),
        );
        let changed = bare["changed"]
            .as_array()
            .unwrap_or_else(|| panic!("a list of changes: {bare}"));
        assert_eq!(changed.len(), 1, "{bare}");
        assert_eq!(changed[0]["on"], "person:bart", "{bare}");
        assert_eq!(changed[0]["what"], "created", "{bare}");

        let with_sets = json_of(
            &jojobot
                .add_entity(Parameters(AddEntityArgs {
                    sets: Some(
                        [("mood".to_string(), "cheerful".to_string())]
                            .into_iter()
                            .collect(),
                    ),
                    ..add_args("person", "lisa", "Lisa")
                }))
                .await
                .expect("add ok"),
        );
        let changed = with_sets["changed"]
            .as_array()
            .unwrap_or_else(|| panic!("a list of changes: {with_sets}"));
        let address = with_sets["first_claim"]["address"]
            .as_str()
            .unwrap_or_else(|| panic!("a first claim: {with_sets}"));
        assert!(
            changed
                .iter()
                .any(|c| c["on"] == "person:lisa" && c["what"] == "created"),
            "the thing is named: {with_sets}"
        );
        assert!(
            changed
                .iter()
                .any(|c| c["on"] == address && c["what"] == "created"),
            "the first claim is named by its address: {with_sets}"
        );
        let key = changed
            .iter()
            .find(|c| c["what"] == "key")
            .unwrap_or_else(|| panic!("the key is named: {with_sets}"));
        assert_eq!(key["on"], "person:lisa", "{with_sets}");
        assert_eq!(key["key"], "mood", "{with_sets}");
        assert_eq!(key["to"], "cheerful", "{with_sets}");
        assert!(key.get("from").is_none(), "nothing was there: {with_sets}");
    }

    /// **Creating a bot names the box it opens** (card 2347). The box is made
    /// beside the bot in the same call, so the receipt lists it after the bot.
    /// The control is a creation of a kind that opens no box: its list holds the
    /// thing alone.
    #[tokio::test]
    async fn creating_a_bot_names_the_box_it_opens() {
        let jojobot = handler();
        writing_as(&jojobot);

        let bot = json_of(
            &jojobot
                .add_entity(Parameters(add_args("bot", "sigma", "Sigma")))
                .await
                .expect("add ok"),
        );
        assert_ne!(bot["status"], "blocked", "{bot}");
        let changed = bot["changed"]
            .as_array()
            .unwrap_or_else(|| panic!("a list of changes: {bot}"));
        assert_eq!(changed.len(), 2, "{bot}");
        assert_eq!(changed[0]["on"], "bot:sigma", "{bot}");
        assert_eq!(changed[0]["what"], "created", "{bot}");
        assert_eq!(changed[1]["on"], bot["mailbox"], "{bot}");
        assert_eq!(changed[1]["on"], "sigma", "{bot}");
        assert_eq!(changed[1]["what"], "created", "{bot}");
        assert_eq!(changed[1]["key"], "mailbox", "{bot}");

        let person = json_of(
            &jojobot
                .add_entity(Parameters(add_args("person", "lisa", "Lisa")))
                .await
                .expect("add ok"),
        );
        assert_eq!(
            person["changed"].as_array().map(Vec::len),
            Some(1),
            "a thing that is not a bot opens no box: {person}"
        );
    }

    /// **A store that fails the read of the calling bot does not root the
    /// thing.** An absent bot creates at the root, but a read that failed says
    /// nothing about the bot: the call is refused and nothing is written.
    #[tokio::test]
    async fn a_failed_read_of_the_calling_bot_creates_nothing() {
        let (healthy, blind) = crate::memory::testing::healthy_and_blind();
        writing_as(&healthy);
        writing_as(&blind);

        let refused = blind
            .add_entity(Parameters(add_args("person", "lisa", "Lisa")))
            .await;
        assert!(refused.is_err(), "the failed read refuses the call");
        let made = healthy
            .reads
            .list_entities(None)
            .await
            .expect("the store lists")
            .into_iter()
            .any(|e| e.id.0 == "person:lisa");
        assert!(!made, "nothing was written");
    }
    #[tokio::test]
    async fn oversized_aliases_are_refused_with_or_without_settings() {
        let jojobot = handler();
        let many: Vec<String> = (0..200)
            .map(|i| format!("alias {i} {}", "z".repeat(150)))
            .collect();
        for kind in ["bot", "thing"] {
            for sets in [
                serde_json::json!({}),
                serde_json::json!({"rule_seats": "3"}),
            ] {
                let answer = json_of(&jojobot.add_entity(Parameters(serde_json::from_value(serde_json::json!({
                    "kind": kind, "handle": "sigma", "name": "Sigma", "source": "user-named",
                    "sid": TEST_SID, "aliases": many, "sets": sets
                })).unwrap())).await.unwrap());
                assert_eq!(answer["status"], "blocked", "{answer}");
                assert_eq!(answer["wrote"], false, "{answer}");
                assert_eq!(
                    answer.get("floor_parts").is_some(),
                    kind == "bot",
                    "{answer}"
                );
                if kind == "bot" {
                    assert!(answer.to_string().contains("aliases"), "{answer}");
                }
            }
        }
        for (slug, aliases, sets) in [
            ("sigma", serde_json::json!(["Sig"]), serde_json::json!({})),
            (
                "omega",
                serde_json::json!([]),
                serde_json::json!({"note": "v".repeat(10_000)}),
            ),
        ] {
            let answer = json_of(
                &jojobot
                    .add_entity(Parameters(
                        serde_json::from_value(serde_json::json!({
                            "kind": "bot", "handle": slug, "name": slug, "source": "user-named",
                            "sid": TEST_SID, "aliases": aliases, "sets": sets
                        }))
                        .unwrap(),
                    ))
                    .await
                    .unwrap(),
            );
            assert_eq!(answer["id"], format!("bot:{slug}"), "{answer}");
        }
    }
}

#[cfg(test)]
mod surface_tests;
