//! **`add_entity` and `update_entity`: a thing made or named anew, and what the call sets on it**,
//! decided and answered in one turn.
//!
//! What a call sets is one claim about the thing, under the rules every claim is under. A bot comes
//! with its box and with the release notes it was told, in the same save.

use jojobot_domain::actor::{Actor, Attribution};
use jojobot_domain::attention;
use jojobot_domain::log::RecordId;
use jojobot_domain::log::claims::{Reads, State, turn::Turn};
use jojobot_domain::memory::{kinds, readiness::DEPENDS_ON, review, types};
use serde_json::{Map, Value, json};

use super::add_entity::AddEntityArgs;
use super::declined::TokenSlot;
use super::update_entity::UpdateEntityArgs;
use super::writing::{Halt, Writing};
use super::written::*;
use super::*;
use crate::answer::compose::{Layer, Tier};
use crate::changed::Changed;
use crate::orientation::skills::Act as Skill;
use crate::teaching::*;

/// What a call does to a thing, in the types the rules read.
struct Asked {
    act: Act,
    sets: Fields,
    /// Why the thing is another one than the thing it resembles, when the call insists.
    reason: Option<String>,
    /// The review was sent, and no label with it.
    reviewed: bool,
    slot: TokenSlot,
    today: jiff::civil::Date,
}

enum Act {
    Make {
        new: NewEntity,
        /// A thing sent with no parent sits under the bot that makes it.
        under_its_maker: bool,
        /// The thing this one is declared to be another than, though their names are near.
        near: Option<EntityId>,
        app: Option<jojobot_domain::app::AppStamp>,
    },
    Edit(EntityId, EntityPatch),
}

/// What a call left on one thing.
pub(crate) struct Left {
    pub(crate) entity: Entity,
    pub(crate) fact: Option<Fact>,
    changed: Changed,
    dropped: super::placement_gate::DroppedKeys,
    /// What this verb adds to the answer.
    body: Map<String, Value>,
    /// The revision of a claim this call wrote over.
    revised: Option<Layer>,
    /// The parent jojobot chose.
    placed: bool,
}

impl Left {
    /// What a repeat of the call is told.
    fn landed(&self) -> String {
        let address = self.fact.as_ref().map(|fact| fact.address().to_string());
        let mut landed = json!({ "handle": self.entity.id.as_str() });
        if let Some(address) = address {
            landed["address"] = address.into();
        }
        landed.to_string()
    }
}

impl Asked {
    fn made(
        kinds: &kinds::KindSet,
        args: &mut AddEntityArgs,
        today: jiff::civil::Date,
    ) -> Result<Self, Halt> {
        let slot = TokenSlot::from(&*args);
        let lifts = (args.override_token.take(), args.override_reason.take());
        let reason = guard::kept_override_reason(lifts.0.as_deref(), lifts.1.as_deref());
        let reason = reason.map(str::to_string);
        let new = NewEntity {
            aliases: args.aliases.take().unwrap_or_default(),
            crm: args.crm.take(),
            parent: args.parent.as_deref().map(EntityId::person),
            boot: parse_boot(args.boot.as_deref())?,
            override_token: lifts.0,
            override_reason: lifts.1,
            ..NewEntity::new(
                entity_id(kinds, &args.kind, &args.handle)?,
                std::mem::take(&mut args.name),
                std::mem::take(&mut args.source),
            )
        };
        let act = Act::Make {
            new,
            under_its_maker: false,
            near: None,
            app: None,
        };
        let sets = args.sets.take().unwrap_or_default();
        Ok(Asked {
            act,
            sets,
            reason,
            reviewed: false,
            slot,
            today,
        })
    }

    fn edited(args: &mut UpdateEntityArgs, today: jiff::civil::Date) -> Self {
        let slot = TokenSlot::from(&*args);
        let patch = EntityPatch {
            name: args.name.take(),
            aliases: args.aliases.take(),
            source: args.source.take(),
            crm: args.crm.take(),
            session: None,
            override_token: args.override_token.take(),
            override_reason: args.override_reason.take(),
        };
        let lifts = (
            patch.override_token.as_deref(),
            patch.override_reason.as_deref(),
        );
        let reason = guard::kept_override_reason(lifts.0, lifts.1).map(str::to_string);
        let sets = args.sets.take().unwrap_or_default();
        let reviewed = args.reviewed == Some(true) && !patch.edits_a_label();
        let act = Act::Edit(EntityId::person(&args.handle), patch);
        Asked {
            act,
            sets,
            reason,
            reviewed,
            slot,
            today,
        }
    }
}

impl Jojobot {
    pub(crate) async fn make(
        &self,
        mut args: AddEntityArgs,
        sent: Map<String, Value>,
    ) -> Result<Answer, Halt> {
        let sid = args.sid.take();
        let call = self.writing("add_entity", sid.as_deref()).await?;
        if args.root == Some(true) && args.parent.is_some() {
            return Err(crate::caller::handle_declined(
                call.verb,
                "Nothing was written. This call sent both `root: true` and `parent`: root asks \
                 for the thing to sit under nothing and parent names what it sits under. Send one \
                 of them.",
            )
            .into());
        }
        // **The former writer stored a bot and its box as two parts.** One it left after the
        // first gets its box from the same call, and nothing is made twice.
        if args.kind.trim() == EntityKind::BOT.as_token()
            && jojobot_domain::request::skip("entity").is_some()
        {
            let bot = entity_id(&self.reads.kind_set(), &args.kind, &args.handle)?;
            return self.finish_a_bot(bot, &call).await;
        }
        let (at_the_root, insists) = (args.root == Some(true), args.override_token.is_some());
        let mut asked = Asked::made(&self.reads.kind_set(), &mut args, call.day(None).await?)?;
        let mut floors = None;
        if let Act::Make {
            new,
            under_its_maker,
            ..
        } = &mut asked.act
        {
            *under_its_maker = new.parent.is_none() && !at_the_root;
            // A new bot is on every other bot's start, so each is weighed before and after.
            if new.id.kind() == Some(EntityKind::BOT) {
                floors = Some(self.boot_floors_of_bots(&call.reads).await);
            }
        }
        let (me, slot) = (self.clone(), TokenSlot::default());
        let left = self
            .in_a_turn(&call, move |turn| me.changed_thing(turn, asked))
            .await;
        let mut left = left.map_err(|refused| halted(refused, call.verb, &slot))?;
        call.beat(left.entity.id.as_str()).await;
        if let Some(floors) = floors {
            left.body.extend(self.pushes_over(floors, &call).await);
        }
        let mut layers = self.taught_of_a_new_thing(&left, insists, &call).await;
        layers.extend(self.beside_what_was_shown(&left.entity, &call));
        Ok(self.receipt_of_a_thing(left, layers, &call, &sent).await)
    }

    /// **A stored bot gets the box it lacks**, under the id the former writer began with.
    async fn finish_a_bot(&self, bot: EntityId, call: &Writing<'_>) -> Result<Answer, Halt> {
        let held =
            self.mailboxes.list_mailboxes().await.map_err(|unread| {
                Halt::declined(call.verb, MemoryError::Store(unread.to_string()))
            })?;
        let held = held.into_iter().find(|held| held.owner == bot);
        let held = held.map(|held| held.name.0);
        let (id, run) = (bot.clone(), Some(call.caller.sid.as_str().to_string()));
        let actor = Actor::Bot(call.caller.bot.clone());
        let decide = move |turn: &mut Turn<'_>| {
            let entity = turn.thing(&id)?;
            let name = match held {
                Some(name) => name,
                None => turn.open_box(&entity.id)?.0,
            };
            let landed = json!({ "handle": entity.id.as_str() }).to_string();
            Ok(((entity.id, name), landed))
        };
        let done = self
            .in_a_turn_by(actor, run, call.reads.clone(), decide)
            .await;
        let (id, name) = done.map_err(|refused| refused.halt(call.verb, &TokenSlot::default()))?;
        jojobot_domain::request::finished();
        call.beat(id.as_str()).await;
        let body = json!({ "success": true, "id": id.as_str(), "mailbox": name });
        Ok(call.receipt(body, crate::request::resumed_layers()))
    }

    pub(crate) async fn rename_or_set(
        &self,
        mut args: UpdateEntityArgs,
        sent: Map<String, Value>,
    ) -> Result<Answer, Halt> {
        let sid = args.sid.take();
        let call = self.writing("update_entity", sid.as_deref()).await?;
        let today = call.day(None).await?;
        let handle = EntityId::person(&args.handle);
        if args
            .reviewed
            .is_some_and(|sent| !sent || self.review_stamp(&call.caller.bot).is_none())
        {
            return Err(blocked_body(
                "UpdateEntity",
                &handle,
                &[],
                "Nothing was written. `reviewed` marks a thing reviewed and only the bot `defrag` \
                 sends it, with `true`. Send the call without it.",
            )
            .into());
        }
        if args.handle.contains(',') {
            return self.review_many(args, today, &call).await;
        }
        let asked = Asked::edited(&mut args, today);
        let me = self.clone();
        let left = self
            .in_a_turn(&call, move |turn| me.changed_thing(turn, asked))
            .await;
        let left = left.map_err(|refused| halted(refused, call.verb, &TokenSlot::default()))?;
        call.beat(left.entity.id.as_str()).await;
        Ok(self
            .receipt_of_a_thing(left, Vec::new(), &call, &sent)
            .await)
    }

    /// **A thing an app or a scenario makes**: the same decision, answered with the thing and its
    /// first claim. A scenario declares the things whose names are near and that are two.
    pub(crate) async fn made_by(
        &self,
        by: Attribution<'_>,
        mut args: AddEntityArgs,
        today: jiff::civil::Date,
        declared_near: Option<&str>,
    ) -> Result<Left, Halt> {
        let refuse = |why: &str| Halt::declined("add_entity", MemoryError::InvalidFact(why.into()));
        if matches!(by.actor, Actor::Operator | Actor::System(_)) {
            return Err(refuse("this actor does not create things yet"));
        }
        let mut asked = Asked::made(&self.reads.kind_set(), &mut args, today)?;
        if let Act::Make { near, app, .. } = &mut asked.act {
            *near = declared_near.map(|near| EntityId(near.to_string()));
            *app = by.app_stamp.cloned();
        }
        let (me, reads) = (self.clone(), Default::default());
        let decide = move |turn: &mut Turn<'_>| me.changed_thing(turn, asked);
        let made = self
            .in_a_turn_by(by.actor.clone(), None, reads, decide)
            .await;
        made.map_err(|refused| halted(refused, "add_entity", &TokenSlot::default()))
    }

    /// **The whole decision**, over one State.
    fn changed_thing(&self, turn: &mut Turn<'_>, asked: Asked) -> Result<(Left, String), Refused> {
        let was = turn.now.clone();
        let Asked {
            act,
            mut sets,
            mut reason,
            reviewed,
            slot,
            today,
        } = asked;
        let thing = match &act {
            Act::Make { new, .. } => new.id.clone(),
            Act::Edit(handle, _) => member(&was, handle)?,
        };
        if let Some(refused) = jojobot_domain::voucher::refuses_engine_only_write(&thing) {
            return Err(refused.into());
        }
        let bot = turn.bot().cloned();
        // A failed read says nothing about the calling bot, so it refuses the creation.
        if let (Act::Make { .. }, Some(maker)) = (&act, &bot) {
            scan(&was, maker)?;
        }
        let dropped = Self::drop_read_keys(&was, &thing, None, [&mut sets], &mut Vec::new())?;
        self.refuses_a_key_of_ours(&thing, &was, &sets, &[])?;
        // A key the caller copied from a read is no setting, so each is judged without it.
        let reviewed = reviewed && sets.is_empty();
        if sets.is_empty() && matches!(act, Act::Make { app: Some(_), .. }) {
            return Err(Refused::Said(crate::caller::handle_declined(
                "add_entity",
                AN_APP_SETS_A_KEY,
            )));
        }
        // Judged before the name screen: a claim that can never land is refused,
        // not answered with look-alike names.
        if matches!(act, Act::Make { .. }) {
            jojobot_domain::memory::validate_fields(&sets)?;
        }
        let before = scan(&was, &thing)?;
        let (mut placed, mut app) = (false, None);
        let making = matches!(act, Act::Make { .. });
        let (entity, relabels) = match act {
            Act::Make {
                mut new,
                under_its_maker,
                near,
                app: stamp,
            } => {
                app = stamp;
                if let Some(maker) = bot.as_ref().filter(|_| under_its_maker)
                    && has_a_default_parent(&was, &new.id, maker)
                {
                    (placed, new.parent) = (true, Some(maker.clone()));
                }
                let made = match near {
                    Some(near) => turn.make(&new).or_else(|refused| {
                        if !names(&refused, &near) {
                            return Err(refused);
                        }
                        let why = format!(
                            "The scenario declares {} and {near} to be distinct things.",
                            new.id
                        );
                        let made = turn.insist(&new, &why);
                        reason = Some(why);
                        made
                    }),
                    None => turn.make(&new),
                };
                let words = |refused| not_made(&was, refused, &new.id, slot);
                (made.map_err(words)?, false)
            }
            Act::Edit(_, patch) => {
                let relabels = patch.edits_a_label();
                let edited = match relabels || (sets.is_empty() && !reviewed) {
                    true => turn.relabel(&thing, &patch),
                    false => turn.thing(&thing),
                };
                let words = |refused| match refused {
                    MemoryError::Blocked {
                        attempted,
                        candidates,
                    } => {
                        let near = told_apart(&was, candidates);
                        Refused::Blocked(blocked_result(
                            &attempted,
                            &near,
                            Blocked::Relabelling(slot),
                        ))
                    }
                    refused => refused.into(),
                };
                (edited.map_err(words)?, relabels)
            }
        };
        if let Some(reason) = reason {
            let held = Reads::fields_from(&was, &thing).unwrap_or_default();
            let said = [
                held.get(guard::TOLD_APART_BY),
                sets.get(guard::TOLD_APART_BY),
            ];
            let said = said
                .into_iter()
                .flatten()
                .flat_map(|said| said.split(guard::TOLD_APART_JOINER));
            let said = said
                .chain([reason.as_str()])
                .fold(None, |held: Option<String>, part| {
                    Some(guard::add_told_apart_by(held.as_deref(), part))
                });
            sets.extend(said.map(|said| (guard::TOLD_APART_BY.to_string(), said)));
        }
        let stamp = bot.as_ref().and_then(|bot| self.review_stamp(bot));
        let stamp = stamp.filter(|_| making || relabels || reviewed || !sets.is_empty());
        let mut body = Map::new();
        let record = match stamp {
            Some(stamp) if reviewed => Some(mark_reviewed(turn, &entity.id, None, stamp, today)?),
            None if sets.is_empty() => None,
            stamp => {
                let claim = self.settings(&entity, &sets, stamp, app, making, today);
                let set = self.set(turn, claim, sets, making, today);
                Some(set.map_err(|refused| match refused {
                    MemoryError::Blocked {
                        attempted,
                        candidates,
                    } if making => Refused::Blocked(names_nothing(&thing, &attempted, &candidates)),
                    refused => refused.into(),
                })?)
            }
        };
        if making && thing.kind() == Some(EntityKind::BOT) {
            let told = crate::release_notes::shipped_ids();
            let ledger = crate::release_notes::ledger_record(&thing, &told, today);
            turn.note_on_the_made(ledger)?;
            body.insert("mailbox".into(), turn.open_box(&thing)?.as_str().into());
        }
        let fact = record
            .as_ref()
            .map(|record| turn.fact(record))
            .transpose()?;
        let over = |record: &&RecordId| turn.now.claim_history(record).len() > 1;
        let revised = fact.as_ref().zip(record.as_ref().filter(over));
        let revised = revised.map(|(fact, at)| tells_the_revision(turn, fact, at, &mut body));
        let mut changed = Changed::of_thing(before.as_ref(), scan(&turn.now, &entity.id)?.as_ref());
        if let Some(name) = body.get("mailbox").and_then(Value::as_str) {
            changed = changed.and(Changed::created_for(name, crate::changed::MAILBOX));
        }
        let left = Left {
            entity,
            fact,
            changed,
            dropped,
            body,
            revised,
            placed,
        };
        let landed = left.landed();
        Ok((left, landed))
    }
    /// **What the call sets, as one claim about the thing.** Its words say which keys were set,
    /// with the thing as a link, so they follow a rename.
    fn settings(
        &self,
        entity: &Entity,
        sets: &Fields,
        stamp: Option<(String, String)>,
        app: Option<jojobot_domain::app::AppStamp>,
        making: bool,
        today: jiff::civil::Date,
    ) -> NewFact {
        let keys: Vec<&str> = sets.keys().map(String::as_str).collect();
        let words = match making {
            true => entity.name.trim().to_string(),
            false if keys.is_empty() => format!("Reviewed @{}.", entity.id.as_str()),
            false => format!("Set {} on @{}.", keys.join(", "), entity.id.as_str()),
        };
        let mut fields = review::settings_fields(sets.clone());
        let derived = stamp.iter().map(|(key, _)| key.clone()).collect();
        fields.extend(stamp);
        NewFact {
            fields,
            derived,
            sets: sets.keys().cloned().collect(),
            verb_labels: [review::SETTINGS_RECORD.to_string()].into(),
            app_stamp: app,
            ..NewFact::about(entity.id.clone(), words, today)
        }
    }

    /// Write `claim`, or lay `sets` over the bot's own claim that says the same (rule 396).
    fn set(
        &self,
        turn: &mut Turn<'_>,
        claim: NewFact,
        sets: Fields,
        making: bool,
        today: jiff::civil::Date,
    ) -> Result<RecordId, MemoryError> {
        let thing = claim.subject.clone();
        let own = match making || !claim.derived.is_empty() {
            true => None,
            false => own_settings(turn, &claim, &sets)?,
        };
        let named: Vec<String> = sets.keys().cloned().collect();
        let before = Reads::fields_from(&turn.now, &thing)?;
        let record = self.with_its_day(turn, &thing, &named, &before, today, |turn, moved| {
            let due = moved.map(|(day, _)| (attention::DUE_ON.to_string(), day.to_string()));
            let derived = due.iter().map(|(key, _)| key.clone());
            if let Some(own) = &own {
                return turn.edit(
                    own,
                    FactPatch {
                        sets: sets.keys().cloned().collect(),
                        derived: derived.collect(),
                        fields: sets.clone().into_iter().chain(due).collect(),
                        ..Default::default()
                    },
                );
            }
            let mut claim = claim.clone();
            claim.derived.extend(derived);
            claim.fields.extend(due);
            if making {
                turn.first_of_the_made(claim)
            } else {
                turn.capture(claim)
            }
        })?;
        let status = sets.get(kinds::STATUS);
        self.points_the_bot(turn, &thing, status, today);
        Ok(record)
    }

    /// **Every thing a comma list names is marked reviewed**, in the order sent, as one save.
    async fn review_many(
        &self,
        mut args: UpdateEntityArgs,
        today: jiff::civil::Date,
        call: &Writing<'_>,
    ) -> Result<Answer, Halt> {
        let listed = EntityId(args.handle.clone());
        let refuse = |why: String| {
            let why = format!("Nothing was written. {why}");
            Halt::from(blocked_body("MarkReviewedInBulk", &listed, &[], why))
        };
        let stamp = self
            .review_stamp(&call.caller.bot)
            .filter(|_| args.reviewed == Some(true));
        let Some(stamp) = stamp else {
            return Err(refuse(
                "A list of handles marks things reviewed, and only the bot `defrag` sends it, \
                 with `reviewed: true`. Send one handle for any other edit."
                    .into(),
            ));
        };
        let insists = args.override_token.is_some() || args.override_reason.is_some();
        if insists || args.sets.is_some() || !Asked::edited(&mut args, today).reviewed {
            return Err(refuse(
                "A list of handles takes `reviewed` and nothing else, because every other edit \
                 is made to one thing. Send the other edit with one handle."
                    .into(),
            ));
        }
        // Each name counts as it was sent, and each is answered as it was sent.
        let mut handles: Vec<String> = Vec::new();
        for item in listed.as_str().split(',').map(str::trim) {
            if item.is_empty() {
                return Err(refuse(
                    "The list holds an empty item. Send the handles joined by commas, with \
                     nothing between two commas."
                        .into(),
                ));
            }
            if !handles.iter().any(|held| held == item) {
                handles.push(item.to_string());
            }
        }
        if handles.len() > super::capture::BATCH_CAP {
            return Err(refuse(format!(
                "The list names {} things, and one call marks at most {}. Send the rest in \
                 another call.",
                handles.len(),
                super::capture::BATCH_CAP
            )));
        }
        // **The former writer marked a list one part at a time.** The same call marks the rest.
        let unmarked: Vec<EntityId> = handles
            .iter()
            .enumerate()
            .filter(|(at, _)| jojobot_domain::request::skip(&format!("mark-{at}")).is_none())
            .map(|(_, handle)| EntityId::person(handle))
            .collect();
        let already = handles.len() - unmarked.len();
        let decide = move |turn: &mut Turn<'_>| {
            let mut changed = Changed::default();
            for handle in &unmarked {
                if let Some(refused) = jojobot_domain::voucher::refuses_engine_only_write(handle) {
                    return Err(refused.into());
                }
                let thing = turn.thing(&member(&turn.now, handle)?)?.id;
                let before = scan(&turn.now, &thing)?;
                mark_reviewed(turn, &thing, None, stamp.clone(), today)?;
                let after = scan(&turn.now, &thing)?;
                changed = changed.and(Changed::of_thing(before.as_ref(), after.as_ref()));
            }
            let marked: Vec<&str> = unmarked.iter().map(EntityId::as_str).collect();
            let landed = json!({ "reviewed": marked }).to_string();
            Ok((changed, landed))
        };
        let done = match already {
            0 => self.in_a_turn(call, decide).await,
            _ => {
                let actor = Actor::Bot(call.caller.bot.clone());
                let run = Some(call.caller.sid.as_str().to_string());
                self.in_a_turn_by(actor, run, call.reads.clone(), decide)
                    .await
            }
        };
        let changed = done.map_err(|refused| refused.halt(call.verb, &TokenSlot::default()))?;
        jojobot_domain::request::finished();
        call.beat(EntityId::person(&handles[0]).as_str()).await;
        let count = handles.len();
        let mut body = json!({ "reviewed": { "count": count, "handles": handles } });
        if already > 0 {
            body["finished_a_cut_list"] =
                json!({ "already_marked": already, "marked_now": count - already });
        }
        let mut layers = changed.layers();
        layers.extend(crate::answer::postcondition_layers(format!(
            "{count} things are marked reviewed, each with its own review mark."
        )));
        Ok(call.receipt(body, layers))
    }

    /// **The receipt of a thing made or edited**: what moved, and what jojobot stored that the
    /// caller did not send.
    async fn receipt_of_a_thing(
        &self,
        left: Left,
        mut layers: Vec<Layer>,
        call: &Writing<'_>,
        sent: &Map<String, Value>,
    ) -> Answer {
        let Left {
            entity,
            fact,
            changed,
            dropped,
            body,
            revised,
            placed,
        } = left;
        let parent = entity.parent.as_ref().map_or("", |parent| parent.as_str());
        let stored = [
            ("name", json!(entity.name)),
            ("aliases", json!(entity.aliases)),
            ("source", json!(entity.source)),
            ("crm", json!(entity.crm)),
            ("parent", json!(parent)),
        ];
        let stored = stored
            .into_iter()
            .filter(|(key, stored)| match sent.get(*key) {
                Some(sent) => sent != stored,
                None => placed && *key == "parent",
            });
        let mut derived: Map<_, _> = stored
            .map(|(key, stored)| (key.to_string(), stored))
            .collect();
        let named = sent.get("handle").filter(|_| call.verb == "update_entity");
        let named = named.and_then(Value::as_str);
        if named.is_some_and(|named| !named.eq_ignore_ascii_case(entity.id.as_str())) {
            derived.insert("handle".into(), entity.id.as_str().into());
        }
        derived.extend(fact.iter().flat_map(|fact| self.names_in(fact)));
        // A claim written over says again which values are the build's own defaults.
        if let Some(fact) = fact.as_ref().filter(|_| revised.is_some()) {
            let mut named = fact.fields.clone();
            named.retain(|key, _| sent.get("sets").is_some_and(|sets| sets.get(key).is_some()));
            let echoed = self.reads.echoed_defaults(&fact.subject, &named);
            layers.extend(crate::answer::echoes_defaults_layers(&echoed));
        }
        let address = fact.as_ref().map(|fact| fact.address().to_string());
        let changed = changed.receipt();
        let mut body = opens(&entity.id, address, &changed, derived, body, &dropped, sent);
        layers.extend(revised);
        layers.extend(changes_left_out(&changed, &mut body));
        layers.extend(self.view_narrows_nothing_layers(&entity.id).await);
        if let Some(fact) = &fact {
            layers.push(crate::answer::receipt_note(
                "how_to_read",
                HOW_TO_READ.into(),
            ));
            layers.extend(self.status_word_layers(fact, &call.reads).await);
            self.add_depends_on_read(fact, &call.caller, &mut body, &mut layers)
                .await;
        }
        call.reads.note(&mut body);
        layers.extend(explained());
        super::receipt::composed_receipt(body, layers)
    }

    /// The lessons a new thing can bring, each once for a session.
    async fn taught_of_a_new_thing(
        &self,
        left: &Left,
        insisted: bool,
        call: &Writing<'_>,
    ) -> Vec<Layer> {
        let (kind, caller) = (left.entity.id.kind(), &call.caller);
        let needs = left.fact.iter().any(|fact| {
            fact.sets.contains(DEPENDS_ON)
                && fact
                    .fields
                    .get(DEPENDS_ON)
                    .is_some_and(|held| !held.trim().is_empty())
        });
        let mut layers = self.needs_join_layers(&left.entity.id, needs).await;
        let lessons = [
            (
                kind == Some(EntityKind::RHYTHM),
                RHYTHM_HISTORY_DOMAIN,
                RHYTHM_HISTORY_TEACHING,
            ),
            (insisted, DUPLICATE_REPAIR_DOMAIN, DUPLICATE_REPAIR_TEACHING),
        ];
        for (_, domain, text) in lessons.into_iter().filter(|(owed, ..)| *owed) {
            let layer = crate::answer::teaching_layer(domain, Tier::Medium, "recall", text);
            layers.push(layer.taught_once(domain).outside_the_budget());
        }
        let mut layers = self.teaching_candidates(Some(caller), layers).await;
        if is_project_work(kind) {
            layers.extend(self.offered_skill_layers(Skill::ProjectWrite, caller).await);
        }
        layers
    }

    /// **A thing made beside one this session was shown is asked about it, once.** A word counts
    /// only when few other things of the kind carry it.
    fn beside_what_was_shown(&self, made: &Entity, call: &Writing<'_>) -> Option<Layer> {
        let kind = made.id.kind()?;
        let held = self.reads.list_entities(Some(kind));
        let others = held.inspect_err(|error| {
            call.reads.left(
                super::reads_left::NEAR_NAME_QUESTION,
                "list_entities",
                error,
            );
        });
        let others: Vec<_> = others
            .ok()?
            .into_iter()
            .filter(|held| held.id != made.id)
            .collect();
        let rarity = jojobot_domain::memory::words::Rarity::of(&others);
        let created = crate::seen::Creation {
            handle: made.id.as_str(),
            kind: kind.as_token(),
            name: &made.name,
            aliases: &made.aliases,
            parent: made.parent.as_ref().map(|parent| parent.as_str()),
        };
        let rare = |word: &str| rarity.is_rare(kind.as_token(), word);
        let noticed = self
            .registry
            .consult_creation(call.caller.sid.as_str(), &created, &rare)?;
        let question = noticed.question(made.id.as_str());
        Some(Layer::core("creation_note", question.into()).in_slot("teaching"))
    }

    /// **The bots a new one takes past what a start can carry.** It stays: a colleague is no
    /// mistake.
    async fn pushes_over(
        &self,
        before: Vec<(EntityId, usize)>,
        call: &Writing<'_>,
    ) -> Map<String, Value> {
        let budget = jojobot_domain::text::BOOT_ANSWER.budget;
        let fitted: std::collections::BTreeSet<_> = before
            .into_iter()
            .filter(|(_, was)| *was <= budget)
            .map(|(bot, _)| bot)
            .collect();
        let now = self.boot_floors_of_bots(&call.reads).await.into_iter();
        let over = now.filter(|(bot, now)| *now > budget && fitted.contains(bot));
        let over: Vec<_> = over
            .map(|(bot, now)| json!({"bot": bot.as_str(), "floor": now, "over": now - budget}))
            .collect();
        let mut body = Map::new();
        if !over.is_empty() {
            body.insert("pushes_over".into(), over.into());
            body.insert("pushes_over_note".into(), PUSHES_OVER.into());
        }
        body
    }
}

/// Neither verb takes the override of unmet needs, so the refusal names the verbs that do.
fn halted(refused: Refused, verb: &'static str, slot: &TokenSlot) -> Halt {
    match refused {
        Refused::By(needs @ MemoryError::UnmetNeeds { .. }) => Halt::declined(verb, needs),
        refused => refused.halt(verb, slot),
    }
}

const PUSHES_OVER: &str = "this bot is created and stays. Each bot named carries more than a boot \
    may now, so its next write that grows its charter, a starred rule or its seats is refused \
    until its text is cut. Nothing was trimmed.";

const AN_APP_SETS_A_KEY: &str = "A creation by an app sets at least one key, because the app's mark is \
    written with the first claim. Send `sets` with a key the grant allows.";

/// **The thing an edit is about**: a number names the member that holds it, and every other name
/// is kept as sent, so a former handle is refused.
fn member(state: &State, handle: &EntityId) -> Result<EntityId, MemoryError> {
    if jojobot_domain::memory::numbered::numbered_handle(handle).is_none() {
        return Ok(handle.clone());
    }
    let held = state
        .resolved_entity(handle)
        .ok_or_else(|| state.unknown_entity(handle))?;
    Ok(held.id)
}

/// **A bot is the home of what it makes.** The parent of a loop and of a promise says whose job
/// they are, so nothing chooses it for the caller; and the assistant, which holds the operator's
/// life, makes things at the root.
pub(super) fn has_a_default_parent(state: &State, made: &EntityId, maker: &EntityId) -> bool {
    !matches!(made.kind(), Some(EntityKind::RHYTHM | EntityKind::PROMISE))
        && maker.as_str() != jojobot_domain::memory::ASSISTANT
        && state.resolved_entity(maker).is_some()
}

/// Whether a refusal offers `near` as what the caller may have meant.
fn names(refused: &MemoryError, near: &EntityId) -> bool {
    matches!(refused, MemoryError::Blocked { candidates, .. }
        if candidates.iter().any(|candidate| candidate.handle == *near))
}

/// Why a thing was not made: what it resembles, or the parent it named.
fn not_made(state: &State, refused: MemoryError, making: &EntityId, slot: TokenSlot) -> Refused {
    let MemoryError::Blocked {
        attempted,
        candidates,
    } = refused
    else {
        return refused.into();
    };
    let why = if candidates
        .iter()
        .any(|near| near.reason == guard::MatchReason::SelfParent)
    {
        format!(
            "Nothing was written. '{attempted}' names itself as its parent, and nothing is its \
             own parent. No override_token lifts this. Name the entity this one sits under, or \
             send root: true to create it as a root."
        )
    } else if attempted != *making {
        format!(
            "Nothing was written. '{attempted}' is the parent this call named, and it is not an \
             entity jojobot knows. No override_token lifts this: nothing is created as a side \
             effect of creating something else. Create '{attempted}' with its own add_entity \
             call first, then re-call this one — or send root: true instead of the parent to \
             create '{making}' as a root."
        )
    } else {
        let near = told_apart(state, candidates);
        return Refused::Blocked(blocked_result(&attempted, &near, Blocked::Creating(slot)));
    };
    Refused::Blocked(blocked_body("AddEntity", &attempted, &candidates, why))
}

/// A key of the first claim holds a handle nothing wears.
fn names_nothing(
    making: &EntityId,
    attempted: &EntityId,
    candidates: &[guard::EntityMatch],
) -> Answer {
    let why = format!(
        "Nothing was written. A field of the first claim names '{attempted}', and it is not an \
         entity jojobot knows. No override_token lifts this: nothing is created as a side effect \
         of creating something else. Create '{attempted}' with its own add_entity call first, \
         then re-call this one — or leave that field off. '{making}' was not created."
    );
    blocked_body("AddEntity", attempted, candidates, why)
}

/// **The bot's own claim that says what `claim` says**: the same words and the same keys, each
/// key's newest write, and no write of it by another. A key that sums is written anew each time.
fn own_settings(
    turn: &Turn<'_>,
    claim: &NewFact,
    sets: &Fields,
) -> Result<Option<FactAddress>, MemoryError> {
    let thing = &claim.subject;
    let backing = Reads::backing_from(&turn.now, thing)?;
    let mut holders = sets
        .keys()
        .map(|key| backing.get(key).map(|held| &held.fact));
    let Some(newest) = holders.next().flatten() else {
        return Ok(None);
    };
    let declared = turn.now.declared_types();
    let sums = |key: &String| types::fold_of(key, &declared) == types::Fold::Sum;
    let facts = Reads::recall_from(&turn.now, thing)?;
    let held = facts
        .iter()
        .find(|fact| fact.id == *newest && fact.status == FactStatus::Active);
    let same = held.is_some_and(|held| {
        held.provenance == Provenance::Inference
            && held.content == claim.content
            && held.sets == claim.sets
            && held
                .fields
                .keys()
                .filter(|key| *key != review::SETTINGS_RECORD)
                .eq(sets.keys())
    });
    if !same || holders.any(|holder| holder != Some(newest)) || sets.keys().any(sums) {
        return Ok(None);
    }
    let address = FactAddress::new(thing.clone(), newest.clone());
    let writes = Reads::claim_history_from(&turn.now, &address)?;
    let runs: Option<Vec<_>> = writes
        .into_iter()
        .map(|write| write.session.map(jojobot_domain::log::RunId))
        .collect();
    let Some(runs) = runs else {
        return Ok(None);
    };
    let writers = jojobot_domain::log::claims::job::run_bots(&turn.before, runs.clone())?;
    let own = runs.iter().all(|run| writers.get(run) == turn.bot());
    Ok(own.then_some(address))
}
