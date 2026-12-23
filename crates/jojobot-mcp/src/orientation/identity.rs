//! **Who this session is** — the bot's record, its charter, its rules, and the
//! live state of the box it owns. Plus the door's own refusal for a name that
//! is no bot.
//!
//! This is also the ONE place jojobot heals a missing box: a bot's box is part
//! of what a bot is, so its absence is damage rather than a setup step, and
//! boot is the only moment where repairing it needs no judgement.

use super::*;
use jojobot_domain::memory::seats::unfiled_rules;

/// The boot door's own refusal: the roster, and an offer.
///
/// This must not reuse the generic absence gate ("nothing resembles it, call
/// add_entity first"): its candidate list is near misses only, so a name that
/// resembles nothing would come back with an empty list — reading as a broken
/// server rather than "you are not one of these" — and its advice would send
/// a caller with no identity to a verb that needs a session it does not have.
///
/// So this says what a caller in that position actually needs: here is who
/// exists, boot as one of them, and create the identity you wanted from inside
/// that session. **The door itself mints nothing** — creation is an intentional
/// act, and it happens through the verb that is for it, from a session that can
/// answer for it.
pub(crate) fn booting_unknown(
    kinds: &jojobot_domain::memory::kinds::KindSet,
    attempted: &EntityId,
    candidates: &[EntityMatch],
    index: &[Entity],
    reads: &crate::memory::reads_left::ReadsLeft,
) -> Answer {
    // **By the `kind` column, not the handle's prefix.** They agree today only
    // because a handle's kind is parsed off its own prefix — the coincidence a
    // rename breaks, since a retype changes the column and a rename can change
    // the prefix independently of it. Every other place on this surface that
    // asks "is this a bot" already reads the column; this was the one that did
    // not.
    let all: Vec<&str> = index
        .iter()
        .filter(|e| e.kind == EntityKind::BOT)
        .map(|e| e.id.as_str())
        .collect();
    // **The same cap the boot's snapshot applies**, so the roster has one shape
    // wherever it appears. The caller named no bot that exists, so no handle is
    // kept for it.
    let (roster, left_out) = capped_roster(all, None);
    // **A process that lost the set of kinds reads no bot at all**, because the State
    // files things by kind: saying the server has none would be false, so it says why.
    let how_to_proceed: WayForward = if let Err(why) = kinds.standing(EntityKind::BOT.as_token()) {
        format!(
            "Nothing was written and no session was started. '{attempted}' cannot be looked up: {why}."
        )
    } else if roster.is_empty() {
        format!(
            "Nothing was written and no session was started. '{attempted}' is not a bot jojobot \
             knows, and there are no bots on this server at all yet. Call start_here with no bot \
             for the world and the snapshot, then add_entity with kind `bot` to create the first \
             identity — this door mints nothing."
        )
    } else {
        format!(
            "Nothing was written and no session was started. '{attempted}' is not a bot jojobot \
             knows. The identities that exist are: {}{}. Boot as one of these and create \
             '{attempted}' from inside that session — this door mints nothing.",
            roster.join(", "),
            match left_out {
                0 => String::new(),
                more => format!(" — and {more} more, which bots_left_out says how to list"),
            },
        )
    }
    .into();
    let mut body = serde_json::json!({
        // **The roster, not only the near misses.** `candidates` answers "did
        // you mean one of these"; it is empty whenever nothing resembles the
        // name, and that is exactly the caller who most needs to be told who
        // does exist.
        "bots": roster,
        "candidates": candidates.iter().map(candidate_json).collect::<Vec<_>>(),
    });
    if let Some(left_out) = bots_left_out(left_out) {
        body["bots_left_out"] = left_out;
    }

    reads.note(&mut body);
    crate::answer::refuse(
        "BootingUnknown",
        how_to_proceed,
        Some(serde_json::json!(attempted.as_str())),
        body,
    )
}

/// **The bots a roster names, and how many it leaves out.** At most
/// [`text::BOTS_LISTED`], in handle order. When `own` is a bot on the roster it
/// always has a place, even where its handle sorts past the cap: the rest then
/// give up their last place for it. A roster at or under the cap comes back
/// whole.
pub(crate) fn capped_roster<'a>(
    mut handles: Vec<&'a str>,
    own: Option<&str>,
) -> (Vec<&'a str>, usize) {
    handles.sort_unstable();
    let total = handles.len();
    if total <= text::BOTS_LISTED {
        return (handles, 0);
    }
    let kept_own = own.and_then(|own| handles.iter().position(|h| *h == own));
    let listed: Vec<&str> = match kept_own {
        Some(at) if at >= text::BOTS_LISTED => {
            let own = handles[at];
            let mut first: Vec<&str> = handles[..text::BOTS_LISTED - 1].to_vec();
            first.push(own);
            first
        }
        _ => handles[..text::BOTS_LISTED].to_vec(),
    };
    let left_out = total - listed.len();
    (listed, left_out)
}

/// **The bots a NAMED boot lists: the one that booted**, with its mail, and the
/// count of the rest. A colleague's mail counts and bodies are never shown, so the
/// booting bot's box is the only one a boot can say has mail waiting; listing the
/// others by name would be twenty rows that each say nothing a session can act
/// on. A caller that is choosing an identity takes [`capped_roster`] instead.
pub(crate) fn roster_of_one<'a>(handles: Vec<&'a str>, own: &str) -> (Vec<&'a str>, usize) {
    let total = handles.len();
    let listed: Vec<&str> = handles
        .into_iter()
        .filter(|handle| *handle == own)
        .collect();
    let left_out = total - listed.len();
    (listed, left_out)
}

/// **What a capped roster owes its reader**: the count of bots it left out and
/// the two calls that list every one. `None` when nothing was left out, so a
/// roster that is whole carries no note.
pub(crate) fn bots_left_out(count: usize) -> Option<serde_json::Value> {
    (count > 0).then(|| {
        serde_json::json!({
            "count": count,
            "how_to_list": "list_entities with kind bot lists every bot, or recall with \
                            view colleagues lists them with what each is for",
        })
    })
}

/// **The rules a boot carries: every marked one, and for a bot over its seats
/// the newest of them by age** ([`jojobot_domain::memory::seats::seated`]).
/// Served in the store's own order — the seats decide WHICH records ride
/// along; they do not reorder the ones that do. A boot and a write that
/// measures the boot's floor both read it here, so they cannot disagree about
/// which rules ride.
pub(crate) fn carried_rules(in_force: &[Fact], seats: usize) -> Vec<&Fact> {
    let keep: std::collections::HashSet<_> = jojobot_domain::memory::seats::seated(in_force, seats)
        .into_iter()
        .map(|rule| rule.address())
        .collect();
    in_force
        .iter()
        .filter(|rule| keep.contains(&rule.address()))
        .collect()
}

/// **The warning for rules in force that name no purpose**, or `None` when every
/// rule names one. The condition and the count are the domain's
/// ([`unfiled_rules`]); this words them for a booting bot.
pub(crate) fn off_the_tree(in_force: &[Fact]) -> Option<serde_json::Value> {
    let count = unfiled_rules(in_force);
    (count > 0).then(|| {
        serde_json::json!({
            "count": count,
            "warning": "Rules in force that name no `purpose`: a charter loads rules by the \
                        purposes it names, so these are never loaded by it.",
            "how_to_fix": format!(
                "List them with recall on this bot, facts true, status active: the \
                 unfiled ones carry no `purpose`. Give each a `purpose` with \
                 update_fact, fields {{purpose: the area it covers}}; start_here skill: \
                 organizing teaches purposes and the index rule that names them. A purpose \
                 is a few words, at most {} characters. A bot \
                 whose charter names no purposes to load needs its charter changed: \
                 ask whoever writes it.",
                super::floor::PURPOSE_FILING_MAX,
            ),
        })
    })
}

/// An overlong label cannot safely name an area by its first eighty characters.
pub(crate) const UNSEATED_NEEDS_LABEL: &str =
    "Set a short subject label; recall this address for the whole rule.";

/// **The map of the rules a boot does not carry whole**: every rule in force
/// that has no seat, one line each — its address and its whole `subject` or
/// words when short, else a note to read its address. Up to
/// [`text::UNSEATED_LISTED`] are listed; the rest are counted by their
/// `purpose` (`unfiled` for none) and the call that loads
/// them is named. `None` when every rule in force is seated, so a bot with
/// nothing to map carries nothing. A boot and a write that measures the boot's
/// floor both build it here, so they cannot disagree about its size.
///
/// A retired rule is never here: `in_force` is the rules that bind.
pub(crate) fn unseated_rules(
    bot: &EntityId,
    in_force: &[Fact],
    seats: usize,
) -> Option<serde_json::Value> {
    let seated: std::collections::HashSet<_> = carried_rules(in_force, seats)
        .into_iter()
        .map(|rule| rule.address())
        .collect();
    // Newest first, by the age the seats use, so the line a boot shows first
    // is the rule most recently written.
    let mut unseated: Vec<&Fact> = in_force
        .iter()
        .filter(|rule| !seated.contains(&rule.address()))
        .collect();
    unseated.sort_by(|a, b| jojobot_domain::memory::seats::by_age(b, a));
    if unseated.is_empty() {
        return None;
    }
    let (shown, rest) = unseated.split_at(unseated.len().min(text::UNSEATED_LISTED));
    let line_of = |rule: &Fact| {
        let subject = rule.fields.get("subject").map(|s| s.trim()).unwrap_or("");
        let words = match subject.is_empty() {
            true => &rule.content,
            false => subject,
        }
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
        if words.chars().count() <= text::UNSEATED_LINE.budget {
            words
        } else {
            UNSEATED_NEEDS_LABEL.into()
        }
    };
    let mut block = serde_json::json!({
        "listed": shown
            .iter()
            .map(|rule| serde_json::json!({"address": rule.address().to_string(), "line": line_of(rule)}))
            .collect::<Vec<_>>(),
    });
    let mut how = format!(
        "These rules are in force and have no seat, so they are not carried whole. Before \
         acting in an area a listed rule names, load it: recall with history_record set to its \
         address reads that one rule, and recall {bot} with facts: true and status: \"active\" \
         loads every active record, the rules among them, and says how many retired \
         records it left out.",
        bot = bot.as_str()
    );
    if !rest.is_empty() {
        // **Each group is named by its purpose cut to the length of a listed
        // line**, and two purposes that cut to the same name are one group.
        // Whatever a writer typed as a purpose can be any length, and a key the
        // size of a rule costs the boot what listing the rule would.
        let mut cut = false;
        let mut counted = std::collections::BTreeMap::<String, usize>::new();
        for rule in rest {
            let purpose = rule.fields.get("purpose").map(|p| p.trim()).unwrap_or("");
            let group = match purpose.is_empty() {
                true => "unfiled",
                false => purpose,
            };
            let name = text::UNSEATED_LINE.render(group);
            cut |= name != group;
            *counted.entry(name).or_default() += 1;
        }
        // **The largest groups are named and the rest are one figure.** Ties go
        // to the name that sorts first, so the same rules always give the same
        // boot.
        let mut groups: Vec<(String, usize)> = counted.into_iter().collect();
        groups.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let beyond = groups.split_off(groups.len().min(text::UNSEATED_GROUPS));
        let by_purpose: std::collections::BTreeMap<String, usize> = groups.into_iter().collect();
        block["left_out"] = serde_json::json!({
            "count": rest.len(),
            "by_purpose": by_purpose,
        });
        if !beyond.is_empty() {
            block["left_out"]["other_groups"] = serde_json::json!({
                "groups": beyond.len(),
                "rules": beyond.iter().map(|(_, n)| n).sum::<usize>(),
            });
        }
        how.push_str(
            " The rest are counted here and not listed: load a group with the same call and \
             fields: [{\"key\": \"purpose\", \"value\": the group, \"scope\": \"record\"}]. \
             Rules that name no purpose are the unfiled group, which only the whole load returns.",
        );
        if cut || !beyond.is_empty() {
            how.push_str(
                " A group whose name was cut, or that is counted under other_groups, is \
                 returned by the whole load as well.",
            );
        }
    }
    block["how_to_load"] = how.into();
    Some(block)
}

/// **What a boot is an answer to.** A wrap code, an answer to the offer and a
/// bare `resume` all send `resume`, and they are not the same call: only an
/// answer that presents the code its offer carried has an offering call behind
/// it that shipped the parts, so only that answer may leave them out.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answering {
    /// An ordinary boot, which makes the offer when there is one to make.
    Nothing,
    /// A wrap code, which reopens one wrapped run.
    WrapCode,
    /// A run's name or `new` with no live offer code behind it: the full boot,
    /// less the charter, which every `resume` leaves out.
    Resume,
    /// A run's name or `new` with the live code of an offer made at this
    /// moment: the one answer that carries only what is new.
    Offer(jiff::Timestamp),
}

impl Answering {
    /// Classified by the `resume` argument the door was sent and the moment of
    /// the offer whose live code came with it, if one did.
    pub(crate) fn of(resume: Option<&str>, offered_at: Option<jiff::Timestamp>) -> Self {
        match resume {
            None => Self::Nothing,
            Some(answer) if jojobot_domain::session::is_wrap_code(answer) => Self::WrapCode,
            Some(_) => match offered_at {
                Some(at) => Self::Offer(at),
                None => Self::Resume,
            },
        }
    }

    /// **Only the answer to a live offer leaves out the offer's own parts.**
    pub(crate) fn is_offer(self) -> bool {
        matches!(self, Self::Offer(_))
    }
}

/// A mandatory identity field, measured under its served key.
fn identity_layer(name: &'static str, body: serde_json::Value) -> crate::answer::compose::Layer {
    crate::answer::compose::Layer::new(
        name,
        crate::answer::compose::Kind::Core,
        crate::answer::compose::Tier::High,
        "start_here",
        body,
    )
}

/// A box block as the one core layer `owned_mailbox`.
fn box_layer(body: serde_json::Value) -> crate::answer::compose::Layer {
    identity_layer("owned_mailbox", body)
}

/// **What the identity a boot carries is built from.** See
/// [`Jojobot::identity_layers`].
pub(crate) struct IdentityParts<'a> {
    pub(crate) entity: &'a Entity,
    pub(crate) charter: Option<String>,
    pub(crate) charter_elided: bool,
    pub(crate) in_force: &'a [Fact],
    pub(crate) seat_count: usize,
    pub(crate) as_of: jiff::civil::Date,
    pub(crate) owned_mailbox: Vec<crate::answer::compose::Layer>,
}

/// **Whether reading a bot's box may repair it.** Only the boot repairs; a
/// write that measures the boot reads the same block and changes nothing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Repair {
    Yes,
    No,
}

/// Said beside the rules an answer to the offer carries.
const RULES_SINCE_THE_OFFER: &str = "These rules were written or rewritten after the offer was \
     made. The rules the offer carried, and the map of those at home, are left out of this \
     answer.";

impl Jojobot {
    /// Who this session is: the bot's record, the charter its prose carries,
    /// the rules its facts carry, and the live state of the box it owns.
    /// `Err(candidates)` is the guards' answer for a name that is no bot.
    ///
    /// **A caller answering with `resume` gets no charter.** It is the
    /// largest fixed block in the answer, and it crowds out the session record a
    /// resume exists to deliver. **Only the answer to the offer also gets no
    /// rules**, the carried ones and the map of those at home: the offering call
    /// shipped them, and the answer says that they are left out and which call
    /// returns them (see `orient`).
    ///
    /// **The reason is the size of the block, never a claim about the reader.**
    /// Nothing here knows whether this caller has the charter: `resume` is an
    /// ordinary argument, and a client that holds no connection can pass it on
    /// its first call, so an answer that told the caller it already held the
    /// text was asserting something the engine never checked. The note says
    /// what is absent and how to get it, which is true for every reader.
    /// One core layer for each key of the identity the boot carries.
    /// An unknown bot still answers with the nearest names.
    pub(crate) async fn identity_answer_layers(
        &self,
        index: &[Entity],
        bot: &EntityId,
        answering: Answering,
        as_of: jiff::civil::Date,
        repair: Repair,
    ) -> Result<Result<Vec<crate::answer::compose::Layer>, Vec<EntityMatch>>, McpError> {
        let Some(entity) = index.iter().find(|e| &e.id == bot) else {
            return Ok(Err(guard::screen(bot, &[], index)));
        };

        // **The charter is the doc's prose, read.** What the build supplies is
        // already in it, resolved underneath this verb, so there is nothing to
        // compose here and no second half to fetch.
        //
        // `null` means a bot with nothing to say: one nobody has written for
        // and the build supplies nothing for.
        let charter = match answering != Answering::Nothing {
            true => None,
            false => self
                .reads
                .scan_entity(bot)
                .await
                .map_err(memory_error)?
                .map(|doc| doc.prose)
                .filter(|prose| !prose.trim().is_empty()),
        };
        // **A boot serves the rules that are IN FORCE.** `recall` itself
        // stays unfiltered by status — going straight to a known address is
        // the direct door, and an archived rule read that way is correct,
        // reachable-by-digging behaviour. A boot is not that: nobody asked
        // for this bot's history, and a retired instruction served beside
        // the ones that bind reads as still governing when it does not.
        //
        // **A thought is never a rule, whatever it carries.** The floor is
        // outside the room: a rule is a standing constraint on the bot
        // itself, uncapped and never aged, while a thought is about a
        // situation, capped by `THOUGHT_CAPACITY` and subject to ageing.
        // The mark (`fields.starred == "true"`) buys a rule a seat here; it
        // does not turn a thought into one, so a claim drawing a
        // `connection` edge — the same shape the capacity gate already
        // reads as "this is a thought" — is excluded before the mark is
        // ever asked about.
        // **A role claim is never a rule, whatever it carries.** It is
        // operational lease state — who holds a role and when they last
        // renewed it — never an instruction about how the bot behaves, and
        // the two fields the claim path writes are exempted by their own
        // shape, the same way a thought's connection edge exempts it. Both
        // exemptions, and the active-only filter above them, are
        // [`jojobot_domain::memory::rules_in_force`] — shared with the write
        // that stars a rule, so the two cannot disagree about what counts.
        let in_force = jojobot_domain::memory::rules_in_force(
            &self.reads.recall(bot).await.map_err(memory_error)?,
        );
        // **A boot carries at most `CARRIED_RULES_CAP` of a bot's own
        // records — the backpack model.** Which ones is NOT computed: no
        // ranking, no score, no recency rule. A record carries the mark
        // (`fields.starred == "true"`) or it does not, and only a marked
        // one ever rides along; the cap is a ceiling on how many marked
        // seats one boot pays for, never a selector among them. Newest
        // first when more are marked than fit, the same tie-break every
        // other ranked list in this file uses — not a heuristic, just a
        // deterministic order to stop at.
        // **The seats are the bot's own**, read off the fields it folds to the
        // way every other per-bot ceiling is. A store that cannot answer
        // leaves the default, which is what a bot with no key has.
        // **A count that cannot be read is named**: the boot goes on at the default
        // and says so, since a boot that refused would leave the bot blind.
        let reads = crate::memory::reads_left::ReadsLeft::default();
        let seat_count = match self.reads.fields(bot).await {
            Ok(fields) => jojobot_domain::memory::rule_seats_of(&fields),
            Err(e) => {
                reads.left(crate::memory::reads_left::SEAT_COUNT, bot, &e);
                jojobot_domain::memory::rule_seats_of(&Default::default())
            }
        };
        let owned_mailbox = match repair {
            Repair::Yes => self.owned_mailbox(entity).await?,
            Repair::No => self.owned_mailbox_read(entity).await?,
        };
        let review_queue = if jojobot_domain::memory::review::is_defrag(bot) {
            self.review_queue_layers().await
        } else {
            Vec::new()
        };
        let mut layers = Self::identity_layers(
            IdentityParts {
                entity,
                charter,
                charter_elided: answering != Answering::Nothing,
                in_force: &in_force,
                seat_count,
                as_of,
                owned_mailbox,
            },
            review_queue,
        );
        layers.extend(reads.block_layers());
        // **The answer to the offer drops the rules the offering call shipped**,
        // the carried ones, their note and the map of those at home. They were
        // built above so the offering boot and this one cannot disagree about
        // what a rule is. `rules_elided` says less came back; the answer's
        // `left_out` names the parts and the call that returns them.
        //
        // **A rule written or rewritten after the offer was made stays**: the
        // offering call could not have shipped it.
        if let Answering::Offer(offered_at) = answering {
            let mut since = Vec::new();
            for rule in &in_force {
                let last_write = match self.reads.claim_history(&rule.address()).await {
                    Ok(chain) => chain.last().and_then(|write| write.written_at),
                    Err(_) => None,
                }
                .or(rule.inserted_at);
                if last_write.is_some_and(|at| at > offered_at) {
                    since.push(fact_json(rule, as_of, None));
                }
            }
            layers.retain(|layer| {
                !matches!(
                    layer.name,
                    "rules" | "rules_note" | "unseated_rules" | "rules_elided"
                )
            });
            if !since.is_empty() {
                layers.push(identity_layer("rules", since.into()));
                layers.push(identity_layer("rules_note", RULES_SINCE_THE_OFFER.into()));
            }
            layers.push(identity_layer("rules_elided", true.into()));
        }
        if answering != Answering::Nothing {
            layers.push(identity_layer(
                "note",
                "your charter is not in this answer. To read it, call start_here with your bot \
                 name and no `resume`."
                    .into(),
            ));
        }
        Ok(Ok(layers))
    }

    /// **The identity a boot carries, built once for the boot and for the write
    /// that measures it** (rule 498): the bot, its charter, the carried rules,
    /// the box block, what the rules left at home and, for defrag, its queue.
    /// The boot hands in the box block it may repair; a write hands in the same
    /// block read without repairing it.
    /// One core layer for each key the identity carries.
    pub(crate) fn identity_layers(
        parts: IdentityParts<'_>,
        review_queue: Vec<crate::answer::compose::Layer>,
    ) -> Vec<crate::answer::compose::Layer> {
        let IdentityParts {
            entity,
            charter,
            charter_elided,
            in_force,
            seat_count,
            as_of,
            owned_mailbox,
        } = parts;
        let bot = &entity.id;
        let total_in_force = in_force.len();
        let carried = carried_rules(in_force, seat_count);
        let carried_count = carried.len();
        // **Unranked here, deliberately.** Ranking this identity's own prose
        // against the essay's needs the essay's own size, and that lives in
        // `orient()` — the one place that assembles the whole boot answer.
        // See `orient::rank_boot_prose`, which cuts `charter` and each
        // rule's `details` in place on the body this call returns.
        let mut layers = vec![
            identity_layer("bot", entity_json(entity)),
            identity_layer("charter", serde_json::json!(charter)),
            // **Marked, because `null` here already means something else**: a
            // bot nobody has written a charter for. A reader left to tell
            // withheld from absent would report the absence.
            identity_layer("charter_elided", charter_elided.into()),
            identity_layer(
                "rules",
                carried
                    .iter()
                    .map(|rule| fact_json(rule, as_of, None))
                    .collect::<Vec<_>>()
                    .into(),
            ),
        ];
        if owned_mailbox.is_empty() {
            layers.push(box_layer(serde_json::Value::Null));
        } else {
            layers.extend(owned_mailbox);
        }
        // **Not truncate-then-hunt.** A retired rule (filtered above) is not
        // withheld information a session might want, and gets no marker —
        // that discipline is unchanged. A rule IN FORCE but left at home is
        // different: some of what was not carried may still bind this bot,
        // so the boot says so, names how many, and names the way to read
        // them — the one case where "eliding is never silent" applies here.
        // **Seats can be full with nothing elided at all** — exactly
        // `CARRIED_RULES` starred and nothing else in force — so this is
        // asked independently of the elision above rather than folded into
        // its condition. [`jojobot_domain::memory::carried_seats_status`] is
        // the same call a write that stars a rule makes, so the two say the
        // same thing about the same count.
        let seats = jojobot_domain::memory::carried_seats_status(in_force, seat_count);
        if carried_count < total_in_force {
            layers.push(identity_layer("rules_elided", true.into()));
            let starred = jojobot_domain::memory::seats::starred_by_age(in_force).len();
            let mut note = format!(
                "{carried_count} of {total_in_force} rules in force are carried here — the \
                     ones marked to carry. The rest are at home, not lost, and some of them may \
                     still bind this bot: recall {} with facts: true to read them all. To mark a \
                     rule so a future boot carries it, write it with fields: {{\"starred\": \
                     \"true\"}} — that is the only thing a boot checks. This bot has {seat_count} \
                     seats and {starred} rules are starred. A star into full seats is refused \
                     until a seated rule is unstarred. `unseated_rules` lists the first {listed} \
                     unseated and counts the rest.",
                bot.as_str(),
                listed = text::UNSEATED_LISTED
            );
            if let Some(seats) = &seats {
                note.push(' ');
                note.push_str(&seats.sentence);
            }
            layers.push(identity_layer("rules_note", note.into()));
        } else if let Some(seats) = &seats {
            layers.push(identity_layer("rules_note", seats.sentence.clone().into()));
        }

        // **A bot over its seats, as a store written before rule 591 holds,
        // says how many to unstar**: no new star lands until it fits again.
        let unstar = jojobot_domain::memory::seats::unstar_to_fit(in_force, seat_count);
        if unstar > 0 {
            layers.push(identity_layer("unstar_to_fit", unstar.into()));
        }
        if let Some(map) = unseated_rules(bot, in_force, seat_count) {
            layers.push(identity_layer("unseated_rules", map));
        }
        // **The key name puts the warning first.** The answer serves its keys in
        // alphabetical order, and a charter can be long, so a name that sorts
        // before `bot` is the only way the warning is read ahead of it.
        if let Some(warning) = off_the_tree(in_force) {
            layers.push(identity_layer("attention_rules_off_the_tree", warning));
        }
        // **Defrag's boot fronts its queue**: how many things wait for it and the
        // first of them, so its session starts on what changed since it last looked.
        if jojobot_domain::memory::review::is_defrag(bot) {
            layers.extend(review_queue);
        }
        layers
    }

    /// The live state of the box a bot owns — **and the one place jojobot heals
    /// one that is missing.**
    ///
    /// A box opens with its bot, so a bot whose box is absent is damage: an
    /// `add_entity` that wrote the identity and then failed to open the box, or
    /// a record predating the rule. The operator's ruling is that jojobot fixes
    /// it rather than filing it — *"the system should auto heal next time when
    /// it notices it's not there but it should. and notify the agent that the
    /// message/box wasn't created."*
    ///
    /// **This is not rule 18 being bent.** The intentional act already happened:
    /// somebody stood up the bot, and a bot's box is part of what a bot IS
    /// rather than a second thing they forgot to ask for. Healing completes an
    /// interrupted act; it mints nothing nobody asked for. The repair is only
    /// legitimate because it needs no judgement — the owner is in hand and the
    /// name is derived from it, so there is exactly one correct box.
    ///
    /// **Boot is the only place that heals**, and that is a deliberate limit.
    /// Counting a box and scoping a listing are pure reads of the board, and
    /// healing there would make every read a potential write. `post_message`
    /// names somebody *else's* box: writing another identity's infrastructure is
    /// not this caller's act, and the owner heals it the moment it boots — which
    /// is the next time anyone would drain it anyway. A message is not more
    /// delivered for a box existing that nobody has booted to read.
    pub(crate) async fn owned_mailbox(
        &self,
        entity: &Entity,
    ) -> Result<Vec<crate::answer::compose::Layer>, McpError> {
        Ok(vec![self.box_block(entity, Repair::Yes).await?])
    }

    /// **The box block as a write measures it**: what [`owned_mailbox`](Self::owned_mailbox)
    /// answers, read without repairing anything. A box the boot would open or
    /// repoint is not measured, because only that repair could say what it
    /// holds.
    pub(crate) async fn owned_mailbox_read(
        &self,
        entity: &Entity,
    ) -> Result<Vec<crate::answer::compose::Layer>, McpError> {
        Ok(vec![self.box_block(entity, Repair::No).await?])
    }

    /// The box block as one core layer under `owned_mailbox`, whole: every nested
    /// field, the repair notes, the unavailable answer and the null of a bot that
    /// owns no box.
    async fn box_block(
        &self,
        entity: &Entity,
        repair: Repair,
    ) -> Result<crate::answer::compose::Layer, McpError> {
        let bot = &entity.id;
        // The mailbox half degrades on its own, exactly as the snapshot's does.
        // Hard-erroring here made every box-owning identity unbootable over an
        // outage in the *other* world — while its charter and its rules, the
        // things a session most needs, were sitting right there in Memory.
        let boxes = match self.mailboxes.list_mailboxes().await {
            Ok(boxes) => boxes,
            Err(_) => {
                // Not `null`, which is the answer for a bot that owns no box:
                // jojobot does not know whether it owns one, and saying it does
                // not would be a guess a session would act on.
                // **What is unknowable is EXISTENCE, not the name.** A box is
                // named for the bot that owns it, by construction — `add_entity`
                // opens it that way and the heal repairs it that way — so a
                // caller left with "jojobot cannot say which box is yours" was
                // being told a mystery about the one half that is derivable
                // from what it already holds. What jojobot genuinely cannot say
                // is whether that box is there and what is in it, and the
                // difference matters to a caller deciding whether to wait or to
                // report damage.
                //
                // `name` stays null deliberately. Filling it in would be
                // asserting a box exists that jojobot cannot see, and the store
                // predates the name-is-the-handle rule — a box owned under some
                // other name is a thing history can hold. The note says what is
                // derivable; the field goes on saying only what is read.
                return Ok(box_layer(serde_json::json!({
                    "available": false,
                    "note": format!(
                        "the mailbox world is not reachable right now, so jojobot cannot say \
                         whether your box exists or what is waiting in it — its tools will say \
                         why. What is not in doubt is its NAME: a box is named for the bot that \
                         owns it, so yours is '{}'. Treat that as the name to expect, not as \
                         confirmation it is there.",
                        bot.slug()
                    ),
                })));
            }
        };

        // **A lookup by owner, not a claim read.** A box is created for
        // somebody, so ownership is stated once on the box itself — there is no
        // second field on the bot's record to keep in step with it.
        //
        // A box this bot owns is a box that exists — ownership is stated on
        // the box, so there is no separate "claimed but not yet created" state
        // to handle, and no `exists` field either.
        //
        // **Owning several boxes is damage, and it is reported rather than
        // resolved.** One box per bot is settled everywhere else on this
        // surface, and this is the field a boot points every session at: taking
        // the first match hands a session half its mail, counted, as the whole
        // of it — and hands it that beside a snapshot in the same payload
        // refusing to weigh the very same box. The heal does not run here
        // either. It is legitimate only because there is exactly one correct
        // box; with two on the board, which one is real is not derivable, so
        // nothing opens, merges or picks one.
        let mut owned: Vec<Mailbox> = boxes.into_iter().filter(|b| &b.owner == bot).collect();
        match owned.len() {
            1 => {
                let mut mailbox = owned.remove(0);
                // Mail owns the stable object, so a claims rename changes the owner
                // it reports before the follow-up changes the box's stored name.
                let unfinished = repair == Repair::Yes
                    && mailbox.name != MailboxName::named_for(bot)
                    && self
                        .reads
                        .former_handles()
                        .await
                        .map_err(memory_error)?
                        .iter()
                        .any(|former| {
                            Some(&former.badge) == entity.badge.as_ref()
                                && MailboxName::named_for(&former.former) == mailbox.name
                        });
                let mut repair_error = None;
                if unfinished {
                    match self.mailboxes.repoint_owner(bot, bot).await {
                        Ok(repointed) => mailbox = repointed.unwrap_or(mailbox),
                        // The existing box still reads. A failed name repair must
                        // not withhold the charter and rules needed to use it.
                        Err(err) => repair_error = Some(err),
                    }
                }
                let mut body = Self::owned_box(std::slice::from_ref(&mailbox)).body;
                if let Some(obj) = body.as_object_mut() {
                    if unfinished {
                        obj.insert("healed".into(), repair_error.is_none().into());
                    }
                    if let Some(err) = repair_error {
                        let note = if matches!(&err, mailbox::MailboxError::NameTaken { .. }) {
                            obj.insert(
                                "refusal_code".into(),
                                crate::mailboxes::mailbox_refusal_code(&err).into(),
                            );
                            if let Some(word) = crate::mailboxes::mailbox_fix_by(&err) {
                                obj.insert(
                                    crate::answer::FixBy::KEY.into(),
                                    word.as_token().into(),
                                );
                            }
                            err.to_string()
                        } else {
                            crate::boundary::store_failed(
                                "repairing the mailbox name",
                                &err.to_string(),
                            )
                        };
                        obj.insert("note".into(), note.into());
                    }
                }
                Ok(box_layer(body))
            }
            0 if repair == Repair::No => Ok(Self::owned_box(&[])),
            0 => match self.box_under_a_former_handle(entity).await? {
                Some(found) => Ok(found),
                // **A bot folded into another is no identity** (rule 466), so a
                // boot as its handle heals no box for it.
                None if entity.merged_into.is_some() => Ok(box_layer(serde_json::json!({
                    "available": true,
                    "name": serde_json::Value::Null,
                    "note": "this bot was folded into another bot and has no box; a boot does \
                             not open one for a folded bot",
                }))),
                None => Ok(self.heal_missing_box(bot).await),
            },
            _ => Ok(Self::owned_box(&owned)),
        }
    }

    pub(crate) fn owned_box(owned: &[Mailbox]) -> crate::answer::compose::Layer {
        let mut body = match owned {
            [] => return box_layer(serde_json::Value::Null),
            [mailbox] => {
                let mut body = mailbox_json(mailbox);
                let read = body["counts"]["read"].as_u64().unwrap_or(0);
                for layer in crate::mailboxes::wire::owed_read_layers(read) {
                    body[layer.name] = layer.body;
                }
                body
            }
            _ => {
                let mut body = several_boxes_json(owned.iter());
                // The board answered, so this is a ruling about what is on
                // it rather than an outage — and `name` is null because
                // naming one of the boxes is the same choice as counting
                // it. The damage text carries all of them.
                body["name"] = serde_json::Value::Null;
                body
            }
        };
        body["available"] = true.into();
        box_layer(body)
    }

    /// **Follow the bot's former handles before `owned_mailbox` decides its
    /// box is missing.**
    ///
    /// A rename's mailbox repoint (`rename_entity.rs`'s own
    /// `repoint_mailbox`) is a second write, after the entity move has
    /// already committed, and the two are not one transaction. A store
    /// error in the window between them, or anything else that keeps the
    /// second write from running, leaves the box standing under the OLD
    /// handle while this bot already answers to a new one. Read as
    /// "missing" by the caller above, that would heal a fresh, empty box —
    /// and the real mail, still sitting under the old handle, would go
    /// unmentioned from then on: the next boot finds the healed box, reads
    /// it as fine, and never looks under the name that moved.
    ///
    /// **Idempotent, and it repairs an instance that already happened, not
    /// only a future one.** A rename whose repoint landed cleanly finds
    /// nothing here — its box already answers to the current handle, so
    /// `owned_mailbox`'s fast path above already returned. This only fires
    /// when the mailbox world is genuinely behind the entity world, and
    /// running it twice against an already-repointed box finds no former
    /// handle owning one, exactly as if nothing had ever gone wrong.
    ///
    /// **Exactly one candidate, or none.** More than one former handle
    /// owning a box is a different, rarer shape of damage — which former
    /// owner is the right one to repoint is not derivable the way "the box
    /// under MY one former handle" is — and this declines to guess, leaving
    /// the caller to fall through to the ordinary heal.
    async fn box_under_a_former_handle(
        &self,
        entity: &Entity,
    ) -> Result<Option<crate::answer::compose::Layer>, McpError> {
        let Some(badge) = &entity.badge else {
            // No badge is a row from before the fill, or a build-supplied
            // record — either way, nothing it used to be called was ever
            // recorded.
            return Ok(None);
        };
        let Ok(boxes) = self.mailboxes.list_mailboxes().await else {
            // The board already answered "unreachable" to the caller above,
            // through its own degrade path — nothing new to say here.
            return Ok(None);
        };
        let former = self.reads.former_handles().await.map_err(memory_error)?;
        // **Deduplicated by handle, not one entry per former-handle row.**
        // A handle vacated and reclaimed writes the SAME former handle more
        // than once (0045's own doc: renaming A to B, back to A, then to B
        // again writes "A" twice) — a raw filter-map over those rows would
        // count one real candidate as two and read as ambiguous.
        let old_handles: std::collections::HashSet<&EntityId> = former
            .iter()
            .filter(|f| &f.badge == badge)
            .map(|f| &f.former)
            .collect();
        let candidates: Vec<&EntityId> = old_handles
            .into_iter()
            .filter(|old| boxes.iter().any(|b| &b.owner == *old))
            .collect();
        let [old] = candidates.as_slice() else {
            return Ok(None);
        };
        let Some(mailbox) = self
            .mailboxes
            .repoint_owner(old, &entity.id)
            .await
            .map_err(crate::mailboxes::mailbox_error)?
        else {
            // Listed a moment ago, gone by the repoint — another run of this
            // same bot already repaired it. Nothing left to do here.
            return Ok(None);
        };
        let mut body = mailbox_json(&mailbox);
        if let Some(obj) = body.as_object_mut() {
            obj.insert("available".into(), true.into());
            obj.insert("healed".into(), true.into());
            obj.insert(
                "note".into(),
                format!(
                    "YOUR BOX was found under a former handle ('{old}') and has been repointed \
                     to '{}'. A rename's own mailbox repoint should have done this at the time \
                     and did not; this boot finished it. Nothing posted to you was lost.",
                    entity.id,
                )
                .into(),
            );
        }
        let read = body["counts"]["read"].as_u64().unwrap_or(0);
        for layer in crate::mailboxes::wire::owed_read_layers(read) {
            body[layer.name] = layer.body;
        }
        Ok(Some(box_layer(body)))
    }

    /// Open the box this bot should have had, and **say that it was missing.**
    ///
    /// The notification is half the ruling, not a courtesy. A silent repair is
    /// the thing this codebase forbids everywhere else — eliding is never
    /// silent — and a session that cannot tell "your box is here" from "your box
    /// was gone and is here now" cannot report the damage to anybody who could
    /// ask why it happened.
    ///
    /// **One attempt, never a loop.** If the repair does not land, that is said
    /// too, and the boot still returns whole: the charter and the rules are in
    /// the other world entirely and are what a session most needs.
    pub(crate) async fn heal_missing_box(&self, bot: &EntityId) -> crate::answer::compose::Layer {
        /// The repair did not land and the box is genuinely not there. Damage,
        /// and it takes a person — so it says so, and says what still works.
        fn still_missing(name: &MailboxName, said: Option<&str>) -> crate::answer::compose::Layer {
            box_layer(serde_json::json!({
                "available": true,
                "name": serde_json::Value::Null,
                "healed": false,
                "note": format!(
                    "YOUR BOX '{name}' is missing and jojobot could not open it. You have an \
                     identity with no way to receive mail, and this is damage rather than a \
                     setup step: a box opens with its bot. Nothing you post is affected — \
                     post_message needs no box of your own. Tell the operator.{}",
                    // **The failure's own words do not ride into a boot.** This
                    // is the first thing a session reads, and the mailbox
                    // world's account of what went wrong names pages and
                    // tables — logged instead, see [`crate::boundary`].
                    said.map(|s| {
                        format!(" {}", crate::boundary::store_failed("opening it", s))
                    })
                    .unwrap_or_default()
                ),
            }))
        }

        let name = MailboxName(bot.slug().to_string());
        match self.mailboxes.create_mailbox(&name, bot, None).await {
            Ok(mailbox::Guarded::Written(opened)) => {
                let mut body = mailbox_json(&opened);
                if let Some(obj) = body.as_object_mut() {
                    obj.insert("available".into(), true.into());
                    obj.insert("healed".into(), true.into());
                    obj.insert(
                        "note".into(),
                        format!(
                            "YOUR BOX '{name}' was missing and jojobot has just opened it. A box \
                         opens with its bot, so its absence means that creation was \
                         interrupted — the identity existed with no way to receive mail. It \
                         is repaired and this boot is otherwise normal, but anything posted \
                         to you before now was refused as an unknown box and was never \
                         stored: tell the operator, since only they can say what was lost."
                        )
                        .into(),
                    );
                }
                box_layer(body)
            }
            // **Blocked on an exact name means somebody else just opened it.**
            // Two boots of one bot can both find no box and both come here; the
            // loser's create meets its own box and is refused, because an exact
            // name can never be forced. Reading that as "the repair failed"
            // told a session it had no way to receive mail about a box that was
            // working, and sent it to a person over nothing. The box is right
            // there — report it, with its counts, and say who opened it.
            Ok(mailbox::Guarded::Blocked { .. }) => match self.mailbox_named(&name).await {
                Some(mailbox) => {
                    let mut body = mailbox_json(&mailbox);
                    if let Some(obj) = body.as_object_mut() {
                        obj.insert("available".into(), true.into());
                        // Not `healed`, because this call did not open it — and
                        // not silent either, because the box WAS missing when
                        // this boot looked and a session that saw the gap is
                        // owed the end of the story.
                        obj.insert("healed".into(), false.into());
                        obj.insert(
                            "note".into(),
                            format!(
                                "YOUR BOX '{name}' was missing when this boot looked and is here \
                                 now: another run of this same bot opened it while this one was \
                                 starting. Nothing is wrong and there is nothing to report — \
                                 anything posted to you before it existed was refused as an \
                                 unknown box, and that window has closed."
                            )
                            .into(),
                        );
                    }
                    box_layer(body)
                }
                // Blocked, and still not there: a near miss on the name rather
                // than the box itself, which is a real failure and gets the
                // same answer every other one gets.
                None => still_missing(&name, None),
            },
            // **The world answered and the box still is not there**, which is a
            // different thing from the world being unreachable — so `available`
            // stays true and `name` is null rather than claiming a box.
            Err(err) => still_missing(&name, Some(&err.to_string())),
            _ => still_missing(&name, None),
        }
    }

    /// The box with this name, or `None` — including when jojobot cannot read
    /// the board at all, since for this caller "not there" and "cannot tell"
    /// lead to the same next move.
    async fn mailbox_named(&self, name: &MailboxName) -> Option<Mailbox> {
        self.mailboxes
            .list_mailboxes()
            .await
            .ok()?
            .into_iter()
            .find(|b| &b.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::*;
    use crate::mailboxes::testing::*;
    use crate::memory::testing::*;
    use crate::session::testing::*;

    /// **A role claim is never a rule, whatever it carries — the same
    /// exclusion the thought room already gets, on a different shape.** A
    /// baseline boot with no claim ever made is compared against one after
    /// three claiming boots and a fourth, claim-less one: the count a
    /// caller reads (`total_in_force`, served in `rules_note`) must be the
    /// same in both, or a bot's own operational lease state is bleeding
    /// into what a session reads as instructions governing it.
    #[tokio::test]
    async fn a_role_claim_never_counts_as_a_rule_in_force() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;

        let baseline = json_of(
            &jojobot
                .start_here(Parameters(OrientArgs {
                    agent: None,
                    request_id: None,
                    compacted: None,
                    claim: None,
                    timezone: None,
                    bot: Some("gamma".into()),
                    brief: Some(false),
                    skill: None,
                    section: None,
                    resume: None,
                    sid: None,
                    today: None,
                    ask_for_code: None,
                    challenge: None,
                    code: None,
                    offer_code: None,
                }))
                .await
                .expect("start_here ok"),
        );
        let baseline_carried = baseline["identity"]["rules"]
            .as_array()
            .expect("rules")
            .len();
        assert_eq!(
            baseline["identity"]["rules_elided"],
            serde_json::Value::Null,
            "a bot with no rules at all must not read as having any left at home: {baseline}"
        );

        for _ in 0..3 {
            jojobot
                .start_here(Parameters(OrientArgs {
                    agent: None,
                    request_id: None,
                    compacted: None,
                    claim: Some("dev-dispatch".into()),
                    timezone: None,
                    bot: Some("gamma".into()),
                    brief: Some(true),
                    skill: None,
                    section: None,
                    resume: None,
                    sid: None,
                    today: None,
                    ask_for_code: None,
                    challenge: None,
                    code: None,
                    offer_code: None,
                }))
                .await
                .expect("start_here ok");
        }

        let after = json_of(
            &jojobot
                .start_here(Parameters(OrientArgs {
                    agent: None,
                    request_id: None,
                    compacted: None,
                    claim: None,
                    timezone: None,
                    bot: Some("gamma".into()),
                    brief: Some(false),
                    skill: None,
                    section: None,
                    resume: None,
                    sid: None,
                    today: None,
                    ask_for_code: None,
                    challenge: None,
                    code: None,
                    offer_code: None,
                }))
                .await
                .expect("start_here ok"),
        );
        assert_eq!(
            after["identity"]["rules"].as_array().expect("rules").len(),
            baseline_carried,
            "three claiming boots changed how many rules are carried: {after}"
        );
        assert_eq!(
            after["identity"]["rules_elided"],
            serde_json::Value::Null,
            "three role claims read as rules left at home, so they were counted as rules in \
             force: {after}"
        );
    }

    /// The boot that loses a race to heal must not tell its agent the box is
    /// missing — it is right there, opened a moment ago by the other one. The
    /// window is real: `owned_mailbox` finds no box and calls this, and
    /// between those two moments another boot of the SAME bot can open it.
    /// The loser's `create_mailbox` then meets an exact-name collision, which
    /// `guard::decide_create_for` blocks whatever token it is handed and whoever
    /// the owner is — an exact name can never be forced. A non-`Written`
    /// answer must be checked for
    /// that collision before it is read as "the repair failed".
    ///
    /// Reproduced without a race, because the race is only how you arrive
    /// here: the state under test is "this call was going to open the box and
    /// the box now exists", and calling the heal against a box that is
    /// already there IS that state — deterministically, with no timing to
    /// get lucky with.
    #[tokio::test]
    async fn a_heal_that_lost_the_race_reports_the_box_rather_than_its_absence() {
        let jojobot = handler();
        // The other boot's work: the bot and its box are both already there.
        make_bot(&jojobot, "gamma").await;

        let healed = jojobot
            .heal_missing_box(&EntityId("bot:gamma".into()))
            .await
            .body;

        assert_eq!(healed["available"], true, "{healed}");
        assert_eq!(
            healed["name"], "gamma",
            "the box exists and must be named, not nulled: {healed}"
        );
        assert_eq!(
            healed["healed"], false,
            "this call did not open it — the other boot did: {healed}"
        );
        let note = healed["note"].as_str().expect("a note");
        assert!(
            !note.contains("no way to receive mail"),
            "the one thing that must never be said about a box that is working: {note}"
        );
        assert!(
            !note.contains("Tell the operator"),
            "…and nobody is sent to a person over a repair that succeeded: {note}"
        );
        // The counts come with it, exactly as they do on any other boot: this is
        // the box, not a placeholder standing in for one.
        assert_eq!(healed["counts"]["total"], 0, "{healed}");

        // And nothing was minted a second time.
        let boxes = jojobot.mailboxes.list_mailboxes().await.expect("list ok");
        assert_eq!(boxes.len(), 1, "{boxes:?}");
    }

    /// 🚨 **A run that says it is months later finds no session of its own
    /// still running.**
    ///
    /// A sitting acting out a year finishes in real minutes, so measured on the
    /// clock nothing an earlier sitting left is ever stale — and every sitting
    /// after the first meets a resume-or-new choice for a run that is months
    /// over, with no operator to answer it. **Two sittings of a paid year run
    /// spent their whole turn at that choice and recorded nothing.**
    ///
    /// ⚠️ **Both halves, and the second is what stops the sweep closing
    /// everything**: a run whose last beat is the stated YESTERDAY is still
    /// working, and the boot that meets it is handed the choice rather than a
    /// fresh handle. A sweep that closed that one would take a session away
    /// from somebody who went to bed.
    ///
    /// **Through the door**, because the domain's own case proves the rule and
    /// not that the day a caller states reaches it.
    #[tokio::test]
    async fn a_boot_months_later_reads_the_run_an_earlier_day_left_as_abandoned() {
        let jojobot = handler();
        // **A bot with no run of its own yet**, so every session here is one
        // this case made: the fixture's identity already carries one, and a
        // boot meeting it would be answering a choice about somebody else's.
        make_bot(&jojobot, "gamma").await;

        // January, and it leaves a beat carrying the day it says it is.
        let january = sid_of(&boot_on(&jojobot, "gamma", "2026-01-12").await)
            .expect("a first boot hands back a handle");
        journal_entry(&jojobot, &january, "set the year up").await;

        // June, the same identity. The January run is months past its last
        // beat in the frame this caller states.
        let june = boot_on(&jojobot, "gamma", "2026-06-01").await;
        assert!(
            sid_of(&june).is_some(),
            "the boot handed back no handle, so this sitting spends its turn on a choice: {june}"
        );

        // ⚠️ **The half that stops the sweep taking everything.** A run whose
        // newest beat is the stated yesterday is still working.
        let yesterday = sid_of(&boot_on(&jojobot, "gamma", "2026-06-10").await)
            .expect("a boot with nothing live hands back a handle");
        journal_entry(&jojobot, &yesterday, "working late").await;
        let tomorrow = boot_on(&jojobot, "gamma", "2026-06-11").await;
        assert!(
            sid_of(&tomorrow).is_none(),
            "the run from yesterday was not offered back, which is what resume is for: {tomorrow}"
        );
    }

    /// **A boot that read a run as abandoned stored nothing**: a later boot in the earlier day
    /// reads the same run as still working. A boot that wrote abandoned would answer both days
    /// the same way.
    #[tokio::test]
    async fn a_run_read_as_abandoned_by_a_later_day_is_working_in_the_earlier_one() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let january = sid_of(&boot_on(&jojobot, "gamma", "2026-01-12").await)
            .expect("a first boot hands back a handle");
        journal_entry(&jojobot, &january, "set the year up").await;

        let june = boot_on(&jojobot, "gamma", "2026-06-01").await;
        assert!(
            sid_of(&june).is_some(),
            "the quiet run was not offered: {june}"
        );
        let back = boot_on(&jojobot, "gamma", "2026-01-13").await;
        assert!(sid_of(&back).is_none(), "{back}");
        assert_eq!(
            back["session"]["choices"][0]["state"], "active",
            "the run reads quiet in January because a June boot read it so: {back}"
        );
    }

    /// 🚨 **A rule's staleness is read in the day the run states.**
    ///
    /// The boot is where a run states its day, and it was the one read that
    /// went on answering on the clock — so a session working through March was
    /// told its own operating rules had expired months ago, in the very call
    /// that accepted the day (rule 222).
    ///
    /// ⚠️ **Paired against the same rule and the same store**: a boot that
    /// states no day still reads staleness on the clock, and the rule that was
    /// good in March is past its day now.
    #[tokio::test]
    async fn a_rule_is_stale_in_the_day_the_run_states() {
        let jojobot = handler();
        make_bot(&jojobot, "otto").await;
        capture_ok(
            &jojobot,
            CaptureArgs {
                stale_after: Some("2026-04-01".into()),
                // A boot only carries a marked rule (rule 306) — this test
                // is about staleness, not about the cap.
                fields: Some(
                    [("starred".to_string(), "true".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..capture_args("bot:otto", "checks the board before starting")
            },
        )
        .await;

        let stale_in = async |today: Option<&str>| {
            let booted = json_of(
                &jojobot
                    .start_here(Parameters(OrientArgs {
                        agent: None,
                        request_id: None,
                        compacted: None,
                        claim: None,
                        bot: Some("otto".into()),
                        today: today.map(str::to_string),
                        resume: None,
                        brief: Some(true),
                        timezone: None,
                        skill: None,
                        section: None,
                        sid: None,
                        ask_for_code: None,
                        challenge: None,
                        code: None,
                        offer_code: None,
                    }))
                    .await
                    .expect("the boot call is ok"),
            );
            let rule = booted["identity"]["rules"]
                .as_array()
                .and_then(|rules| rules.first().cloned())
                .unwrap_or_else(|| panic!("the boot carries the bot's rules: {booted}"));
            assert_eq!(
                rule["stale_after"], "2026-04-01",
                "the wrong record was read: {rule}"
            );
            rule.get("stale").is_some()
        };

        assert!(
            !stale_in(Some("2026-03-15")).await,
            "a rule good until April read as expired to a run standing in March",
        );
        assert!(
            stale_in(None).await,
            "a run that stated no day is answered on the clock, where April is past",
        );
    }

    /// 🚨 **The floor is outside the room.** A boot carries the standing
    /// constraints on a bot's own conduct — rules, about the bot, uncapped,
    /// never aged — never a thought about a situation, capped and aged. The
    /// mark (`fields.starred == "true"`) buys a rule a seat; it does not
    /// turn a thought into one, whatever the mark says on it. Both halves in
    /// one case: a starred ORDINARY rule still rides, so this is not a
    /// blanket "marking does nothing" regression wearing the shape of the
    /// fix — only a starred THOUGHT is excluded.
    #[tokio::test]
    async fn a_starred_thought_never_rides_the_boot_but_a_starred_rule_does() {
        let jojobot = handler();
        make_bot(&jojobot, "otto").await;

        capture_ok(
            &jojobot,
            CaptureArgs {
                fields: Some(
                    [("starred".to_string(), "true".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..capture_args("bot:otto", "checks the board before starting")
            },
        )
        .await;

        capture_ok(
            &jojobot,
            CaptureArgs {
                shape: Some("connection".into()),
                object: Some("thing:battery".into()),
                fields: Some(
                    [("starred".to_string(), "true".to_string())]
                        .into_iter()
                        .collect(),
                ),
                ..capture_args("bot:otto", "the kettle needs descaling")
            },
        )
        .await;

        let booted = boot(&jojobot, "otto").await;
        let rules = booted["identity"]["rules"]
            .as_array()
            .expect("rules is always an array");
        assert!(
            rules
                .iter()
                .any(|r| r["content"] == "checks the board before starting"),
            "a starred ordinary rule must still ride the boot: {rules:?}"
        );
        assert!(
            !rules
                .iter()
                .any(|r| r["content"] == "the kettle needs descaling"),
            "a starred THOUGHT must not ride the boot — the floor is outside the room: \
             {rules:?}"
        );
    }

    /// **A boot that carries some of a bot's rules says how many seats the bot
    /// has and where the rules without one are listed.** A bot told only "2 of
    /// 7 are carried" cannot know how many it may mark, or what happens to a
    /// marked rule when the seats are full. The count is read against the seats
    /// the bot actually has, and the key the note names is read against the
    /// boot's own answer, so the note cannot name a list the boot does not
    /// carry.
    #[tokio::test]
    async fn a_boot_that_carries_some_rules_says_how_many_seats_there_are() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        for n in 0..7 {
            capture_ok(
                &jojobot,
                CaptureArgs {
                    fields: (n < 2).then(|| {
                        [("starred".to_string(), "true".to_string())]
                            .into_iter()
                            .collect()
                    }),
                    ..capture_args("bot:gamma", &format!("rule number {n} binds this bot"))
                },
            )
            .await;
        }

        let booted = boot(&jojobot, "gamma").await;
        let identity = &booted["identity"];
        let seats = jojobot_domain::memory::rule_seats_of(&Default::default()).to_string();
        assert!(
            !["2", "7"].contains(&seats.as_str()),
            "the case needs a seat count that no other number in the note can be: {seats}"
        );
        assert_eq!(
            identity["rules"].as_array().expect("rules").len(),
            2,
            "the case rests on two starred rules riding the boot: {identity}"
        );
        let note = identity["rules_note"]
            .as_str()
            .unwrap_or_else(|| panic!("a boot carrying some rules explains it: {identity}"));
        assert!(
            note.contains(&seats),
            "the note does not state how many seats the bot has ({seats}): {note}"
        );
        assert!(
            identity["unseated_rules"].is_object() && note.contains("unseated_rules"),
            "the note names the list of rules with no seat, and the boot carries it: {identity}"
        );
    }

    /// **The groups a boot counts the left-out rules under are bounded in number
    /// and in the length of each name, and what the cap leaves out is counted.**
    #[tokio::test]
    async fn a_boot_bounds_the_purpose_groups_it_counts_and_the_length_of_each_name() {
        let jojobot = handler();
        make_bot(&jojobot, "sigma").await;
        let enormous = "an enormously long purpose ".repeat(200);
        let mut purposes = vec![None; text::UNSEATED_LISTED];
        purposes.extend((0..3).map(|_| Some("habit".to_string())));
        purposes.push(Some(enormous));
        purposes.extend((0..30).map(|n| Some(format!("one-off purpose {n:02}"))));
        for (n, purpose) in purposes.iter().enumerate() {
            capture_ok(
                &jojobot,
                CaptureArgs {
                    fields: Some(
                        [("subject".to_string(), format!("rule {n}"))]
                            .into_iter()
                            .chain(
                                purpose
                                    .iter()
                                    .map(|purpose| ("purpose".to_string(), purpose.clone())),
                            )
                            .collect(),
                    ),
                    ..capture_args("bot:sigma", &format!("rule number {n} binds this bot"))
                },
            )
            .await;
        }

        let booted = boot(&jojobot, "sigma").await;
        let listed = booted["identity"]["unseated_rules"]["listed"]
            .as_array()
            .expect("the newest unseated rules are listed");
        assert_eq!(listed.first().unwrap()["line"], "rule 53", "{booted}");
        assert_eq!(listed.last().unwrap()["line"], "rule 34", "{booted}");
        let left_out = &booted["identity"]["unseated_rules"]["left_out"];
        assert_eq!(left_out["count"], 34, "{booted}");
        let by_purpose = left_out["by_purpose"]
            .as_object()
            .expect("grouped by purpose");
        assert!(by_purpose.len() <= text::UNSEATED_GROUPS, "{left_out}");
        assert!(
            by_purpose.keys().all(|name| name.chars().count() <= 80),
            "{left_out}"
        );
        assert_eq!(by_purpose["habit"], 3, "{left_out}");
        let shown: u64 = by_purpose.values().map(|n| n.as_u64().unwrap()).sum();
        let beyond = &left_out["other_groups"];
        assert_eq!(
            shown + beyond["rules"].as_u64().expect("the rest are counted"),
            34,
            "{left_out}"
        );
        assert!(beyond["groups"].as_u64().unwrap() > 0, "{left_out}");
    }

    /// **jojobot heals the box it notices is missing, and says so out loud.**
    ///
    /// The operator's ruling: *"the system should auto heal next time when it
    /// notices it's not there but it should. and notify the agent that the
    /// message/box wasn't created."* Two halves, and the second is the one that
    /// is easy to drop — a silent repair is the class this codebase forbids
    /// everywhere else, because a caller who has to infer "this was fixed" from
    /// the absence of a complaint will eventually infer wrong.
    #[tokio::test]
    async fn booting_a_bot_whose_box_is_missing_opens_it_and_says_so() {
        let jojobot = handler();
        broken_bot(&jojobot, "gamma").await;

        let owned = boot(&jojobot, "gamma").await["identity"]["owned_mailbox"].clone();
        assert_eq!(owned["name"], "gamma", "the box is there now: {owned}");
        assert_eq!(owned["available"], true);
        assert_eq!(
            owned["healed"], true,
            "…and the repair is on the record, not silent: {owned}"
        );
        let note = owned["note"].as_str().expect("a note");
        assert!(
            note.contains("was missing"),
            "the note says what was wrong, not just that something happened: {note}"
        );

        // It is a real box on the board, not a rendering.
        let boxes = jojobot.mailboxes.list_mailboxes().await.expect("list ok");
        assert_eq!(boxes.len(), 1, "{boxes:?}");
        assert_eq!(boxes[0].owner, EntityId("bot:gamma".into()));

        // …and the second boot is quiet, because there is nothing left to fix.
        let again = boot(&jojobot, "gamma").await["identity"]["owned_mailbox"].clone();
        assert!(
            again["healed"].is_null(),
            "a heal is news exactly once: {again}"
        );
    }

    /// **A bot folded into another is healed no box at boot**, and a bot that
    /// was never folded and lacks its box still is — the pair, so a boot that
    /// heals nothing cannot pass.
    #[tokio::test]
    async fn booting_heals_the_box_of_an_unfolded_bot_and_not_of_a_folded_one() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        broken_bot(&jojobot, "otto").await;
        broken_bot(&jojobot, "delta").await;
        let survivor = EntityId("bot:gamma".into());
        jojobot
            .writes
            .merge(
                &EntityId("bot:otto".into()),
                &survivor,
                None,
                jiff::civil::date(2026, 7, 1),
                &survivor,
                None,
            )
            .await
            .expect("merge ok");

        let delta = boot(&jojobot, "delta").await["identity"]["owned_mailbox"].clone();
        assert_eq!(delta["healed"], true, "an unfolded bot is healed: {delta}");

        boot(&jojobot, "otto").await;
        let boxes = jojobot.mailboxes.list_mailboxes().await.expect("list ok");
        assert!(
            boxes.iter().all(|b| b.name.as_str() != "otto"),
            "no box was opened for the folded bot: {boxes:?}"
        );
    }

    /// **The heal never conjures a box for a bot that does not exist.** An
    /// unknown name is answered with the roster, and nothing is written — the
    /// heal must not turn a typo'd boot into a new identity's infrastructure.
    #[tokio::test]
    async fn healing_opens_nothing_for_a_bot_that_does_not_exist() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;

        let body = boot(&jojobot, "gamm").await;
        assert_eq!(
            body["status"], "blocked",
            "an unknown bot is refused: {body}"
        );
        let names: Vec<String> = jojobot
            .mailboxes
            .list_mailboxes()
            .await
            .expect("list ok")
            .iter()
            .map(|b| b.name.as_str().to_string())
            .collect();
        assert_eq!(
            names,
            ["gamma"],
            "no box was conjured for a name nobody owns"
        );
    }

    /// **The heal never conjures a box for something that is not a bot.** A
    /// person is not an addressee, and the door that heals only ever holds a
    /// bot — this pins that rather than trusting it.
    #[tokio::test]
    async fn healing_opens_nothing_for_an_entity_that_is_not_a_bot() {
        let jojobot = handler();
        jojobot
            .add_entity(Parameters(add_args("person", "milhouse", "Milhouse")))
            .await
            .expect("add_entity call ok");

        // The one door refuses a non-bot handle outright, so the heal is never
        // reached with one…
        let err = jojobot
            .start_here(Parameters(OrientArgs {
                agent: None,
                request_id: None,
                compacted: None,
                claim: None,
                timezone: None,
                bot: Some("person:milhouse".into()),
                brief: None,
                skill: None,
                section: None,
                resume: None,
                sid: None,
                today: None,
                ask_for_code: None,
                challenge: None,
                code: None,
                offer_code: None,
            }))
            .await
            .expect_err("this door boots bots");
        assert_eq!(err.code, ErrorCode::INVALID_PARAMS);

        // …and nothing was opened on the way to finding that out.
        assert!(
            jojobot
                .mailboxes
                .list_mailboxes()
                .await
                .expect("list ok")
                .is_empty(),
            "a person is not an addressee and never gets a box"
        );
    }

    /// **A resume does not re-ship the charter.** The caller answering the
    /// resume-or-new offer read it on the call that made the offer, so sending
    /// it again spends a large, unchanging block of the answer on the one reader
    /// that demonstrably has it — while the parts a resume exists for are what
    /// the payload then has no room for.
    ///
    /// **And it is marked, because `charter: null` already means something
    /// else**: a bot nobody has written one for. A reader that cannot tell
    /// "withheld" from "there is none" would report the second.
    #[tokio::test]
    async fn a_resumed_boot_does_not_re_ship_the_charter() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        jojobot
            .set_charter(Parameters(SetCharterArgs {
                request_id: None,
                bot: "gamma".into(),
                prose: "Holds the plan.".into(),
                sid: Some(crate::harness::TEST_SID.into()),
            }))
            .await
            .expect("set_charter ok");
        seed_run(
            &jojobot,
            "gamma",
            fixture_sid(line!()).as_str(),
            "reading the hand-off",
            jiff::Timestamp::now() - jiff::SignedDuration::from_hours(3),
        )
        .await;
        rebuild_registry(&jojobot);

        // The boot that makes the offer carries the charter whole — the
        // positive the elision below depends on.
        let offering = boot(&jojobot, "gamma").await;
        assert_eq!(offering["identity"]["charter"], "Holds the plan.");
        assert_eq!(
            offering["identity"]["charter_elided"], false,
            "an unanswered boot ships it, and says it did: {offering}"
        );
        let offer = offering["session"]["choices"][0]["run"]
            .as_str()
            .expect("one option")
            .to_string();

        let resumed = boot_answering(&jojobot, "gamma", &offer).await;
        assert_eq!(resumed["session"]["resumed"], true, "{resumed}");
        assert!(
            resumed["identity"]["charter"].is_null(),
            "the charter is what a resume drops: {resumed}"
        );
        assert_eq!(
            resumed["identity"]["charter_elided"], true,
            "…and it says so, because null already means a bot with no charter: {resumed}"
        );
        let note = resumed["identity"]["note"]
            .as_str()
            .expect("an elision says how to undo itself");
        assert!(
            note.contains("resume"),
            "the way back is the boot that does not answer an offer: {note}"
        );
        // **Said once, about the charter only.** What that boot does to the
        // store depends on whether a run is waiting, so the note claims neither
        // that it writes nor that it starts.
        for claim in ["writes", "starts"] {
            assert!(!note.contains(claim), "{claim}: {note}");
        }

        // Everything a resume is for survives it. The rules are among them: no
        // offer code came with this answer, so nothing says the caller holds them.
        assert_eq!(resumed["identity"]["bot"]["id"], "bot:gamma");
        assert!(resumed["identity"]["rules"].is_array(), "{resumed}");
        assert_eq!(resumed["identity"]["owned_mailbox"]["name"], "gamma");
    }

    /// **`new` is an answer to the same offer, so it drops the charter too.**
    ///
    /// **And this call is the first one this server has served**, which is why
    /// the note can say nothing about what the caller holds: `resume` is an
    /// ordinary argument and nothing hands out a permit to use it. The way back
    /// is the only thing an elision here can promise, so that is what is
    /// asserted.
    #[tokio::test]
    async fn answering_the_offer_with_new_drops_the_charter_the_same_way() {
        let jojobot = with_sessions();
        make_bot(&jojobot, "gamma").await;
        jojobot
            .set_charter(Parameters(SetCharterArgs {
                request_id: None,
                bot: "gamma".into(),
                prose: "Holds the plan.".into(),
                sid: Some(crate::harness::TEST_SID.into()),
            }))
            .await
            .expect("set_charter ok");

        let fresh = boot_answering(&jojobot, "gamma", sid::NEW).await;
        assert!(fresh["identity"]["charter"].is_null(), "{fresh}");
        assert_eq!(fresh["identity"]["charter_elided"], true, "{fresh}");
        let note = fresh["identity"]["note"]
            .as_str()
            .expect("an elision says how to undo itself");
        assert!(
            note.contains("start_here") && note.contains("resume"),
            "a reader who has never been served the charter is told the call that serves it: \
             {note}"
        );
    }

    /// **A heal that cannot land is reported honestly, and is not retried into a
    /// loop.** The boot still lands: the charter and the rules are the things a
    /// session most needs and they are in the other world entirely.
    #[tokio::test]
    async fn a_heal_that_fails_is_reported_rather_than_spun_on() {
        let jojobot = handler_with_mail_writes_refused(crate::harness::Served::bare());
        broken_bot(&jojobot, "gamma").await;

        let body = boot(&jojobot, "gamma").await;
        assert_ne!(body["status"], "blocked", "the boot still lands: {body}");
        assert_eq!(body["identity"]["bot"]["id"], "bot:gamma");

        let owned = &body["identity"]["owned_mailbox"];
        assert_eq!(
            owned["healed"], false,
            "the repair was attempted and did not land, and says so: {owned}"
        );
        let note = owned["note"].as_str().expect("a note");
        assert!(
            note.contains("could not"),
            "an honest failure, not a silent absence: {note}"
        );
    }

    /// 🚨 **The boot roster asks the `kind` column, not the handle's prefix.**
    ///
    /// The two agree today only because a handle's kind is parsed off its own
    /// prefix — a coincidence a rename or a retype breaks. This never happens
    /// through any verb yet, so the case is built directly rather than driven
    /// through one: an entity whose `kind` is `bot` but whose handle does not
    /// start with `bot:`, and the reverse, side by side.
    #[test]
    fn the_roster_reads_the_kind_column_even_when_the_prefix_disagrees() {
        let looks_like_a_bot_and_is_not = Entity {
            folded_names: Vec::new(),
            id: EntityId("bot:milhouse".into()),
            kind: EntityKind::PERSON,
            name: "Milhouse".into(),
            aliases: Vec::new(),
            source: "the fixture roster".into(),
            crm: None,
            parent: None,
            boot: jojobot_domain::memory::Boot::OnDemand,
            merged_into: None,
            badge: None,
            archived: None,
        };
        let is_a_bot_and_does_not_look_like_one = Entity {
            folded_names: Vec::new(),
            id: EntityId("thing:gamma".into()),
            kind: EntityKind::BOT,
            name: "Gamma".into(),
            aliases: Vec::new(),
            source: "the fixture roster".into(),
            crm: None,
            parent: None,
            boot: jojobot_domain::memory::Boot::OnDemand,
            merged_into: None,
            badge: None,
            archived: None,
        };
        let index = [
            looks_like_a_bot_and_is_not,
            is_a_bot_and_does_not_look_like_one,
        ];

        let refused = booting_unknown(
            &jojobot_domain::memory::kinds::KindSet::shipped(),
            &EntityId("bot:nobody".into()),
            &[],
            &index,
            &crate::memory::reads_left::ReadsLeft::default(),
        );
        let body = crate::harness::json_of(&refused);
        let roster = body["bots"]
            .as_array()
            .expect("a roster")
            .iter()
            .map(|v| v.as_str().expect("a handle"))
            .collect::<Vec<_>>();

        assert!(
            roster.contains(&"thing:gamma"),
            "a bot whose handle does not start with bot: is still on the roster: {roster:?}",
        );
        assert!(
            !roster.contains(&"bot:milhouse"),
            "a handle that merely looks like a bot's is not one: {roster:?}",
        );
    }

    /// **Case 1 — the state left behind is consistent and self-repairing.**
    ///
    /// The entity moves through `Memory::rename_entity` directly, bypassing
    /// `rename_entity.rs`'s own `repoint_mailbox` call — the exact state a
    /// death between the two writes leaves, reproduced directly rather than
    /// raced into, the same way `a_heal_that_lost_the_race_reports_the_box_
    /// rather_than_its_absence` above is. The box still answers to the OLD
    /// handle; the entity already answers to the new one.
    ///
    /// A boot right after must not open a second, empty box beside the one
    /// still sitting under the old handle. That alone is not the whole fix —
    /// a fix that only noticed the old box and left a note about it would
    /// pass this case too — which is what the next one is for.
    #[tokio::test]
    async fn an_incomplete_renames_mailbox_is_not_duplicated_by_the_next_boot() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;

        jojobot
            .writes
            .rename_entity(
                &EntityId("bot:gamma".into()),
                &EntityId("bot:sigma".into()),
                None,
                jiff::civil::date(2026, 9, 1),
                jojobot_domain::memory::Override::none(),
                None,
            )
            .await
            .expect("rename ok")
            .written()
            .expect("not blocked");

        let entity = jojobot
            .reads
            .list_entities(Some(EntityKind::BOT))
            .await
            .expect("the renamed identity reads")
            .into_iter()
            .find(|entity| entity.id.as_str() == "bot:sigma")
            .expect("the renamed identity exists");
        let before_read = jojobot.mailboxes.changes();
        let unhealed = jojobot
            .owned_mailbox_read(&entity)
            .await
            .expect("read ok")
            .remove(0)
            .body;
        assert_eq!(unhealed["name"], "gamma", "{unhealed}");
        assert_eq!(jojobot.mailboxes.changes(), before_read);

        let owned = boot(&jojobot, "sigma").await["identity"]["owned_mailbox"].clone();
        assert_eq!(owned["available"], true, "{owned}");
        assert_eq!(
            owned["name"], "sigma",
            "the box was found under the old handle and repointed, not left there: {owned}"
        );

        let boxes = jojobot.mailboxes.list_mailboxes().await.expect("list ok");
        assert_eq!(
            boxes.len(),
            1,
            "no fresh, empty box was opened beside the one that was repointed: {boxes:?}"
        );
    }

    #[tokio::test]
    async fn a_taken_name_rename_repair_reports_the_conflicting_owner_without_blocking_boot() {
        use jojobot_domain::memory::{Guarded, Override, guard};

        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        make_bot(&jojobot, "delta").await;
        let day = jiff::civil::date(2026, 9, 1);
        jojobot
            .writes
            .rename_entity(
                &EntityId("bot:gamma".into()),
                &EntityId("bot:sigma".into()),
                None,
                day,
                Override::none(),
                None,
            )
            .await
            .unwrap()
            .written()
            .expect("the first rename leaves its box repair unfinished");
        let from = EntityId("bot:delta".into());
        let to = EntityId("thing:sigma".into());
        let renamed = jojobot
            .writes
            .rename_entity(&from, &to, None, day, Override::none(), None)
            .await
            .unwrap();
        let renamed = match renamed {
            Guarded::Blocked {
                attempted,
                candidates,
            } => {
                assert_eq!(attempted, to);
                assert!(
                    candidates
                        .iter()
                        .any(|candidate| candidate.handle.as_str() == "bot:sigma"),
                    "{candidates:?}"
                );
                let token = guard::override_token(&attempted, &candidates);
                jojobot
                    .writes
                    .rename_entity(
                        &from,
                        &to,
                        None,
                        day,
                        Override::new(Some(&token), Some("a distinct non-person mailbox owner")),
                        None,
                    )
                    .await
                    .unwrap()
            }
            written => written,
        };
        renamed.written().expect("the distinct owner rename lands");
        let taken = jojobot
            .mailboxes
            .repoint_owner(&to, &to)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(taken.name.as_str(), "sigma");
        assert_eq!(taken.owner, to);
        let owner = EntityId("bot:sigma".into());
        let collision = jojobot.mailboxes.repoint_owner(&owner, &owner).await;
        assert!(
            matches!(collision, Err(mailbox::MailboxError::NameTaken { ref attempted, ref held_by })
                if attempted == "sigma" && held_by == "thing:sigma"),
            "{collision:?}"
        );

        let body = boot(&jojobot, "sigma").await;
        assert_eq!(body["identity"]["bot"]["id"], "bot:sigma", "{body}");
        assert!(body["session"]["sid"].is_string(), "{body}");
        let owned = &body["identity"]["owned_mailbox"];
        assert_eq!(owned["available"], true, "{body}");
        assert_eq!(owned["name"], "gamma", "{body}");
        assert_eq!(owned["healed"], false, "{body}");
        assert_eq!(owned["refusal_code"], "NameTaken", "{body}");
        assert_eq!(owned["fix_by"], "change", "{body}");
        let note = owned["note"].as_str().unwrap();
        assert!(note.contains("thing:sigma"), "{body}");
        assert_eq!(note.lines().count(), 1, "{body}");
        assert!(!note.contains("  "), "{body}");
        assert_eq!(jojobot.mailboxes.list_mailboxes().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_refused_rename_repair_keeps_boot_and_existing_mail_available() {
        use crate::mailboxes::post_message::PostMessageArgs;
        use jojobot_adapters::testing::log_harness::LogHarness;
        use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};

        let log = InMemoryLog::default();
        let world = Served::of(LogHarness::boot_over(log.clone(), &crate::provisions(), &[]).await);
        let jojobot = handler_on(&world);
        make_bot(&jojobot, "gamma").await;
        jojobot
            .set_charter(Parameters(SetCharterArgs {
                request_id: None,
                bot: "gamma".into(),
                prose: "Holds the plan.".into(),
                sid: Some(writing_as(&jojobot)),
            }))
            .await
            .expect("the charter is stored");
        capture_ok(
            &jojobot,
            CaptureArgs {
                fields: Some([("starred".into(), "true".into())].into_iter().collect()),
                ..capture_args("bot:gamma", "checks the board before starting")
            },
        )
        .await;
        let writer = booted(&jojobot, "gamma").await;
        jojobot
            .post_message(Parameters(PostMessageArgs {
                request_id: None,
                to: "gamma".into(),
                body: "retained mail".into(),
                sid: writer,
                subject: None,
                in_reply_to: None,
                supersedes: None,
            }))
            .await
            .expect("the message is posted");
        jojobot
            .writes
            .rename_entity(
                &EntityId("bot:gamma".into()),
                &EntityId("bot:sigma".into()),
                None,
                jiff::civil::date(2026, 9, 1),
                jojobot_domain::memory::Override::none(),
                None,
            )
            .await
            .expect("the claims rename answers")
            .written()
            .expect("the claims rename lands");

        log.inject(Fault::BetweenMembers).await;
        let body = boot(&jojobot, "sigma").await;
        assert_eq!(body["identity"]["charter"], "Holds the plan.", "{body}");
        assert_eq!(
            body["identity"]["rules"].as_array().unwrap().len(),
            1,
            "{body}"
        );
        let owned = &body["identity"]["owned_mailbox"];
        assert_eq!(owned["available"], true, "{body}");
        assert_eq!(owned["name"], "gamma", "{body}");
        assert_eq!(owned["healed"], false, "{body}");
        let note = owned["note"]
            .as_str()
            .expect("the repair failure is reported");
        assert_eq!(note.lines().count(), 1, "{body}");
        assert!(!note.contains("  "), "{body}");
        // The run the bot already had follows the rename, so the boot offers it back; the
        // answer `new` starts the run this case reads mail with.
        let started = boot_answering(&jojobot, "sigma", sid::NEW).await;
        let mail = json_of(
            &jojobot
                .read_mailbox(Parameters(ReadMailboxArgs {
                    counts_only: Some(true),
                    new_only: None,
                    sid: Some(started["session"]["sid"].as_str().unwrap().into()),
                }))
                .await
                .expect("the boot's session can read existing mail"),
        );
        assert_eq!(mail["counts"]["new"], 1, "{mail}");
        let repaired = boot(&jojobot, "sigma").await;
        assert_eq!(
            repaired["identity"]["owned_mailbox"]["name"], "sigma",
            "{repaired}"
        );
        assert_eq!(jojobot.mailboxes.list_mailboxes().await.unwrap().len(), 1);
    }

    /// **Case 2 — the point of the fix.** The same incomplete rename, but
    /// with real mail posted before it. A boot afterward has to find it
    /// through the ORDINARY served surface (`read_mailbox`), not merely
    /// report a box whose name looks right — proving the repair repoints
    /// the box for real rather than only recognizing it.
    #[tokio::test]
    async fn a_boot_after_an_incomplete_rename_finds_the_real_mail_not_a_fresh_empty_box() {
        use crate::mailboxes::post_message::PostMessageArgs;

        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let writer = booted(&jojobot, "gamma").await;
        jojobot
            .post_message(Parameters(PostMessageArgs {
                request_id: None,
                to: "gamma".into(),
                body: "mail that has to survive an incomplete rename".into(),
                sid: writer,
                subject: None,
                in_reply_to: None,
                supersedes: None,
            }))
            .await
            .expect("post ok");

        jojobot
            .writes
            .rename_entity(
                &EntityId("bot:gamma".into()),
                &EntityId("bot:sigma".into()),
                None,
                jiff::civil::date(2026, 9, 1),
                jojobot_domain::memory::Override::none(),
                None,
            )
            .await
            .expect("rename ok")
            .written()
            .expect("not blocked");

        // The boot itself is what runs the repair — this is not a second,
        // separate healing step. The run the bot already had follows the rename, so the
        // boot offers it back; the answer `new` starts the run that reads the mail.
        let reader = sid_of(&boot_answering(&jojobot, "sigma", sid::NEW).await)
            .expect("the answer to the offer hands back a handle");
        let mail = json_of(
            &jojobot
                .read_mailbox(Parameters(ReadMailboxArgs {
                    counts_only: Some(true),
                    new_only: None,
                    sid: Some(reader),
                }))
                .await
                .expect("read_mailbox ok"),
        );
        assert_eq!(
            mail["counts"]["new"], 1,
            "the message posted before the incomplete rename must still be found: {mail}"
        );
    }

    /// 🚨 **A handle vacated and reclaimed is not two candidates.**
    ///
    /// 0045's own doc: renaming A to B, then B back to A, then A to B again
    /// writes the former handle "A" TWICE, under two different ordinals —
    /// the whole reason that migration moved the primary key. A repair that
    /// counted rows instead of distinct handles would see two entries for
    /// "bot:gamma" and read that as ambiguous, declining to repair a case
    /// it should handle.
    ///
    /// gamma → sigma → gamma (both through the handler, repointing cleanly
    /// each time) → sigma again, this time bypassing the repoint exactly as
    /// the other two cases do. "bot:gamma" is now a former handle twice
    /// over for the same badge, and it is the one candidate that still owns
    /// a box.
    #[tokio::test]
    async fn a_handle_vacated_and_reclaimed_is_still_one_candidate_not_an_ambiguous_two() {
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let sid = writing_as(&jojobot);

        let rename_of = |handle: &str, to: &str, sid: &str| crate::memory::RenameEntityArgs {
            request_id: None,
            handle: handle.into(),
            to: to.into(),
            parent: None,
            recorded_at: None,
            override_token: None,
            override_reason: None,
            sid: Some(sid.into()),
        };
        jojobot
            .rename_entity(Parameters(rename_of("bot:gamma", "bot:sigma", &sid)))
            .await
            .expect("rename ok");
        jojobot
            .rename_entity(Parameters(rename_of("bot:sigma", "bot:gamma", &sid)))
            .await
            .expect("rename ok");

        // The incomplete rename: bypasses the mailbox world entirely, the
        // same way the other two cases in this cluster do.
        jojobot
            .writes
            .rename_entity(
                &EntityId("bot:gamma".into()),
                &EntityId("bot:sigma".into()),
                None,
                jiff::civil::date(2026, 9, 1),
                jojobot_domain::memory::Override::none(),
                None,
            )
            .await
            .expect("rename ok")
            .written()
            .expect("not blocked");

        let owned = boot(&jojobot, "sigma").await["identity"]["owned_mailbox"].clone();
        assert_eq!(
            owned["name"], "sigma",
            "the one real candidate is still found and repointed, not read as ambiguous: {owned}"
        );
        let boxes = jojobot.mailboxes.list_mailboxes().await.expect("list ok");
        assert_eq!(
            boxes.len(),
            1,
            "no second box was opened over a false ambiguity: {boxes:?}"
        );
    }

    /// **The identity carries one mandatory core layer for each field**, even
    /// when its fields exceed the answer ceiling.
    #[tokio::test]
    async fn the_identity_has_core_layers_under_its_served_keys() {
        use crate::answer::compose::{self, Answer, Budget, Kind};
        let jojobot = handler();
        make_bot(&jojobot, "gamma").await;
        let bot = EntityId("bot:gamma".into());
        let index = jojobot.reads.list_entities(None).await.expect("the index");
        let day = jiff::civil::date(2026, 6, 1);
        let layers = jojobot
            .identity_answer_layers(&index, &bot, Answering::Nothing, day, Repair::No)
            .await
            .expect("a read")
            .expect("a known bot");
        assert!(layers.iter().all(|l| l.kind == Kind::Core), "{layers:?}");
        let names: Vec<_> = layers.iter().map(|l| l.name).collect();
        assert!(
            names.contains(&"bot") && names.contains(&"owned_mailbox"),
            "{names:?}"
        );
        let served = compose::compose(
            &Answer::new(serde_json::json!({}), layers),
            Budget {
                layers: 1,
                ceiling: 1,
            },
            &std::collections::BTreeSet::new(),
        )
        .served;
        assert_eq!(served["bot"]["id"], "bot:gamma", "{served}");
        assert_eq!(served["owned_mailbox"]["available"], true, "{served}");
        assert_eq!(served["owned_mailbox"]["name"], "gamma", "{served}");
        assert!(served["rules"].is_array(), "{served}");
        assert!(served.get("over_budget").is_some(), "{served}");
        let unknown = jojobot
            .identity_answer_layers(
                &index,
                &EntityId("bot:nobody".into()),
                Answering::Nothing,
                day,
                Repair::No,
            )
            .await
            .expect("a read");
        assert!(
            unknown.is_err(),
            "an unknown bot answers with the nearest names"
        );
    }

    /// A roster under the cap is listed whole to a caller choosing a bot and
    /// carries no count; a named boot lists itself and counts the others.
    #[test]
    fn a_small_roster_lists_every_bot_and_a_named_boot_counts_the_rest() {
        let handles = vec![
            "bot:epsilon",
            "bot:alpha",
            "bot:delta",
            "bot:beta",
            "bot:gamma",
        ];
        assert!(handles.len() < text::BOTS_LISTED);
        let (listed, left_out) = capped_roster(handles.clone(), None);
        assert_eq!(
            listed,
            [
                "bot:alpha",
                "bot:beta",
                "bot:delta",
                "bot:epsilon",
                "bot:gamma"
            ]
        );
        assert!(bots_left_out(left_out).is_none());
        let (listed, left_out) = roster_of_one(handles.clone(), "bot:gamma");
        assert_eq!(listed, ["bot:gamma"]);
        assert_eq!(left_out, handles.len() - 1);
    }
}
