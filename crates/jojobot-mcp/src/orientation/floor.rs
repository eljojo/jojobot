//! **What a boot cannot cut, measured when a write would grow it.**
//!
//! A boot ships the essay's core, the snapshot, the charter and every carried
//! rule's own words whatever the ranking decides. The boot never declines, so
//! a bot whose floor is over the ceiling would ship an oversized answer
//! forever. A star or a seat count that would take a bot over is refused where
//! it is written, naming the size and the overage. A charter is held to the
//! same ceiling. Creating a bot grows every other bot's snapshot and is never
//! refused for that, so it is measured instead, and the answer names the bots
//! it took over the ceiling. A bot created with fields that star a rule is
//! held to the same check as a capture of those fields, measured as the bot
//! will exist once the creation commits.

use super::*;
use crate::memory::reads_left::{BOOT_FLOOR, ReadsLeft};
use crate::orientation::instance_zone::{ZoneFrom, zone_layers};
use crate::orientation::orient::{InstanceLines, elided_rules, floor_len};
pub(crate) use jojobot_domain::log::claims::{PURPOSE_FILING_MAX, widest_stamp};
use jojobot_domain::memory::FactStatus;

pub(crate) struct BootMeasure<'a> {
    pub(crate) view: jojobot_domain::log::projection::FamilyView<'a>,
    pub(crate) clock: jojobot_domain::clock::Clock,
    pub(crate) mail_available: bool,
    pub(crate) skills: &'static [crate::orientation::skills::Skill],
}

pub(crate) use jojobot_domain::log::claims::BootSize as Floor;

/// **The claim a write would add, as the boot would serve it once stored.**
/// `inserted_at` is the moment the store stamps at the append; the boot serializes
/// it beside the claim, so a claim measured without it is measured short by the
/// width of a timestamp.
pub(crate) fn prospective_fact(
    new: &NewFact,
    ordinal: usize,
    inserted_at: Option<jiff::Timestamp>,
) -> Fact {
    Fact {
        app_stamp: None,
        written_by_another: false,
        sets: Default::default(),
        reaching: Default::default(),
        field_links: Default::default(),
        id: jojobot_domain::memory::FactId(format!("f{ordinal}")),
        home: new.subject.clone(),
        subject: new.subject.clone(),
        content: new.content.clone(),
        details: new.details.clone(),
        provenance: new.provenance,
        standing: new
            .standing
            .unwrap_or(jojobot_domain::memory::Standing::default_for(
                new.provenance,
            )),
        status: FactStatus::Active,
        recorded_at: new.recorded_at,
        attributes: new.attributes.clone(),
        edge: new.edge.clone(),
        fields: new.fields.clone(),
        refs: new.refs.clone(),
        derived_from: new.derived_from.clone(),
        stands_for: Vec::new(),
        inserted_at,
        receipt: None,
    }
}

fn json_len(value: &serde_json::Value) -> usize {
    value.to_string().chars().count()
}

/// **What a floor of `total` is made of**, largest first. The three named
/// parts are measured and the last is whatever they leave, so the parts add up
/// to `total`. Shared by the refusals and by the boot, so the two cannot name
/// different sizes for one floor.
pub(crate) fn floor_parts(
    total: usize,
    snapshot: &serde_json::Value,
    identity: &serde_json::Value,
) -> Vec<(String, usize)> {
    let named = [
        ("charter", json_len(&identity["charter"])),
        ("snapshot", json_len(snapshot)),
        // `get`, not an index: an identity without `rules` ships no key, and an
        // index would read it as the four characters of `null`.
        ("carried rules", identity.get("rules").map_or(0, json_len)),
    ];
    let rest = total.saturating_sub(named.iter().map(|(_, n)| n).sum::<usize>());
    let mut parts: Vec<(String, usize)> = named
        .into_iter()
        .chain([("orientation, skills and bot record", rest)])
        .map(|(name, n)| (name.to_string(), n))
        .collect();
    parts.sort_by_key(|part| std::cmp::Reverse(part.1));
    parts
}

/// **The ways a bot's floor comes down**, each named by the verb that does it.
/// One sentence for the refusal that stops a write and the notice a boot
/// carries, so what a caller is told to do cannot differ between them.
pub(crate) fn ways_down(subject: &str) -> String {
    format!(
        "{} Unstar a rule on {subject} that way, shorten the rules that are starred or its \
         charter with set_charter, or have a different identity lower rule_seats on {subject} — \
         a bot cannot write rule_seats about itself. A rule that binds at one moment is \
         better filed under a purpose that an index rule names with its moment (start_here \
         skill: organizing) than carried in a seat, and a group of rules that all bind is \
         better carried by one claim that stands for the others: write it, mark it with \
         stands_for naming them, keep the others unstarred, and read the boot back.",
        jojobot_domain::memory::STAR_ROUTE,
    )
}

/// **The notice a boot carries when what it cannot cut is over the ceiling.**
/// The ceiling is a property of the answer, so the answer says so: any entity
/// grows every bot's snapshot, and no write that cannot be refused should be
/// refused for it. The sizes are the refusals' own.
pub(crate) fn over_the_ceiling(
    bot: &EntityId,
    total: usize,
    parts: &[(String, usize)],
) -> crate::answer::compose::Layer {
    let budget = jojobot_domain::text::BOOT_ANSWER.budget;
    let largest = parts
        .first()
        .map(|(part, n)| format!("{part} ({n} characters)"))
        .unwrap_or_default();
    crate::answer::compose::Layer::new(
        "over_the_ceiling",
        crate::answer::compose::Kind::Core,
        crate::answer::compose::Tier::High,
        "start_here",
        serde_json::json!({
            "floor": total,
            "budget": budget,
            "over": total.saturating_sub(budget),
            "floor_parts": parts
                .iter()
                .map(|(part, n)| serde_json::json!({"part": part, "characters": n}))
                .collect::<Vec<_>>(),
            "how_to_proceed": format!(
                "What this boot cannot cut is over its ceiling, and the boot ships anyway. The \
                 largest part is {largest}; floor_parts lists every part. {} Entities count toward \
                 the snapshot: archive_entity takes one that is no longer wanted out of its counts.",
                ways_down(bot.as_str()),
            ),
        }),
    )
}

impl BootMeasure<'_> {
    pub(crate) fn floor(&self, bot: &EntityId) -> Option<Floor> {
        let boot = super::orient::BootView {
            view: self.view,
            reads: None,
            mail_available: self.mail_available,
            clock: self.clock,
        };
        let index = boot.index();
        index
            .as_ref()
            .ok()?
            .iter()
            .find(|entity| &entity.id == bot)?;
        let parts = boot.assemble(Some(bot), &index, false, None).ok()?;
        if parts.identity.get(crate::memory::reads_left::KEY).is_some() {
            return None;
        }
        self.floor_parts(bot, parts)
    }

    fn floor_parts(&self, bot: &EntityId, parts: super::orient::BootParts) -> Option<Floor> {
        let instance = parts.instance;
        let identity = elided_rules(parts.identity);
        let snapshot = parts.snapshot;
        let skills_listed = crate::orientation::skills::index(self.skills, Some(bot));
        let total = floor_len(
            false,
            &snapshot,
            &identity,
            &serde_json::Value::Null,
            &serde_json::Value::Null,
            Jojobot::stated_clock_from(&self.clock).map(|layer| layer.body),
            InstanceLines {
                timezone: &{
                    match instance.name() {
                        Some(name) => {
                            zone_layers(Some(name), ZoneFrom::Instance, &instance)
                                .remove(0)
                                .body
                        }
                        None => {
                            zone_layers(None, ZoneFrom::Default, &instance)
                                .remove(0)
                                .body
                        }
                    }
                },
                operator: &parts.operator.body,
                skills: &skills_listed,
            },
        );
        let parts = floor_parts(total, &snapshot, &identity);
        Some(Floor { total, parts })
    }
}

impl Jojobot {
    pub(crate) fn floor_unmeasured(bot: &EntityId, reads: &ReadsLeft) {
        reads.left_for(
            BOOT_FLOOR,
            format!("{bot}: a part of its boot could not be read"),
        );
    }

    pub(crate) async fn boot_floors_of_bots(&self, reads: &ReadsLeft) -> Vec<(EntityId, usize)> {
        let index = match self.reads.list_entities(Some(EntityKind::BOT)) {
            Ok(index) => index,
            Err(e) => {
                reads.left(BOOT_FLOOR, "the list of bots", &e);
                return Vec::new();
            }
        };
        let mut floors = Vec::new();
        // Asked before the reads below: it takes the State's lock, which they hold.
        let mail_available = self.mailboxes.available();
        for bot in index.iter().filter(|e| e.browsable()) {
            match self
                .session_log
                .read(|view| {
                    BootMeasure {
                        view,
                        clock: *self.clock(),
                        mail_available,
                        skills: self.skills,
                    }
                    .floor(&bot.id)
                })
                .flatten()
            {
                Some(floor) => floors.push((bot.id.clone(), floor.total)),
                None => Self::floor_unmeasured(&bot.id, reads),
            }
        }
        floors
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::harness::with_args;
    use crate::harness::*;
    use crate::mailboxes::testing::mailbox_handler;
    use crate::memory::testing::*;
    use jojobot_domain::testing::*;
    use serde_json::json;

    use jojobot_domain::actor::Actor;
    use jojobot_domain::log::claims::{
        self, BootFloor, CaptureRequest, ClaimEvent, ClaimSize, Measures, Route, State, job,
    };
    use jojobot_domain::memory::rules_in_force;

    fn capture_plan(
        state: &State,
        new: &NewFact,
        caller: &EntityId,
        stamp: Option<jiff::Timestamp>,
    ) -> Result<Vec<ClaimEvent>, MemoryError> {
        let fact = new.clone().with_subject(
            state
                .canonical_handle(new.subject.as_str())
                .unwrap_or_else(|| new.subject.clone()),
        );
        let new = &fact;
        let task = claims::capture_write::jobless_job(&Actor::Bot(caller.clone()));
        let declared = state.declared_types();
        let mut request = CaptureRequest::of_fact(
            new,
            job::fresh_record(),
            Route::Verb,
            (task.door)(state, &declared, new)?,
        );
        request.door.measures = Measures {
            claim: Some(ClaimSize {
                size: 0,
                room: usize::MAX,
                row: None,
            }),
        };
        request.draft.moment = stamp;
        claims::prepare(state, &declared, &request).map_err(|refused| refused.error(state))
    }

    impl Jojobot {
        fn boot_events(
            &self,
            caller: &EntityId,
            bot: &EntityId,
            reads: &Arc<ReadsLeft>,
            plan: impl FnOnce(&State) -> Result<Vec<ClaimEvent>, MemoryError>,
        ) -> (Option<MemoryError>, bool) {
            let task = self.capture_job(&Actor::Bot(caller.clone()), Arc::clone(reads));
            let measure = task.boot.expect("the job supplies the floor");
            let seen = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let observed = Arc::clone(&seen);
            let traced = move |view: jojobot_domain::log::projection::FamilyView<'_>,
                               bot: &EntityId| {
                let floor = measure(view, bot);
                observed.fetch_or(floor.is_some(), std::sync::atomic::Ordering::SeqCst);
                floor
            };
            let now = self.clock().now();
            match self.session_log.read(|view| {
                let planned = match plan(view.claims) {
                    Ok(events) => events,
                    Err(refused) => return Some(refused),
                };
                let events: Vec<_> = planned
                    .into_iter()
                    .map(|event| claims::import::live(event, now, None))
                    .collect();
                claims::refuses_boot(view, &events, now, &traced)
            }) {
                Some(refused) => (refused, seen.load(std::sync::atomic::Ordering::SeqCst)),
                _ => {
                    Jojobot::floor_unmeasured(bot, reads);
                    (None, false)
                }
            }
        }

        pub(in crate::orientation) async fn capture_boot_check(
            &self,
            new: &NewFact,
            caller: &EntityId,
            reads: &Arc<ReadsLeft>,
        ) -> Option<MemoryError> {
            if new.subject != *caller
                && let Err(error) = jojobot_domain::memory::seats::seat_count_written(
                    new.fields
                        .get(jojobot_domain::memory::RULE_SEATS)
                        .map(String::as_str),
                )
            {
                return Some(error);
            }
            self.boot_events(caller, &new.subject, reads, |state| {
                capture_plan(state, new, caller, Some(self.clock().now()))
            })
            .0
        }

        pub(in crate::orientation) fn capture_weighed(
            &self,
            new: &NewFact,
            caller: &EntityId,
            reads: &Arc<ReadsLeft>,
            planned: &State,
        ) -> bool {
            self.boot_events(caller, &new.subject, reads, |_| {
                capture_plan(planned, new, caller, Some(self.clock().now()))
            })
            .1
        }

        async fn charter_boot_check(
            &self,
            bot: &EntityId,
            prose: &str,
            reads: &Arc<ReadsLeft>,
        ) -> Option<MemoryError> {
            self.boot_events(bot, bot, reads, |state| {
                claims::entity_write::prepare_set_prose(
                    state,
                    &claims::entity_write::ProseRequest {
                        handle: bot.to_string(),
                        prose: prose.into(),
                        actor: Actor::Bot(bot.clone()),
                    },
                )
                .map(|(events, _)| events)
            })
            .0
        }

        pub(in crate::orientation) async fn edit_boot_check(
            &self,
            address: &FactAddress,
            patch: &FactPatch,
            caller: &EntityId,
            reads: &Arc<ReadsLeft>,
        ) -> Option<MemoryError> {
            if address.home != *caller
                && let Err(error) = jojobot_domain::memory::seats::seat_count_written(
                    patch
                        .fields
                        .get(jojobot_domain::memory::RULE_SEATS)
                        .map(String::as_str),
                )
            {
                return Some(error);
            }
            self.boot_events(caller, &address.home, reads, |state| {
                let request = claims::patch_write::request_of(
                    address,
                    patch.clone(),
                    caller,
                    Default::default(),
                );
                claims::prepare_patch(state, &state.declared_types(), &request)
                    .map_err(|refused| refused.error(state))
            })
            .0
        }

        pub(in crate::orientation) async fn relabel_boot_check(
            &self,
            bot: &EntityId,
            patch: &jojobot_domain::memory::EntityPatch,
            reads: &Arc<ReadsLeft>,
        ) -> Option<MemoryError> {
            self.boot_events(bot, bot, reads, |state| {
                claims::entity_write::prepare_update_entity(
                    state,
                    bot.as_str(),
                    patch,
                    &Actor::Bot(bot.clone()),
                )
                .map(|(events, _)| events)
            })
            .0
        }

        fn expected_boot(
            &self,
            bot: &EntityId,
            rules: &[Fact],
            renamed: Option<&Entity>,
        ) -> Option<Floor> {
            let mail_available = self.mailboxes.available();
            self.session_log.read(|view| {
                let now = self.clock().now();
                let mut state = view.claims.clone();
                let bot = if let Some(renamed) = renamed {
                    let request = claims::RenameRequest {
                        inputs: Default::default(),
                        from: bot.clone(),
                        to: renamed.id.clone(),
                        parent: None,
                        day: self.clock().today_in(&jiff::tz::TimeZone::UTC),
                        token: None,
                        reason: None,
                    };
                    let events =
                        claims::prepare_rename(&state, &state.declared_types(), &request).ok()?;
                    state = jojobot_domain::log::projection::stage_claims(
                        &state,
                        events
                            .into_iter()
                            .map(|event| claims::import::live(event, now, None)),
                    );
                    &renamed.id
                } else {
                    bot
                };
                for fact in rules {
                    if claims::Reads::recall_from(&state, bot)
                        .ok()?
                        .iter()
                        .any(|held| {
                            held.content == fact.content
                                && held.fields == fact.fields
                                && held.inserted_at == fact.inserted_at
                        })
                    {
                        continue;
                    }
                    let new = build_new_fact(bot.clone(), &fact.content, fact.recorded_at)
                        .with_subject(bot.clone())
                        .with_content(fact.content.clone())
                        .with_details(fact.details.clone())
                        .with_provenance(fact.provenance)
                        .with_standing(Some(fact.standing))
                        .with_status(fact.status)
                        .with_recorded_at(fact.recorded_at)
                        .with_attributes(fact.attributes.clone())
                        .with_edge(fact.edge.clone())
                        .with_fields(fact.fields.clone())
                        .with_sets(fact.sets.clone())
                        .with_refs(fact.refs.clone())
                        .with_derived_from(fact.derived_from.clone());
                    let events = capture_plan(&state, &new, bot, fact.inserted_at).ok()?;
                    state = jojobot_domain::log::projection::stage_claims(
                        &state,
                        events
                            .into_iter()
                            .map(|event| claims::import::live(event, now, None)),
                    );
                }
                BootMeasure {
                    view: jojobot_domain::log::projection::FamilyView {
                        claims: &state,
                        ..view
                    },
                    clock: *self.clock(),
                    mail_available,
                    skills: self.skills,
                }
                .floor(bot)
            })?
        }
    }

    async fn capture_weight(
        jojobot: &Jojobot,
        state: &jojobot_domain::log::projection::FamilyImage,
        new: &NewFact,
        task: &job::CaptureJob,
    ) -> BootFloor {
        let view = state.view();
        let measure = task.boot.as_ref().expect("a boot renderer");
        let before = measure(view, &new.subject).expect("the floor before");
        let events = capture_plan(
            view.claims,
            new,
            &new.subject,
            Some(widest_stamp(jojobot.clock().now())),
        )
        .expect("the capture events");
        let after = jojobot_domain::log::projection::stage_claims(
            view.claims,
            events
                .into_iter()
                .map(|event| claims::import::live(event, jojobot.clock().now(), None)),
        );
        let floor = measure(
            jojobot_domain::log::projection::FamilyView {
                claims: &after,
                ..view
            },
            &new.subject,
        )
        .expect("the floor after");
        BootFloor {
            before: before.total,
            after: floor.total,
            parts: floor.parts,
            stamp_margin: 10,
        }
    }

    #[tokio::test]
    async fn a_mail_outage_has_the_same_floor_in_the_guard_and_boot() {
        let world = crate::harness::Served::bare();
        let up = crate::harness::handler_on(&world);
        make_bot(&up, "gamma").await;
        let jojobot = crate::mailboxes::testing::handler_with_mailboxes_down(world);
        let bot = EntityId("bot:gamma".into());
        let booted = boot(&jojobot, "gamma").await;
        assert_eq!(booted["identity"]["owned_mailbox"]["available"], false);
        assert_eq!(booted["snapshot"]["mail"]["available"], false);
        let mut new = build_new_fact(
            bot.clone(),
            "Keep the rack in order.",
            jojobot.clock().today_in(&jiff::tz::TimeZone::UTC),
        );
        new.fields = [("starred".to_string(), "true".to_string())].into();
        let state = jojobot.session_log.read(|view| view.to_owned()).unwrap();
        let job = jojobot.capture_job(
            &jojobot_domain::actor::Actor::Bot(bot),
            Arc::new(ReadsLeft::default()),
        );
        let measured = capture_weight(&jojobot, &state, &new, &job).await;
        let rendered = floor_len(
            false,
            &booted["snapshot"],
            &elided_rules(booted["identity"].clone()),
            &serde_json::Value::Null,
            &serde_json::Value::Null,
            jojobot.stated_clock().map(|layer| layer.body),
            InstanceLines {
                timezone: &booted["timezone"],
                operator: &booted["operator"],
                skills: &booted["skills"],
            },
        );
        assert_eq!(measured.before, rendered);
        assert!(measured.after > measured.before);
    }

    /// The capture job weighs the same floor as the boot renderer, including
    /// the bot's charter, rules, scoped skills and unfinished mail.
    #[tokio::test]
    async fn a_capture_jobs_weight_matches_the_boot_render() {
        compare_capture_boot_weight(false).await;
    }

    /// A later charter write must not change a job measured over the earlier State.
    #[tokio::test]
    async fn a_capture_job_weighs_its_decision_position_not_a_later_charter() {
        compare_capture_boot_weight(true).await;
    }

    async fn compare_capture_boot_weight(move_charter_after_position: bool) {
        let jojobot = mailbox_handler()
            .with_skills(crate::orientation::skills::testing::PROBES)
            .on_clock(jojobot_domain::clock::Clock::stating(
                "2026-06-01".parse().expect("a day"),
            ));
        for slug in ["gamma", "delta"] {
            make_bot(&jojobot, slug).await;
        }
        let bot = EntityId("bot:gamma".into());
        jojobot
            .writes
            .set_prose(&bot, "Read the rack before moving a part.", None)
            .await
            .expect("the charter is stored");
        crate::mailboxes::testing::send(&jojobot, "gamma", "delta", "Read the rack.").await;
        jojobot
            .call("read_mailbox", json!({"sid": as_bot(&jojobot, "gamma")}))
            .await
            .expect("the message is read and unfinished");
        let now = jojobot.clock().now();
        let mut new = build_new_fact(
            bot.clone(),
            "Keep the rack in order.",
            jojobot.clock().today_in(&jiff::tz::TimeZone::UTC),
        );
        new.fields = [("starred".to_string(), "true".to_string())].into();
        let current = jojobot.reads.recall(&bot).expect("held claims");
        let before = jojobot
            .expected_boot(&bot, &rules_in_force(&current), None)
            .expect("the boot before the capture");
        let mut after_claims = current.clone();
        after_claims.push(prospective_fact(
            &new,
            current.len() + 1,
            Some(widest_stamp(now)),
        ));
        let after = jojobot
            .expected_boot(&bot, &rules_in_force(&after_claims), None)
            .expect("the boot after the capture");
        let state = jojobot
            .session_log
            .read(|view| view.to_owned())
            .expect("the decision's State");
        if move_charter_after_position {
            let later = "Read every rack before moving any part. "
                .repeat(32)
                .trim_end()
                .to_string();
            jojobot.writes.set_prose(&bot, &later, None).await.unwrap();
            assert_eq!(
                jojobot.reads.scan_entity(&bot).unwrap().unwrap().prose,
                later,
                "the live charter moved after the decision's State was taken"
            );
        }
        let job = jojobot.capture_job(
            &jojobot_domain::actor::Actor::Bot(bot),
            Arc::new(ReadsLeft::default()),
        );
        let measured = capture_weight(&jojobot, &state, &new, &job).await;
        assert_eq!(measured.before, before.total);
        assert_eq!(measured.after, after.total);
        assert_eq!(measured.parts, after.parts);
        assert!(measured.after > measured.before);
    }

    #[tokio::test]
    async fn a_rename_at_its_measured_ceiling_keeps_the_real_boot_within_it() {
        let jojobot = mailbox_handler();
        let mut length = super::super::floor_merge_tests::a_bot_at_the_brink(&jojobot, "mu").await;
        let from = EntityId("bot:mu".into());
        let to = EntityId("bot:epsilon".into());
        let mut renamed = jojobot
            .reads
            .scan_entity(&from)
            .unwrap()
            .unwrap()
            .entity
            .unwrap();
        renamed.id = to.clone();
        let reads = Arc::new(ReadsLeft::default());
        let budget = jojobot_domain::text::BOOT_ANSWER.budget;
        let mut predicted = None;
        for _ in 0..4 {
            let held = jojobot.reads.recall(&from).unwrap();
            let mut rehomed = held.clone();
            for claim in &mut rehomed {
                claim.home = to.clone();
                claim.subject = to.clone();
            }
            let floor = jojobot
                .expected_boot(&from, &rules_in_force(&rehomed), Some(&renamed))
                .unwrap();
            if floor.total <= budget {
                predicted = Some(floor.total);
                break;
            }
            let excess = floor.total - budget;
            assert!(length > excess);
            length -= excess;
            let claim = held
                .iter()
                .find(|f| f.fields.get("starred").is_some_and(|v| v == "true"))
                .unwrap();
            jojobot
                .writes
                .update_fact(
                    &claim.address(),
                    build_fact_patch()
                        .with_content(Some("x".repeat(length)))
                        .with_provenance(Some(Provenance::Inference)),
                    &EntityId("bot:otto".into()),
                )
                .await
                .unwrap()
                .written()
                .unwrap();
        }
        let predicted = predicted.expect("shrinking the rule leaves the proposed rename room");
        assert!(budget - predicted < 2 * (to.as_str().len() - from.as_str().len()));
        let answer = json_of(
            &jojobot
                .call("rename_entity", json!({"handle": from.to_string(),"to": to.to_string(),"sid": writing_as(&jojobot)}))
                .await
                .unwrap(),
        );
        assert_ne!(answer["status"], "blocked", "{answer}");
        let actual = jojobot
            .boot_floors_of_bots(&reads)
            .await
            .into_iter()
            .find(|(bot, _)| bot == &to)
            .unwrap()
            .1;
        assert!(
            actual <= budget,
            "accepted rename left floor {actual} over {budget}"
        );
        assert_eq!(
            predicted, actual,
            "the estimate must count the boot it leaves"
        );
    }

    /// **A bot's floor counts the skills listed for it.** Two bots whose boots
    /// differ only by a skill scoped to one of them have floors that differ by at
    /// least that skill's index entry, so a write that would push the bot over
    /// the ceiling is measured with the list its boot carries.
    #[tokio::test]
    async fn a_bots_floor_counts_the_skills_scoped_to_it() {
        use crate::orientation::skills::testing::PROBES;
        let jojobot = handler().with_skills(PROBES);
        make_bot(&jojobot, "gamma").await;
        make_bot(&jojobot, "delta").await;
        let measured = jojobot
            .boot_floors_of_bots(&Arc::new(ReadsLeft::default()))
            .await;
        let floors = |slug: &str| {
            measured
                .iter()
                .find(|(bot, _)| bot.as_str() == format!("bot:{slug}"))
                .map(|(_, floor)| *floor)
                .unwrap_or_else(|| panic!("no floor was measured for {slug}: {measured:?}"))
        };
        let entry = serde_json::json!({
            "name": PROBES[1].name,
            "when_to_use": PROBES[1].when_to_use,
        })
        .to_string()
        .chars()
        .count();
        assert!(
            floors("gamma") >= floors("delta") + entry,
            "gamma {} delta {} entry {entry}",
            floors("gamma"),
            floors("delta")
        );
    }

    /// **A write is measured with the box block the boot carries** (rule 498). A
    /// bot that holds one message it has read and not finished boots with a
    /// longer box block than a bot whose box is empty. The case finds the longest
    /// starred rule the check lets the empty-box bot write; the same rule on the
    /// bot with the unfinished message is refused at the write, and on the
    /// empty-box bot it lands.
    #[tokio::test]
    async fn a_write_is_measured_with_the_box_block_the_boot_carries() {
        let jojobot = mailbox_handler();
        for slug in ["gamma", "delta", "sigma"] {
            make_bot(&jojobot, slug).await;
        }
        crate::mailboxes::testing::send(&jojobot, "gamma", "sigma", "the rack needs a look").await;
        jojobot
            .call("read_mailbox", json!({"sid": as_bot(&jojobot, "gamma")}))
            .await
            .expect("gamma takes delivery and leaves the message unfinished");
        let budget = jojobot_domain::text::BOOT_ANSWER.budget;
        let starred = |bot: &str, length: usize| {
            let mut new = build_new_fact(
                EntityId(bot.into()),
                "x".repeat(length),
                jojobot.clock().today_in(&jiff::tz::TimeZone::UTC),
            );
            new.fields = [("starred".to_string(), "true".to_string())].into();
            new
        };
        let delta = EntityId("bot:delta".into());
        let (mut fits, mut over) = (1usize, budget);
        while over - fits > 1 {
            let middle = (fits + over) / 2;
            match jojobot
                .capture_boot_check(
                    &starred("bot:delta", middle),
                    &delta,
                    &Arc::new(ReadsLeft::default()),
                )
                .await
            {
                None => fits = middle,
                Some(_) => over = middle,
            }
        }

        let args = |bot: &str| {
            with_args(
                capture_args(bot, &"x".repeat(fits)),
                json!({"fields": {"starred": "true"}}),
            )
        };
        let told = json_of(
            &jojobot
                .call("capture", args("bot:gamma"))
                .await
                .expect("capture answers"),
        );
        assert_eq!(
            told["status"], "blocked",
            "the rule takes gamma's boot, box block included, over the ceiling: {told}"
        );
        assert!(
            told["floor"].as_u64() > told["budget"].as_u64(),
            "the refusal is the boot floor's: {told}"
        );
        let landed = capture_ok(&jojobot, args("bot:delta")).await;
        assert_ne!(
            landed["status"], "blocked",
            "delta's empty box leaves room: {landed}"
        );
    }

    /// **A part that is not in the answer weighs nothing.** The answer to the
    /// offer has no `rules` key, and indexing an object for a key it lacks reads
    /// `null`, which is four characters the answer never carried. **Paired**: an
    /// identity that holds its rules is counted by what they serialize to.
    #[test]
    fn carried_rules_that_are_not_in_the_identity_weigh_nothing() {
        let size_of = |parts: &[(String, usize)], name: &str| {
            parts
                .iter()
                .find(|(part, _)| part == name)
                .map(|(_, n)| *n)
                .unwrap_or_else(|| panic!("{name} is named: {parts:?}"))
        };
        let without = serde_json::json!({"bot": {"id": "bot:gamma"}, "charter": null});
        let parts = floor_parts(100, &serde_json::Value::Null, &without);
        assert_eq!(size_of(&parts, "carried rules"), 0, "{parts:?}");
        assert_eq!(
            parts.iter().map(|(_, n)| n).sum::<usize>(),
            100,
            "{parts:?}"
        );

        let rules = serde_json::json!([{"address": "bot:gamma#f1"}]);
        let with = serde_json::json!({"bot": {"id": "bot:gamma"}, "charter": null, "rules": rules});
        let parts = floor_parts(100, &serde_json::Value::Null, &with);
        assert_eq!(
            size_of(&parts, "carried rules"),
            rules.to_string().chars().count(),
            "{parts:?}"
        );
    }

    /// **A key that holds nothing is still counted.** The expected text is
    /// written out, so a key that leaves the sum changes the number.
    #[test]
    fn a_floor_counts_the_keys_that_hold_nothing() {
        let null = serde_json::Value::Null;
        let total = floor_len(
            true,
            &null,
            &null,
            &null,
            &null,
            None,
            InstanceLines {
                timezone: &null,
                operator: &null,
                skills: &null,
            },
        );
        let expected = r#"{"carried_session":null,"clock":null,"identity":null,"operator":null,"orientation":null,"orientation_elided":true,"session":null,"skills":null,"snapshot":null,"timezone":null}"#;
        assert_eq!(total, expected.chars().count());
    }

    /// **The floor a boot states is the sum of the blocks it serves**, without
    /// its note and its notice, and the parts a write measures are the parts
    /// the boot serves.
    #[tokio::test]
    async fn a_boot_over_the_ceiling_states_the_sum_of_its_served_blocks() {
        let jojobot = mailbox_handler();
        make_bot(&jojobot, "gamma").await;
        capture_ok(
            &jojobot,
            with_args(
                capture_args("bot:gamma", "Keep the rack in order."),
                json!({"fields": {"starred": "true"}}),
            ),
        )
        .await;
        let bot = EntityId("bot:gamma".into());
        jojobot
            .writes
            .set_prose(&bot, &"x".repeat(30_000), None)
            .await
            .expect("the charter is stored");
        let booted = boot(&jojobot, "gamma").await;
        let said = &booted["over_the_ceiling"];
        assert!(booted["orientation_note"].is_string(), "{booted}");
        let summed = floor_len(
            false,
            &booted["snapshot"],
            &elided_rules(booted["identity"].clone()),
            &booted["session"],
            &booted["carried_session"],
            jojobot.stated_clock().map(|layer| layer.body),
            InstanceLines {
                timezone: &booted["timezone"],
                operator: &booted["operator"],
                skills: &booted["skills"],
            },
        );
        assert_eq!(said["floor"], summed, "{said}");
        let budget = jojobot_domain::text::BOOT_ANSWER.budget;
        assert_eq!(said["over"], summed - budget, "{said}");
        let measured = jojobot
            .expected_boot(&bot, &[], None)
            .expect("the floor a write measures");
        let served = said["floor_parts"].as_array().expect("the parts");
        for name in ["charter", "snapshot", "carried rules"] {
            let written = measured
                .parts
                .iter()
                .find(|(part, _)| part == name)
                .map(|(_, characters)| *characters);
            let shown = served
                .iter()
                .find(|part| part["part"] == name)
                .and_then(|part| part["characters"].as_u64())
                .and_then(|characters| usize::try_from(characters).ok());
            assert!(written.is_some(), "{name}: {:?}", measured.parts);
            assert_eq!(written, shown, "{name}: {said}");
        }
    }

    /// **The floor reads a rule's staleness on the day the boot serves.** The
    /// boot reads it in the run's zone, else the instance's, so a floor read in
    /// UTC disagrees with the boot for the hours the two zones are on different
    /// days: a rule the boot flags as stale, with the note that comes with it,
    /// is measured without it, or the other way round.
    ///
    /// One of the two widest zones is on another day than UTC at any instant,
    /// and the instance lives in it. A rule whose last good day is the earlier
    /// of the two days is stale in exactly the frame that stands on the later
    /// one; the same rule with a last good day far ahead is stale in neither.
    /// The floor must differ between the two exactly when the INSTANCE's frame
    /// is the later one. Both worlds hold the same instance record and a last
    /// good day of the same length, so only staleness separates them.
    #[tokio::test]
    async fn the_floor_reads_staleness_on_the_day_the_instances_zone_is_on() {
        let zone = ["Etc/GMT+12", "Pacific/Kiritimati"]
            .into_iter()
            .find(|zone| {
                let probe = mailbox_handler();
                let tz = jiff::tz::TimeZone::get(zone).expect("a zone");
                probe.clock().today_in(&tz) != probe.clock().today_in(&jiff::tz::TimeZone::UTC)
            })
            .expect("one of the widest zones is on another day than UTC");
        let measured = |far_ahead: bool| async move {
            let jojobot = mailbox_handler();
            make_bot(&jojobot, "gamma").await;
            let utc = jojobot.clock().today_in(&jiff::tz::TimeZone::UTC);
            let there = jojobot
                .clock()
                .today_in(&jiff::tz::TimeZone::get(zone).expect("a zone"));
            let last_good = match far_ahead {
                true => "2999-12-31".to_string(),
                false => utc.min(there).to_string(),
            };
            capture_ok(
                &jojobot,
                with_args(
                    capture_args("bot:gamma", "a rule with a last good day"),
                    json!({"fields": {"starred": "true"},"stale_after": last_good}),
                ),
            )
            .await;
            capture_ok(
                &jojobot,
                with_args(
                    capture_args("topic:instance", "where the operator lives"),
                    json!({"sets": {"timezone": zone.to_string()}}),
                ),
            )
            .await;
            let held = jojobot
                .reads
                .recall(&EntityId("bot:gamma".into()))
                .expect("the bot's claims");
            let rules = jojobot_domain::memory::rules_in_force(&held);
            let total = jojobot
                .expected_boot(&EntityId("bot:gamma".into()), &rules, None)
                .expect("the floor")
                .total;
            (total, utc, there)
        };
        let (stale_somewhere, utc, there) = measured(false).await;
        let (never_stale, _, _) = measured(true).await;
        // **The note is far wider than the noise.** The two rules render a
        // character apart for reasons that are not staleness, so "carries the
        // note" is a difference of dozens of characters and "does not" is a
        // difference of a few; the case cannot flip on the hour it runs.
        const NOTE: usize = 40;
        let carries_the_note = stale_somewhere > never_stale + NOTE;
        let does_not = stale_somewhere.abs_diff(never_stale) < NOTE;
        assert!(
            carries_the_note || does_not,
            "the floors differ by something that is neither the note nor noise: \
             {stale_somewhere} against {never_stale}"
        );
        assert_eq!(
            carries_the_note,
            there > utc,
            "the floor carries the stale note exactly when the instance's day is the later \
             one: {stale_somewhere} against {never_stale}, the zone on {there} and UTC on {utc}"
        );
    }

    /// **A rule is measured with the widest stamp the store can write.** The
    /// store stamps a record at its own moment, later than the check's, and a
    /// timestamp drops its trailing zeros, so the two renderings can differ by up
    /// to ten characters. A check that measured with its own moment let a rule
    /// pass by that difference and then land over the ceiling.
    ///
    /// The check's own moment here is cut to the whole second: the narrowest
    /// rendering, since a stated clock keeps the fraction of a second and would
    /// otherwise render as wide as the store's. The case reads the store's width
    /// off a record the store stamped. It finds the length at which a starred rule fits the ceiling with
    /// the check's own stamp and is over with the store's, and asks the check
    /// about that rule: it must refuse. A rule shorter by the whole difference in
    /// width is accepted, so a check that refused every rule would not pass.
    #[tokio::test]
    async fn a_rule_is_measured_with_the_widest_stamp_the_store_can_write() {
        let jojobot = mailbox_handler().on_clock(jojobot_domain::clock::Clock::stating(
            "2026-06-01".parse().expect("a day"),
        ));
        make_bot(&jojobot, "gamma").await;
        let bot = EntityId("bot:gamma".into());
        let budget = jojobot_domain::text::BOOT_ANSWER.budget;
        let starred = |content: String| {
            let mut new = build_new_fact(
                bot.clone(),
                content,
                jojobot.clock().today_in(&jiff::tz::TimeZone::UTC),
            );
            new.fields = [("starred".to_string(), "true".to_string())].into();
            new
        };
        let checks = jiff::Timestamp::from_second(jojobot.clock().now().as_second())
            .expect("a moment cut to the second");
        assert_eq!(
            checks.to_string().len(),
            "2026-06-01T00:00:00Z".len(),
            "the check's moment is cut to the whole second: {checks}"
        );
        // **Stamped on another bot**, so the bot being measured holds no record
        // the floor would also list.
        make_bot(&jojobot, "delta").await;
        let stored = jojobot
            .writes
            .capture(build_new_fact(
                EntityId("bot:delta".into()),
                "a record the store stamps".to_string(),
                jojobot.clock().today_in(&jiff::tz::TimeZone::UTC),
            ))
            .await
            .expect("capture ok")
            .written()
            .expect("not blocked")
            .inserted_at
            .expect("the store stamps it");
        assert!(
            stored.to_string().len() > checks.to_string().len(),
            "the store's stamp renders wider than the check's: {stored} against {checks}"
        );
        let floor_of = |content: usize, stamp: jiff::Timestamp| {
            let new = starred("x".repeat(content));
            let fact = prospective_fact(&new, 1, Some(stamp));
            let jojobot = &jojobot;
            let bot = &bot;
            async move {
                jojobot
                    .expected_boot(bot, &[fact], None)
                    .expect("the floor")
                    .total
            }
        };
        assert!(
            widest_stamp(checks).to_string().len() >= stored.to_string().len(),
            "the widest stamp is at least as wide as one the store wrote"
        );
        let narrow_at_one = floor_of(1, checks).await;
        let fits_with_the_checks_stamp = 1 + (budget - narrow_at_one);
        assert_eq!(floor_of(fits_with_the_checks_stamp, checks).await, budget);
        assert!(
            floor_of(fits_with_the_checks_stamp, stored).await > budget,
            "stored with its own, wider stamp, the rule is over the ceiling"
        );

        let refused = jojobot
            .capture_boot_check(
                &starred("x".repeat(fits_with_the_checks_stamp)),
                &bot,
                &Arc::new(ReadsLeft::default()),
            )
            .await;
        assert!(
            refused.is_some(),
            "a rule that fits only with the check's own, narrower stamp is refused"
        );
        // The positive: a rule short enough to fit with the widest stamp is not.
        let widest = widest_stamp(checks);
        let difference = floor_of(1, widest).await - narrow_at_one;
        assert!(
            jojobot
                .capture_boot_check(
                    &starred("x".repeat(fits_with_the_checks_stamp - difference)),
                    &bot,
                    &Arc::new(ReadsLeft::default()),
                )
                .await
                .is_none(),
            "a rule that fits with the widest stamp is accepted"
        );
    }

    /// **A refusal for a new rule says how much of the margin is kept for the
    /// stamp.** The check measures a new rule with the widest stamp the store can
    /// write, so a writer a few characters short of the ceiling is refused for
    /// room the record may not use. The refusal carries `stamp_margin`, the
    /// characters held back over the narrowest rendering, so that writer is not
    /// left guessing.
    ///
    /// Asserted on the identifier and its number, never on the prose. The number
    /// is worked out here from two renderings of a timestamp, not from the
    /// check's own constants. Paired with the two refusals that measure no new
    /// stamp, a charter and an edit, which carry no margin: a refusal that always
    /// carried one would say something false about them.
    #[tokio::test]
    async fn a_refusal_for_a_new_rule_names_the_stamp_margin() {
        let jojobot = mailbox_handler();
        make_bot(&jojobot, "gamma").await;
        let bot = EntityId("bot:gamma".into());
        let budget = jojobot_domain::text::BOOT_ANSWER.budget;
        let today = jojobot.clock().today_in(&jiff::tz::TimeZone::UTC);
        let starred = |content: String| {
            let mut new = build_new_fact(bot.clone(), content, today);
            new.fields = [("starred".to_string(), "true".to_string())].into();
            new
        };
        let margin = |what: &str, refused: &Option<MemoryError>| match refused {
            Some(MemoryError::BootTooHeavy { stamp_margin, .. }) => *stamp_margin,
            other => panic!("{what}: expected the boot too heavy, got {other:?}"),
        };
        let served = |refused: MemoryError| {
            json_of(
                &crate::memory::declined::memory_declined("capture", refused).expect("an answer"),
            )
        };
        let with_fraction = jiff::Timestamp::new(0, 123_456_789).expect("a moment");
        let whole_second = jiff::Timestamp::new(0, 0).expect("a moment");
        let kept = with_fraction.to_string().len() - whole_second.to_string().len();

        // A new rule: measured with a stamp, so it names the margin.
        let refused = jojobot
            .capture_boot_check(
                &starred("x".repeat(budget)),
                &bot,
                &Arc::new(ReadsLeft::default()),
            )
            .await;
        assert_eq!(margin("a new rule", &refused), kept);
        let body = served(refused.expect("refused"));
        assert_eq!(body["stamp_margin"], kept, "{body}");

        // A charter: no new record, so no stamp and no margin.
        let refused = jojobot
            .charter_boot_check(
                &bot,
                &"x".repeat(budget * 2),
                &Arc::new(ReadsLeft::default()),
            )
            .await;
        assert_eq!(margin("a charter", &refused), 0);
        let body = served(refused.expect("refused"));
        assert!(body.get("stamp_margin").is_none(), "{body}");

        // An edit of a rule already stored: it keeps its own stamp, so no margin.
        let stored = jojobot
            .writes
            .capture(starred("a short rule".to_string()))
            .await
            .expect("capture ok")
            .written()
            .expect("not blocked");
        let refused = jojobot
            .edit_boot_check(
                &stored.address(),
                &build_fact_patch()
                    .with_content(Some("x".repeat(budget)))
                    .with_provenance(Some(Provenance::Inference)),
                &bot,
                &Arc::new(ReadsLeft::default()),
            )
            .await;
        assert_eq!(margin("an edit", &refused), 0);
        let body = served(refused.expect("refused"));
        assert!(body.get("stamp_margin").is_none(), "{body}");
    }

    /// **A claim near the ceiling is measured with the timestamp the store will
    /// give it.** The boot serializes a rule's `inserted_at` beside the rule, and
    /// a rule about to be written has none yet, so it was measured with `null`
    /// where the boot will carry a full timestamp. A starred rule that fit the
    /// check by the width of a timestamp was then stored over the ceiling.
    ///
    /// The case finds the length at which a starred rule's floor is exactly the
    /// ceiling without the stamp, and over it with the stamp, and asks the check
    /// about a rule of that length: it must refuse. A rule one character shorter
    /// than the first that overflows is accepted, so a check that refused every
    /// rule would not pass.
    #[tokio::test]
    async fn a_rule_is_measured_with_the_timestamp_it_will_be_stored_with() {
        // A stated clock stamps whole seconds, so every stamp renders at one
        // width. The wall clock's fraction drops trailing zeros, which made the
        // rule miss the ceiling by a character on some runs.
        let jojobot = mailbox_handler().on_clock(jojobot_domain::clock::Clock::stating(
            "2026-06-01".parse().expect("a day"),
        ));
        make_bot(&jojobot, "gamma").await;
        let bot = EntityId("bot:gamma".into());
        let budget = jojobot_domain::text::BOOT_ANSWER.budget;
        let starred = |content: String| {
            let mut new = build_new_fact(
                bot.clone(),
                content,
                jojobot.clock().today_in(&jiff::tz::TimeZone::UTC),
            );
            new.fields = [("starred".to_string(), "true".to_string())].into();
            new
        };
        let stamp = widest_stamp(jojobot.clock().now());
        let floor_of = |content: usize, stamped: bool| {
            let new = starred("x".repeat(content));
            let fact = prospective_fact(&new, 1, stamped.then_some(stamp));
            let jojobot = &jojobot;
            let bot = &bot;
            async move {
                jojobot
                    .expected_boot(bot, &[fact], None)
                    .expect("the floor")
                    .total
            }
        };
        // Floors grow one character per character of content, so the length at
        // which the unstamped floor sits exactly on the ceiling follows from one
        // measurement. The stamped floor is a timestamp wider.
        let unstamped_at_one = floor_of(1, false).await;
        let fits_unstamped = 1 + (budget - unstamped_at_one);
        assert_eq!(floor_of(fits_unstamped, false).await, budget);
        assert!(
            floor_of(fits_unstamped, true).await > budget,
            "the stamp is wider than null, so the stamped rule is over"
        );

        let refused = jojobot
            .capture_boot_check(
                &starred("x".repeat(fits_unstamped)),
                &bot,
                &Arc::new(ReadsLeft::default()),
            )
            .await;
        assert!(
            refused.is_some(),
            "a rule that only fits without its timestamp is refused"
        );
        // The positive: a rule short enough to fit with its timestamp is not.
        let stamp_width = floor_of(1, true).await - unstamped_at_one;
        let fits_stamped = fits_unstamped - stamp_width;
        assert!(
            jojobot
                .capture_boot_check(
                    &starred("x".repeat(fits_stamped)),
                    &bot,
                    &Arc::new(ReadsLeft::default())
                )
                .await
                .is_none(),
            "a rule that fits with its timestamp is accepted"
        );
    }

    /// **A claim written with no standing is measured with the standing the
    /// store gives it**, for each of the three provenances. The floor builds the
    /// claim a write would add before the write happens; a standing of its own
    /// choosing measures a claim the store will not serve. The standing is read
    /// off a claim the store really wrote, not off the function the fix calls,
    /// and the sizes are the floors of the two claims at the same stamp.
    /// **Paired** inside the loop: the provenances that already agreed pass
    /// whichever way the floor decides, so the one that did not is the case.
    #[tokio::test]
    async fn a_claim_with_no_standing_is_measured_with_the_standing_it_is_stored_with() {
        use jojobot_domain::memory::{Provenance, Standing};
        let jojobot = mailbox_handler().on_clock(jojobot_domain::clock::Clock::stating(
            "2026-06-01".parse().expect("a day"),
        ));
        make_bot(&jojobot, "gamma").await;
        make_bot(&jojobot, "delta").await;
        let day = jojobot.clock().today_in(&jiff::tz::TimeZone::UTC);
        for (provenance, standing) in [
            (Provenance::Testimony, Standing::Settled),
            (Provenance::Observation, Standing::Settled),
            (Provenance::Inference, Standing::Open),
        ] {
            let mut new = build_new_fact(EntityId("bot:delta".into()), "a claim".to_string(), day);
            new.provenance = provenance;
            // An observation has to name where it was read.
            new.fields = [("read_from".to_string(), "a ledger".to_string())].into();
            assert!(
                new.standing.is_none(),
                "this case is about no standing given"
            );

            let stored = jojobot
                .writes
                .capture(new.clone())
                .await
                .expect("capture ok")
                .written()
                .expect("not blocked");
            assert_eq!(
                stored.standing, standing,
                "the store's own answer for {provenance:?}"
            );

            let ordinal: usize = stored
                .id
                .0
                .trim_start_matches('f')
                .parse()
                .expect("f<number>");
            let measured = prospective_fact(&new, ordinal, stored.inserted_at);
            assert_eq!(
                measured.standing, stored.standing,
                "the floor measures a {provenance:?} claim with the wrong standing"
            );

            let bot = EntityId("bot:gamma".into());
            let floor_of = |fact: jojobot_domain::memory::Fact| {
                let jojobot = &jojobot;
                let bot = &bot;
                async move {
                    jojobot
                        .expected_boot(bot, &[fact], None)
                        .expect("the floor")
                        .total
                }
            };
            assert_eq!(
                floor_of(measured).await,
                floor_of(stored).await,
                "the floor's size for a {provenance:?} claim is not the stored claim's size"
            );
        }
    }
}
