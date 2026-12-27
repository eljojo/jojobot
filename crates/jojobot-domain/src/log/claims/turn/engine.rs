//! **The records jojobot keeps for itself**, in the turn a call decides: a role and the lease on
//! it, the vouchers a run holds, and the codes the operator gives.

use super::*;
use crate::log::sessions::{Prepared, State as Runs, summary_named};
use crate::memory::filter::Test;
use crate::memory::{EntityKind, FieldBacking, NewEntity};
use crate::session::role_keys::role_claim_content;
use crate::session::role_write::RoleWrite;
use crate::session::{
    self, LeaseClaim, ROLE_CLAIMED_AT, ROLE_HOLDER, SessionError, SessionState, role_state,
};
use crate::voucher::{self, VoucherState};

/// What a claim of a role came to.
#[derive(Debug)]
pub enum Claim {
    /// The run holds it, and the run that held it before, where one did.
    Taken(Option<Displaced>),
    /// Another run's lease is good until then.
    Held {
        holder: String,
        until: Timestamp,
    },
    /// The role is another bot's.
    Owned(EntityId),
    /// Its object is archived, and these may bring it back.
    Archived(Vec<EntityId>),
    Failed(Refused),
}

/// The run that lost a role, and how it stood.
#[derive(Debug)]
pub struct Displaced {
    pub run: String,
    pub was: SessionState,
}

/// How many handles a new record may draw before the write gives up.
const DRAWS: usize = 8;
const SLUG_LEN: usize = 8;

impl Turn<'_> {
    /// `payload` as this change says it.
    pub(super) fn said<P>(&self, payload: P) -> Event<P> {
        Event {
            run: self.run.clone(),
            written_at: Some(self.at),
            ..Event::new("", 0, Some(self.by.clone()), payload)
        }
    }

    /// **Ask a rule of the runs, and make what it admits part of this change.**
    pub fn to_runs<T>(
        &mut self,
        rule: impl FnOnce(&Runs) -> Result<Prepared<T>, SessionError>,
    ) -> Result<T, SessionError> {
        let Prepared { events, answer } = rule(&self.runs)?;
        for event in events {
            self.runs
                .apply(&event)
                .map_err(|error| SessionError::Store(error.to_string()))?;
            self.change.beside.push(Member::Sessions(self.said(event)));
        }
        Ok(answer)
    }

    /// Note that a bot's charter was rewritten by another bot, so that its open runs are told.
    pub(in crate::log::claims) fn tell_of_a_charter(
        &mut self,
        written: &EntityId,
    ) -> Result<(), MemoryError> {
        let object = |handle: &EntityId| self.now.resolve(handle.as_str()).cloned();
        let author = self.bot().and_then(object);
        let bot = object(written).filter(|_| written.kind() == Some(EntityKind::BOT));
        let (Some(bot), Some(author), at) = (bot, author, self.at) else {
            return Ok(());
        };
        let noted = self.to_runs(|runs| sessions::prepare_charter_change(runs, bot, author, at));
        noted.map_err(|error| MemoryError::Store(error.to_string()))
    }

    /// The things of a kind that hold `value` under `key`.
    pub(super) fn holding(
        &self,
        kind: EntityKind,
        key: &str,
        value: &str,
    ) -> Result<Vec<EntityId>, MemoryError> {
        Reads::keys_holding_from(&self.now, key, &Test::Equals(value.into()), Some(kind))
    }

    /// Where each key of a record jojobot keeps is written.
    fn kept(&self, thing: &EntityId) -> Result<BTreeMap<String, FieldBacking>, MemoryError> {
        Reads::backing_from(&self.now, thing)
    }

    /// **A record jojobot makes for itself**, under a name nothing has.
    pub fn keep(
        &mut self,
        kind: EntityKind,
        fields: Fields,
        words: String,
        today: Date,
    ) -> Result<EntityId, MemoryError> {
        for _ in 0..DRAWS {
            let slug = crate::handle::draw(SLUG_LEN);
            let id = EntityId::new(kind, &slug);
            let new = NewEntity::new(id.clone(), format!("{kind} {slug}"), "jojobot");
            match self.insist(&new, "an engine-written record is named for its holder") {
                Err(MemoryError::Blocked { attempted, .. }) if attempted == id => continue,
                made => made?,
            };
            let sets = fields.keys().cloned().collect();
            self.first(NewFact {
                sets,
                fields,
                ..NewFact::about(id.clone(), words, today)
            })?;
            return Ok(id);
        }
        Err(MemoryError::InvalidFact(format!(
            "no free handle could be drawn for a {kind}"
        )))
    }

    /// What a record jojobot keeps says now, where its `key` is written.
    pub fn rewrite(
        &mut self,
        thing: &EntityId,
        key: &str,
        said: impl IntoIterator<Item = (&'static str, String)>,
    ) -> Result<(), MemoryError> {
        let kept = self.kept(thing)?;
        let gone = || MemoryError::Store(format!("{thing} says nothing under {key}"));
        let address = FactAddress::new(thing.clone(), kept.get(key).ok_or_else(gone)?.fact.clone());
        let fields: Fields = said
            .into_iter()
            .map(|(key, said)| (key.into(), said))
            .collect();
        let sets = fields.keys().cloned().collect();
        self.edit(
            &address,
            FactPatch {
                fields,
                sets,
                ..FactPatch::default()
            },
        )
        .map(drop)
    }

    /// **Every voucher `run` holds is void**, because its key passes to another caller or opens it
    /// no more. Answers how many.
    pub fn void_vouchers(&mut self, run: &str) -> Result<usize, MemoryError> {
        let mut voided = 0;
        let live = [VoucherState::Held, VoucherState::Issued].map(VoucherState::as_token);
        for held in self.holding(EntityKind::VOUCHER, voucher::HOLDER, run)? {
            let state = Reads::fields_from(&self.now, &held)?.remove(voucher::STATE);
            if state.is_some_and(|state| live.contains(&state.as_str())) {
                let void = (voucher::STATE, VoucherState::Void.as_token().to_string());
                self.rewrite(&held, voucher::STATE, [void])?;
                voided += 1;
            }
        }
        Ok(voided)
    }

    /// **One write of a role's lease**, on the one record the role's object has. The first claim
    /// of a role makes both, under the bot that claims it.
    pub fn lease(
        &mut self,
        bot: &EntityId,
        object: &EntityId,
        write: RoleWrite<'_>,
        today: Date,
    ) -> Result<(), MemoryError> {
        let (role, words) = (object.slug(), role_claim_content(object.slug()));
        let kept = match self.kept(object) {
            Err(MemoryError::UnknownEntity { .. }) => {
                let parent = Some(bot.clone());
                let new = NewEntity {
                    parent,
                    ..NewEntity::new(object.clone(), role, "jojobot")
                };
                self.insist(&new, "a role object is named for the work it holds")?;
                BTreeMap::new()
            }
            kept => kept?,
        };
        let patch = write.patch(role);
        match kept.get(ROLE_CLAIMED_AT).or(kept.get(ROLE_HOLDER)) {
            Some(held) => self.edit(&FactAddress::new(object.clone(), held.fact.clone()), patch),
            None => self.capture(NewFact {
                derived: patch.derived,
                fields: patch.fields,
                ..NewFact::about(object.clone(), words, today)
            }),
        }
        .map(drop)
    }

    /// The roles `run` holds.
    pub fn roles_of(&self, run: &str) -> Result<Vec<EntityId>, MemoryError> {
        self.holding(EntityKind::ROLE, ROLE_HOLDER, run)
    }

    /// **`run` holds no role any more.** Answers the ones it held.
    pub fn release_roles(
        &mut self,
        bot: &EntityId,
        run: &str,
        today: Date,
    ) -> Result<Vec<EntityId>, MemoryError> {
        let held = self.roles_of(run)?;
        for object in &held {
            self.lease(bot, object, RoleWrite::Release { claimant: run }, today)?;
        }
        Ok(held)
    }

    /// **The role a start asks for.** The lease of another run of the bot passes on when that run
    /// is over, and on the operator's word when it is not: that run gives up every role it holds
    /// and is told who took it.
    pub(super) fn claim(
        &mut self,
        start: &Start,
        run: &RunId,
        role: &str,
    ) -> Result<Claim, Refused> {
        let object = EntityId::new(EntityKind::ROLE, role);
        memory::validate_subject_in(&self.now.kind_set(), &object)?;
        if let Some(owner) = self.owner_of(&start.bot, role)? {
            return Ok(Claim::Owned(owner));
        }
        let held = self.now.resolved_entity(&object);
        if let Some(archived) = held.as_ref().filter(|held| held.archived.is_some()) {
            let may = archived
                .parent
                .clone()
                .into_iter()
                .chain(chart_heads(&self.now)?);
            return Ok(Claim::Archived(may.collect()));
        }
        let fields = held
            .map(|_| Reads::fields_from(&self.now, &object))
            .transpose()?;
        let lease = role_state(fields.as_ref());
        let (holder, since) = (lease.holder.as_deref(), lease.claimed_at);
        let claimed = session::claim_role(&run.0, holder, since, self.at, session::LEASE_FRESHNESS);
        let displaced = match claimed {
            LeaseClaim::Taken => None,
            LeaseClaim::Refused { holder, until } => match self.displace(start, run, &holder)? {
                None => return Ok(Claim::Held { holder, until }),
                displaced => displaced,
            },
        };
        let runs_agent = self.agent_of(run);
        let write = RoleWrite::Claim {
            claimant: &run.0,
            now: self.at,
            agent: start.agent.as_deref(),
            runs_agent: runs_agent.as_deref(),
        };
        self.lease(&start.bot, &object, write, start.today)?;
        Ok(Claim::Taken(displaced))
    }

    /// None when `holder` keeps the role.
    fn displace(
        &mut self,
        start: &Start,
        by: &RunId,
        holder: &str,
    ) -> Result<Option<Displaced>, Refused> {
        let held = summary_named(&self.runs, holder)?;
        let owner = self.now.resolve(start.bot.as_str());
        let Some(held) = held.filter(|held| Some(&held.bot) == owner) else {
            return Ok(None);
        };
        let was = held.read_state(self.at, start.day);
        if was == SessionState::Active && start.word.is_none() {
            return Ok(None);
        }
        self.release_roles(&start.bot, holder, start.today)?;
        let by = match start.word {
            Some(_) => RunId(format!("op:{}", by.0)),
            None => by.clone(),
        };
        let at = self.at;
        match self.to_runs(|runs| sessions::prepare_close_displaced(runs, &held.run, by, at)) {
            // A run that is over already is told nothing.
            Ok(()) | Err(SessionError::Closed { .. }) => Ok(Some(Displaced {
                run: holder.to_string(),
                was,
            })),
            Err(refused) => Err(refused.into()),
        }
    }

    /// **The bot a role belongs to, when that is not `claimant`**: a bot that carries the role by
    /// name, or else the parent of its object.
    pub fn owner_of(
        &self,
        claimant: &EntityId,
        role: &str,
    ) -> Result<Option<EntityId>, MemoryError> {
        let mut carriers = self.holding(EntityKind::BOT, memory::CLAIMS_ROLE, role)?;
        carriers.retain(|bot| self.stands(bot));
        if carriers.contains(claimant) {
            return Ok(None);
        }
        let object = EntityId::new(EntityKind::ROLE, role);
        let parent = || {
            self.now
                .resolved_entity(&object)
                .filter(|held| held.archived.is_none())?
                .parent
        };
        Ok(carriers
            .into_iter()
            .min()
            .or_else(parent)
            .filter(|owner| owner != claimant))
    }

    fn stands(&self, thing: &EntityId) -> bool {
        self.now
            .resolved_entity(thing)
            .is_some_and(|held| held.archived.is_none())
    }
}

/// **The bots that head the chart**: each has somebody below it and nobody above.
pub fn chart_heads(state: &State) -> Result<Vec<EntityId>, MemoryError> {
    let standing = Reads::list_entities_from(state, None)?;
    let (mut managers, mut unmanaged) = (std::collections::BTreeSet::new(), Vec::new());
    for thing in standing
        .into_iter()
        .filter(|thing| thing.archived.is_none())
    {
        match Reads::fields_from(state, &thing.id)?.remove(memory::REPORTS_TO) {
            Some(manager) => drop(managers.insert(manager.trim().to_string())),
            None if thing.kind == EntityKind::BOT => unmanaged.push(thing.id),
            None => {}
        }
    }
    unmanaged.retain(|bot| managers.contains(bot.as_str()));
    unmanaged.sort();
    Ok(unmanaged)
}
