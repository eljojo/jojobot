use crate::memory::testing::resolve_handle;
use crate::testing::*;
mod bot_request_rows;
mod clear_fold;
mod kind_admission;
mod thought_cap_rule;

use super::*;

mod ids;

/// The licence of a write that names `fields`, against `table`.
pub(super) fn refuses_unlicensed_write_by(
    table: &[GuardedKey],
    subject: &EntityId,
    caller: &EntityId,
    fields: &BTreeMap<String, String>,
    lineage: Managers,
) -> Option<MemoryError> {
    let named: Vec<_> = table
        .iter()
        .filter(|rule| fields.contains_key(rule.key))
        .collect();
    refuses_unlicensed(&named, subject, caller, lineage)
}

pub(super) fn refuses_unlicensed_write(
    subject: &EntityId,
    caller: &EntityId,
    fields: &BTreeMap<String, String>,
    lineage: Managers,
) -> Option<MemoryError> {
    refuses_unlicensed_write_by(&GUARDED_KEYS, subject, caller, fields, lineage)
}

/// The licence of a write that moves the thing from `before` to `after`, against `table`.
fn refuses_unlicensed_change_by(
    table: &[GuardedKey],
    subject: &EntityId,
    caller: &EntityId,
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
    lineage: Managers,
) -> Option<MemoryError> {
    let moved = |rule: &&GuardedKey| before.get(rule.key) != after.get(rule.key);
    let moved: Vec<_> = table.iter().filter(moved).collect();
    refuses_unlicensed(&moved, subject, caller, lineage)
}

fn thing(handle: &str, badge: Option<&str>) -> Entity {
    Entity {
        folded_names: Vec::new(),
        id: EntityId(handle.into()),
        kind: EntityId(handle.into()).kind().expect("a test handle"),
        name: handle.into(),
        aliases: Vec::new(),
        source: "the fixture roster".into(),
        crm: None,
        parent: None,
        boot: Boot::OnDemand,
        merged_into: None,
        badge: badge.map(str::to_string),
        archived: None,
    }
}

fn at(s: &str) -> jiff::Timestamp {
    s.parse().expect("a fixed instant")
}

/// **Both of a role object's own fields are caught, and an ordinary field
/// never is.** The positive and the negative in one read: a write naming
/// neither role field has nothing here to refuse. The keys an older build kept
/// on a bot are ordinary now, on any subject.
#[test]
fn refuses_role_fields_catches_both_of_a_roles_fields_and_nothing_else() {
    let role = EntityId("role:dev-dispatch".into());
    let bot = EntityId("bot:gamma".into());
    let holder = crate::session::ROLE_HOLDER.to_string();
    let claimed_at = crate::session::ROLE_CLAIMED_AT.to_string();
    let ordinary = "thought_capacity".to_string();

    let refused = refuses_role_fields(&role, [&holder]);
    assert!(
        matches!(&refused, Some(MemoryError::RoleFieldGuarded { role, key }) if role == "dev-dispatch" && key == &holder),
        "{refused:?}",
    );
    let refused = refuses_role_fields(&role, [&claimed_at]);
    assert!(
        matches!(&refused, Some(MemoryError::RoleFieldGuarded { role, key }) if role == "dev-dispatch" && key == &claimed_at),
        "{refused:?}",
    );
    assert!(refuses_role_fields(&role, [&ordinary]).is_none());
    assert!(refuses_role_fields(&role, std::iter::empty::<&String>()).is_none());

    let old_holder = "role/dev-dispatch/holder".to_string();
    let old_claimed_at = "role/dev-dispatch/claimed_at".to_string();
    assert!(
        refuses_role_fields(&bot, [&old_holder, &old_claimed_at]).is_none(),
        "the keys of the old shape are ordinary on a bot",
    );
}

/// **A role object's holder and claim moment are guarded on the role object,
/// and nowhere else.** The agent key and a watcher's mark are plain keys the
/// line and the watchers write, so they are not caught; a person, or a bot, that
/// carries a field called `holder` is not a role and is not caught either. The
/// negatives are what keep a guard that refused every write on a role from
/// passing the positives.
#[test]
fn a_role_objects_holder_and_moment_are_guarded_on_that_object_alone() {
    let role = EntityId("role:dev-dispatch".into());
    let person = EntityId("person:milhouse".into());
    for key in [crate::session::ROLE_HOLDER, crate::session::ROLE_CLAIMED_AT] {
        let key = key.to_string();
        let refused = refuses_role_fields(&role, [&key]);
        assert!(
            matches!(&refused, Some(MemoryError::RoleFieldGuarded { role, key: k }) if role == "dev-dispatch" && k == &key),
            "{key}: {refused:?}",
        );
        assert!(
            refuses_role_fields(&person, [&key]).is_none(),
            "{key} on a person is an ordinary key",
        );
    }
    for plain in ["agent", "probed_at", "first_seen_empty"] {
        let key = plain.to_string();
        assert!(
            refuses_role_fields(&role, [&key]).is_none(),
            "{plain} is written by the line or a watcher and lands",
        );
    }
}

/// **A fold is served with its manager as the handle that manager answers to,
/// and a fold with no manager is served untouched.** Both stores keep the
/// permanent id under `reports_to`, and the chart is judged in handles, so every
/// chart question goes through this one step. The lookup is the store's own;
/// the step is that the stored value is replaced by what the lookup answers, and
/// that nothing is looked up when there is nothing to look up.
#[test]
fn a_fold_is_served_with_its_manager_as_the_handle_it_answers_to() {
    let fold: BTreeMap<String, String> = [
        (REPORTS_TO.to_string(), "kqde3z".to_string()),
        ("one_liner".to_string(), "keeps the books".to_string()),
    ]
    .into_iter()
    .collect();
    let served = with_manager_served(&fold, |stored| {
        assert_eq!(
            stored.as_str(),
            "kqde3z",
            "the lookup is asked for the stored id"
        );
        EntityId("bot:delta".into())
    });
    assert_eq!(
        served.get(REPORTS_TO).map(String::as_str),
        Some("bot:delta")
    );
    assert_eq!(
        served.get("one_liner"),
        fold.get("one_liner"),
        "every other key is served as it was",
    );

    // **A store that keeps the id behind the mention mark is asked the same
    // question**, so the lookup is never handed a mark it would not find.
    let marked: BTreeMap<String, String> = [(
        REPORTS_TO.to_string(),
        format!("{}kqde3z", crate::memory::mention::MARK),
    )]
    .into_iter()
    .collect();
    let served = with_manager_served(&marked, |stored| {
        assert_eq!(
            stored.as_str(),
            "kqde3z",
            "the mark is taken off before the lookup"
        );
        EntityId("bot:delta".into())
    });
    assert_eq!(
        served.get(REPORTS_TO).map(String::as_str),
        Some("bot:delta")
    );

    let unmanaged: BTreeMap<String, String> =
        [("one_liner".to_string(), "keeps the books".to_string())]
            .into_iter()
            .collect();
    let served = with_manager_served(&unmanaged, |_| panic!("looked up a manager nobody holds"));
    assert_eq!(served, unmanaged);
}

/// **The operator is served as the handle it answers to, like the manager.** A
/// store keeps the id behind the mention mark, and a resend names the handle, so
/// two folds are only comparable once both are served.
#[test]
fn a_fold_is_served_with_its_operator_as_the_handle_it_answers_to() {
    let fold: BTreeMap<String, String> = [
        (
            OPERATOR.to_string(),
            format!("{}kqde3z", crate::memory::mention::MARK),
        ),
        ("one_liner".to_string(), "keeps the books".to_string()),
    ]
    .into_iter()
    .collect();
    let served = with_manager_served(&fold, |stored| {
        assert_eq!(stored.as_str(), "kqde3z", "the mark is taken off first");
        EntityId("person:milhouse".into())
    });
    assert_eq!(
        served.get(OPERATOR).map(String::as_str),
        Some("person:milhouse")
    );
    assert_eq!(served.get("one_liner"), fold.get("one_liner"));
}

/// A built-in key for each relation a key can declare, so the one predicate is
/// held to all three at once. No MCP call can declare one of these: the table
/// is the build's own.
const WHO_MAY: [GuardedKey; 4] = [
    GuardedKey {
        key: "only_itself",
        may: MayWrite::Subject,
    },
    GuardedKey {
        key: "only_another",
        may: MayWrite::DifferentIdentity,
    },
    GuardedKey {
        key: "only_above",
        may: MayWrite::Ancestor,
    },
    GuardedKey {
        key: "head_once_held",
        may: MayWrite::HeadOnceHeld { on: "bot:sigma" },
    },
];

fn handle(text: &str) -> EntityId {
    EntityId(text.into())
}

fn writing(key: &str) -> BTreeMap<String, String> {
    [(key.to_string(), "x".to_string())].into()
}

/// **Who may write a key is the key's own declaration, relative to the thing
/// it is written about.** The subject itself, a different identity, or an
/// ancestor on the reports_to chain: one predicate, three relations, and a
/// write from anyone else is refused. Every relation is asked of both of its
/// answers, since a predicate that always refused, or never did, would pass the
/// half that agrees with it.
#[test]
fn a_key_declares_who_may_write_it_relative_to_its_subject() {
    let bot = handle("bot:sigma");
    let other = handle("bot:delta");
    let manager = handle("bot:gamma");
    let above = lineage(&["bot:gamma"], None, &[]);
    let refused = |key: &str, caller: &EntityId, chain: Option<&Lineage>| {
        refuses_unlicensed_write_by(&WHO_MAY, &bot, caller, &writing(key), chain)
    };

    // The subject itself only.
    assert!(refused("only_itself", &bot, None).is_none());
    assert!(refused("only_itself", &other, None).is_some());
    // A different identity only: the relation the existing ceilings have.
    assert!(refused("only_another", &bot, None).is_some());
    assert!(refused("only_another", &other, None).is_none());
    // An ancestor on the chain only: the subject is not on its own chain, a
    // stranger is not, and a manager is.
    assert!(refused("only_above", &manager, Some(&above)).is_none());
    assert!(refused("only_above", &bot, Some(&above)).is_some());
    assert!(refused("only_above", &other, Some(&above)).is_some());
    // **A chain nobody computed refuses**, so a caller that forgot to read the
    // lineage fails closed rather than letting everybody write.
    assert!(refused("only_above", &manager, None).is_some());
    // A key nobody declared is nobody's business.
    assert!(refused("anything_else", &bot, None).is_none());
}

/// **Anybody writes a head-once-held key while it is unheld, and once it is
/// held only the bot that heads the chart does.** Each answer is asked of both
/// callers, so a predicate that always refused, or never did, would fail one.
/// A lineage nobody read refuses, so a caller that forgot to read it fails
/// closed. Held with nobody heading the chart refuses everybody and the refusal
/// says what makes a head.
#[test]
fn a_head_once_held_key_is_free_while_unheld_and_the_heads_once_held() {
    let bot = handle("bot:sigma");
    let other = handle("bot:delta");
    let holds = ["head_once_held".to_string()].into_iter().collect();
    let unheld = Lineage::default();
    let held = Lineage {
        holds,
        ..Default::default()
    };
    let head = Lineage {
        heads: vec![other.clone()],
        ..held.clone()
    };
    let refused = |caller: &EntityId, chain: Option<&Lineage>| {
        refuses_unlicensed_write_by(&WHO_MAY, &bot, caller, &writing("head_once_held"), chain)
    };
    assert!(refused(&other, Some(&unheld)).is_none(), "unheld is free");
    assert!(
        refused(&other, Some(&held)).is_some(),
        "held, caller no head"
    );
    assert!(refused(&other, Some(&head)).is_none(), "held, caller heads");
    assert!(refused(&other, None).is_some(), "no lineage fails closed");
    let said = refused(&other, Some(&held)).expect("refused").to_string();
    assert!(
        said.contains("chart"),
        "the refusal says what makes a head: {said}"
    );
    // The change twin: the fold moving from unheld to held is free, and from
    // held to anything else is not, whether the key changes or goes.
    let before = BTreeMap::new();
    let after = writing("head_once_held");
    let change =
        |before: &BTreeMap<String, String>, after: &BTreeMap<String, String>, chain: &Lineage| {
            refuses_unlicensed_change_by(&WHO_MAY, &bot, &other, before, after, Some(chain))
        };
    assert!(change(&before, &after, &unheld).is_none());
    assert!(change(&after, &before, &held).is_some(), "taking it off");
    assert!(change(&after, &before, &head).is_none());
    // The merge twin: carrying the key onto a record that holds it.
    let merge = |chain: &Lineage| {
        refuses_merge_carrying_by(
            &WHO_MAY,
            &other,
            &bot,
            &handle("bot:gamma"),
            &after,
            Some(chain),
            None,
        )
    };
    assert!(merge(&unheld).is_none());
    assert!(merge(&held).is_some());
    assert!(merge(&head).is_none());
}

/// **The refusal names who may make the write** (rule 261): the bots above the
/// subject for an ancestor key, never "the operator" — the operator acts
/// through the assistant, which is above every bot that has a chain.
#[test]
fn a_refused_key_write_names_who_may_make_it() {
    let bot = handle("bot:sigma");
    let above = lineage(&["bot:gamma", "bot:omega"], None, &[]);
    let refused =
        refuses_unlicensed_write_by(&WHO_MAY, &bot, &bot, &writing("only_above"), Some(&above))
            .expect("the subject is not above itself");
    let said = refused.to_string();
    for who in ["bot:gamma", "bot:omega"] {
        assert!(said.contains(who), "{who} may write it: {said}");
    }
    assert!(!said.contains("operator"), "{said}");
    // No chain recorded is said, not left to read as an empty list of people.
    let none = refuses_unlicensed_write_by(
        &WHO_MAY,
        &bot,
        &bot,
        &writing("only_above"),
        Some(&lineage(&[], None, &[])),
    )
    .expect("nobody above");
    assert!(none.to_string().contains("no bot"), "{none}");
}

/// **The same predicate judges an edit's fold and a merge**, so a key that
/// rides on a record about one occasion, or arrives folded in from another
/// thing, is held to the same relation as one written plainly.
#[test]
fn a_change_to_the_fold_and_a_merge_are_judged_by_the_same_relation() {
    let bot = handle("bot:sigma");
    let other = handle("bot:delta");
    let before = BTreeMap::new();
    let after = writing("only_another");
    // The fold changed by a write from the subject itself: refused.
    assert!(refuses_unlicensed_change_by(&WHO_MAY, &bot, &bot, &before, &after, None).is_some());
    // …and from a different identity: not.
    assert!(refuses_unlicensed_change_by(&WHO_MAY, &bot, &other, &before, &after, None).is_none());
    // A fold the write leaves equal is not this guard's business.
    assert!(refuses_unlicensed_change_by(&WHO_MAY, &bot, &bot, &after, &after, None).is_none());
    // A merge that carries the key onto the caller's own bot is refused; onto
    // somebody else's it is not.
    let carried = writing("only_another");
    assert!(
        refuses_merge_carrying_by(
            &WHO_MAY,
            &bot,
            &bot,
            &handle("thing:kettle"),
            &carried,
            None,
            None
        )
        .is_some()
    );
    assert!(
        refuses_merge_carrying_by(
            &WHO_MAY,
            &bot,
            &other,
            &handle("thing:kettle"),
            &carried,
            None,
            None
        )
        .is_none()
    );
}

fn lineage(above: &[&str], named: Option<&str>, above_named: &[&str]) -> Lineage {
    Lineage {
        above: above.iter().map(|h| handle(h)).collect(),
        named: named.map(handle),
        above_named: above_named.iter().map(|h| handle(h)).collect(),
        ..Default::default()
    }
}

fn reporting_to(manager: &str) -> BTreeMap<String, String> {
    [(REPORTS_TO.to_string(), manager.to_string())].into()
}

/// **A NEW bot is placed by the manager it names or a bot above that one, and
/// an existing bot with no manager only by the assistant.** The same lineage
/// answers differently when the write creates the bot: creating grants no
/// mailbox, adopting does. Paired in one read, so a rule that refused every
/// creation, or one that let anybody adopt, would not pass.
#[test]
fn a_creation_is_placed_by_the_manager_it_names_and_an_adoption_only_by_the_assistant() {
    let new_bot = handle("bot:alpha");
    let creating = Lineage {
        creating: true,
        ..lineage(&[], Some("bot:omega"), &["bot:beta"])
    };
    for placer in ["bot:omega", "bot:beta"] {
        assert!(
            refuses_unlicensed_write(
                &new_bot,
                &handle(placer),
                &reporting_to("bot:omega"),
                Some(&creating)
            )
            .is_none(),
            "{placer} may create the bot under omega"
        );
    }
    let refused = refuses_unlicensed_write(
        &new_bot,
        &handle("bot:gamma"),
        &reporting_to("bot:omega"),
        Some(&creating),
    )
    .expect("a bot outside the named manager's line creates nothing under it");
    assert!(
        matches!(
            &refused,
            MemoryError::KeyNotYours { allowed, key, .. }
                if allowed == &vec!["bot:omega".to_string(), "bot:beta".to_string()]
                    && key == REPORTS_TO
        ),
        "{refused:?}"
    );

    let adopting = lineage(&[], Some("bot:omega"), &["bot:beta"]);
    for placer in ["bot:omega", "bot:beta"] {
        assert!(
            refuses_unlicensed_write(
                &new_bot,
                &handle(placer),
                &reporting_to("bot:omega"),
                Some(&adopting)
            )
            .is_some(),
            "{placer} may not adopt an existing bot with no manager"
        );
    }
    assert!(
        refuses_unlicensed_write(
            &new_bot,
            &handle("bot:assistant"),
            &reporting_to("bot:omega"),
            Some(&adopting)
        )
        .is_none(),
        "the assistant adopts it"
    );
}

/// **A bot cannot be put under one of its own reports, whoever asks.** The
/// assistant is at the top of the chain and has no manager, so naming a bot
/// below it as its manager would invert the chart. Written before the rule,
/// and refused for the named bot, for the assistant itself and for a bot
/// naming itself.
#[test]
fn a_write_that_puts_a_bot_under_its_own_report_is_refused_whoever_asks() {
    let top = handle("bot:assistant");
    let line = handle("bot:sigma");
    // The cycle is refused before the caller's adoption licence is checked.
    let inverted = lineage(&[], Some("bot:sigma"), &["bot:assistant"]);
    for caller in [&line, &top] {
        let refused =
            refuses_unlicensed_write(&top, caller, &reporting_to("bot:sigma"), Some(&inverted))
                .expect("the chart cannot be inverted");
        assert!(
            matches!(refused, MemoryError::ChartCycle { .. }),
            "{caller}: {refused:?}"
        );
    }
    // A bot cannot be its own manager.
    let itself = lineage(&[], Some("bot:sigma"), &[]);
    assert!(matches!(
        refuses_unlicensed_write(&line, &line, &reporting_to("bot:sigma"), Some(&itself)),
        Some(MemoryError::ChartCycle { .. })
    ));
}

/// **The head of a chart places itself, and no other bot places it.** A thing
/// with no manager and reports of its own gets a manager from nobody but
/// itself: not the bot named, not a bot above that one. The cycle check cannot
/// see this, because neither side has a chain. The refusal names the head as the
/// one who may. Paired with the leaf, or a rule that refused every adoption
/// would pass: the assistant still adopts an unmanaged leaf. A merge that
/// would give the head a manager follows the same rule.
#[test]
fn the_head_of_a_chart_places_itself() {
    let omega = handle("bot:omega");
    let alpha = handle("bot:alpha");
    let head = Lineage {
        has_reports: true,
        ..lineage(&[], Some("bot:omega"), &[])
    };
    for caller in [&omega, &handle("bot:beta")] {
        let refused =
            refuses_unlicensed_write(&alpha, caller, &reporting_to("bot:omega"), Some(&head))
                .expect("no other bot places the head of a chart");
        assert!(
            matches!(
                &refused,
                MemoryError::KeyNotYours { allowed, key, .. }
                    if allowed == &vec![alpha.to_string()] && key == REPORTS_TO
            ),
            "{caller}: {refused:?}"
        );
    }
    assert!(
        refuses_unlicensed_write(&alpha, &alpha, &reporting_to("bot:omega"), Some(&head)).is_none(),
        "the head places itself"
    );
    let leaf = lineage(&[], Some("bot:omega"), &[]);
    assert!(
        refuses_unlicensed_write(
            &handle("bot:gamma"),
            &handle(ASSISTANT),
            &reporting_to("bot:omega"),
            Some(&leaf)
        )
        .is_none(),
        "the assistant adopts a thing with no reports"
    );

    // A merge that would carry a manager onto the head: refused for a stranger,
    // naming the head, and allowed for the head itself.
    let carried = reporting_to("bot:omega");
    let twin = handle("bot:gamma");
    let refused = refuses_merge_carrying(&omega, &alpha, &twin, &carried, Some(&head), None)
        .expect("a stranger cannot place the head by merging");
    assert!(
        matches!(
            &refused,
            MemoryError::MergeCarriesGuardedKeys { allowed, .. }
                if allowed == &vec![alpha.to_string()]
        ),
        "{refused:?}"
    );
    assert!(
        refuses_merge_carrying(&alpha, &alpha, &twin, &carried, Some(&head), None).is_none(),
        "the head may merge a manager onto itself"
    );
}

/// **A refusal never names a bot it would refuse.** The assistant is exempt
/// from the writers' rule on a record ceiling, so a refusal of one names it.
/// A thing still does not set its own ceiling, so a record ceiling refused on
/// the assistant itself does not name the assistant. Paired with a thread,
/// where the same writers and the same caller name it.
#[test]
fn a_record_ceiling_refused_on_the_assistant_does_not_name_it() {
    let caller = handle("bot:marge");
    let lineage = Lineage {
        writers: vec![caller.clone()],
        ..Lineage::default()
    };
    let after = BTreeMap::from([(capacity::RECORD_CAPACITY.to_string(), "3".to_string())]);
    let allowed = |subject: &str| match refuses_unlicensed_change_by(
        &GUARDED_KEYS,
        &handle(subject),
        &caller,
        &BTreeMap::new(),
        &after,
        Some(&lineage),
    ) {
        Some(MemoryError::KeyNotYours { allowed, .. }) => allowed,
        other => panic!("{subject}: a writer may not set the number: {other:?}"),
    };
    assert_eq!(allowed("thread:milhouse-moves"), vec!["bot:assistant"]);
    assert!(allowed("bot:assistant").is_empty());
}

/// **Only the assistant adopts; only a managed bot's chain moves it.** Both
/// halves have permitted and refused callers.
#[test]
fn a_first_manager_is_adopted_and_a_changed_one_stays_with_the_chain() {
    let orphan = handle("bot:sigma");
    let named = "bot:gamma";
    let adopts = |caller: &str, above_named: &[&str]| {
        refuses_unlicensed_write(
            &orphan,
            &handle(caller),
            &reporting_to(named),
            Some(&lineage(&[], Some(named), above_named)),
        )
    };
    // Neither the named manager nor its non-head superior can adopt.
    assert!(adopts(ASSISTANT, &[]).is_none());
    assert!(adopts("bot:gamma", &["bot:omega"]).is_some());
    assert!(adopts("bot:omega", &["bot:omega"]).is_some());
    // A stranger, and the orphan naming its own boss, are refused.
    assert!(adopts("bot:delta", &["bot:omega"]).is_some());
    assert!(adopts("bot:sigma", &["bot:omega"]).is_some());

    // With a manager already, only the chain changes it.
    let managed = |caller: &str| {
        refuses_unlicensed_write(
            &orphan,
            &handle(caller),
            &reporting_to(named),
            Some(&lineage(&["bot:rho", "bot:omega"], Some(named), &[])),
        )
    };
    assert!(managed("bot:rho").is_none());
    assert!(managed("bot:omega").is_none());
    // The bot being named is not on the chain, so it cannot take a report
    // away from its manager; and a stranger cannot either.
    assert!(managed("bot:gamma").is_some());
    assert!(managed("bot:delta").is_some());
    assert!(managed("bot:sigma").is_some());

    // Clearing the key is a change to the chart too.
    let cleared = |caller: &str| {
        refuses_unlicensed_write(
            &orphan,
            &handle(caller),
            &BTreeMap::from([(REPORTS_TO.to_string(), String::new())]),
            Some(&lineage(&["bot:rho"], None, &[])),
        )
    };
    assert!(cleared("bot:rho").is_none());
    assert!(cleared("bot:delta").is_some());
}

/// **The refusal names the bots that may make the write**, never "the
/// operator": the operator acts through the assistant, which is above every bot
/// that has a chain.
#[test]
fn a_refused_chart_write_names_the_bots_that_may_make_it() {
    let orphan = handle("bot:sigma");
    let stranger = handle("bot:delta");
    // A bot with a manager: its chain.
    let said = refuses_unlicensed_write(
        &orphan,
        &stranger,
        &reporting_to("bot:gamma"),
        Some(&lineage(&["bot:rho", "bot:omega"], Some("bot:gamma"), &[])),
    )
    .expect("a stranger may not change it")
    .to_string();
    for who in ["bot:rho", "bot:omega"] {
        assert!(said.contains(who), "{who} may: {said}");
    }
    // A bot without one: only the operator's assistant.
    let said = refuses_unlicensed_write(
        &orphan,
        &stranger,
        &reporting_to("bot:gamma"),
        Some(&lineage(&[], Some("bot:gamma"), &["bot:omega"])),
    )
    .expect("a stranger may not adopt")
    .to_string();
    assert!(said.contains(ASSISTANT), "{said}");
    assert!(!said.contains("bot:gamma"), "{said}");
    assert!(!said.contains("bot:omega"), "{said}");
    assert!(!said.contains("operator"), "{said}");
}

/// **A walk up the chart stops where a chart can stop**: at a bot with no
/// manager, at a value that is no handle, at a loop and at the depth bound. A
/// chart that looped, or ran for ever, would hang the write that asks. Every
/// stop is paired with a walk that does continue, since a walk that always
/// stopped at once would pass the stops alone.
#[test]
fn a_walk_up_the_chart_stops_at_the_top_a_loop_a_non_handle_and_the_depth_bound() {
    // Reading a handle needs the kinds a booted store loads.
    let walk = |start: &str, managers: &dyn Fn(&str) -> Option<String>| {
        let mut walk = ChainWalk::from(&handle(start));
        let mut reads = 0;
        while let Some(at) = walk.at().cloned() {
            // A walk that never stops must fail here and not hang the suite.
            reads += 1;
            assert!(reads < 10 * MAX_CHAIN, "the walk does not stop");
            walk.step(managers(at.as_str()).as_deref());
        }
        walk.above()
    };
    // A chain that continues: a to b to c, and c has none.
    let above = walk("bot:delta", &|at| match at {
        "bot:delta" => Some("bot:gamma".into()),
        "bot:gamma" => Some("bot:omega".into()),
        _ => None,
    });
    assert_eq!(above, vec![handle("bot:gamma"), handle("bot:omega")]);
    // A loop: a to b to a stops at b, and the start is not its own manager.
    let looped = walk("bot:delta", &|at| match at {
        "bot:delta" => Some("bot:gamma".into()),
        _ => Some("bot:delta".into()),
    });
    assert_eq!(looped, vec![handle("bot:gamma")]);
    // A value that is no handle ends the walk without a manager.
    let prose = walk("bot:delta", &|_| Some("whoever is free".into()));
    assert!(prose.is_empty(), "{prose:?}");
    // A chart longer than the bound stops at it.
    let endless = walk("bot:delta", &|at| {
        let n: usize = at
            .rsplit('-')
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        // Built at run time: the roster scan reads only handles in the source.
        let slug = format!("link-{}", n + 1);
        Some(format!("bot:{slug}"))
    });
    assert!(endless.len() <= MAX_CHAIN + 1, "{}", endless.len());
    assert!(endless.len() > 1);
}

/// **The keys a bot cannot write about itself are declarations in the one
/// table.** Four are different-identity keys. A room's capacity and how long its
/// thoughts may go untouched are the same on a bot and reach the bots above the
/// writers on a thread.
#[test]
fn the_ceilings_a_bot_does_not_write_about_itself_are_declared_in_the_one_table() {
    for key in [
        THOUGHT_BODY_CAP,
        RULE_SEATS,
        CLAIMS_ROLE,
        crate::session::role_agent::REQUIRES_AGENT,
    ] {
        let rule = GUARDED_KEYS
            .iter()
            .find(|rule| rule.key == key)
            .unwrap_or_else(|| panic!("{key} is declared"));
        assert_eq!(rule.may, MayWrite::DifferentIdentity, "{key}");
    }
    // The two keys a thread's writers are bound by.
    for key in [
        THOUGHT_CAPACITY,
        THOUGHT_AGES_AFTER_RUNS,
        capacity::RECORD_CAPACITY,
    ] {
        let rule = GUARDED_KEYS
            .iter()
            .find(|rule| rule.key == key)
            .unwrap_or_else(|| panic!("{key} is declared"));
        assert_eq!(rule.may, MayWrite::WritersSuperior, "{key}");
    }
    // …and the chart's own key is the one superior-only key beside them.
    let chart = GUARDED_KEYS
        .iter()
        .find(|rule| rule.key == REPORTS_TO)
        .expect("reports_to is declared");
    assert_eq!(chart.may, MayWrite::Superior);
    // …and the operator's key is the one head-once-held key. The spelling is
    // stored in a fields bag and nothing outside this process declares it, so
    // it is pinned as a literal.
    let operator = GUARDED_KEYS
        .iter()
        .find(|rule| rule.key == "operator")
        .expect("operator is declared");
    assert_eq!(
        operator.may,
        MayWrite::HeadOnceHeld {
            on: "topic:instance"
        }
    );
    assert_eq!(OPERATOR, "operator");
    assert_eq!(INSTANCE_RECORD, "topic:instance");
    let posters = GUARDED_KEYS
        .iter()
        .find(|rule| rule.key == "operator_posters")
        .unwrap();
    assert_eq!(
        posters.may,
        MayWrite::Head {
            on: "topic:instance"
        }
    );
    assert_eq!(OPERATOR_POSTERS, "operator_posters");
    assert_eq!(GUARDED_KEYS.len(), 20);
}

/// **The assistant is exempt from the writers' rule on a record ceiling, and
/// from nothing else.** A bot that is one of the writers is refused, a bot above
/// the writers is not, and the assistant is not either way; the assistant still
/// does not set a ceiling on itself. The thread's own half of the exemption, the
/// thought writers, is held by a story: a handle's kind is read from the loaded
/// set, which a unit case does not load. The literal is the shipped handle.
#[test]
fn the_assistant_is_exempt_from_the_writers_rule_on_a_record_ceiling_only() {
    assert_eq!(ASSISTANT, "bot:assistant");
    assert!(is_the_assistant(&handle("bot:assistant")));
    assert!(!is_the_assistant(&handle("bot:sigma")));
    let writes =
        |key: &str| -> BTreeMap<String, String> { [(key.to_string(), "9".to_string())].into() };
    let with_writers = Lineage {
        writers: vec![handle("bot:assistant"), handle("bot:sigma")],
        above_writers: vec![handle("bot:patty")],
        ..Default::default()
    };
    let subject = handle("topic:marge-baking");
    let asks = |caller: &str, subject: &EntityId| {
        refuses_unlicensed_write(
            subject,
            &handle(caller),
            &writes(capacity::RECORD_CAPACITY),
            Some(&with_writers),
        )
    };
    assert!(asks("bot:assistant", &subject).is_none());
    assert!(asks("bot:patty", &subject).is_none());
    assert!(asks("bot:sigma", &subject).is_some());
    // And nothing sets a ceiling on itself.
    assert!(asks("bot:assistant", &handle("bot:assistant")).is_some());
}

/// **A merge that carries a record ceiling onto a thing with writers is refused
/// by the real guard, and the refusal is structure.** The error is the one
/// `refuses_merge_carrying` builds, not one written by hand: it names both
/// handles and the key, says the relation is the writers', and lists the bots
/// above them. The pair: a bot above the writers is let through.
#[test]
fn a_real_merge_carrying_a_ceiling_is_refused_for_the_writers_with_who_may() {
    let survivor = handle("topic:marge-baking");
    let duplicate = handle("topic:milhouse-moves");
    let carried: BTreeMap<String, String> =
        [(capacity::RECORD_CAPACITY.to_string(), "9".to_string())].into();
    let with_writers = Lineage {
        writers: vec![handle("bot:sigma")],
        above_writers: vec![handle("bot:patty"), handle("bot:sigma")],
        ..Default::default()
    };
    let refused = refuses_merge_carrying(
        &handle("bot:sigma"),
        &survivor,
        &duplicate,
        &carried,
        Some(&with_writers),
        None,
    )
    .expect("a writer cannot raise the ceiling by merging");
    assert!(
        matches!(
            &refused,
            MemoryError::MergeCarriesGuardedKeys { duplicate: d, survivor: s, keys, may, allowed, .. }
                if d == duplicate.as_str()
                    && s == survivor.as_str()
                    && &**keys == capacity::RECORD_CAPACITY
                    && *may == MayWrite::WritersSuperior
                    && allowed == &vec!["bot:patty".to_string(), "bot:assistant".to_string()]
        ),
        "{refused:?}"
    );
    assert!(
        refuses_merge_carrying(
            &handle("bot:patty"),
            &survivor,
            &duplicate,
            &carried,
            Some(&with_writers),
            None,
        )
        .is_none(),
        "a bot above the writers makes the merge"
    );
}

/// **The refusal says a clear opens exactly when the clear is licensed.** The
/// clear is asked of the duplicate with the lineage read around it: a caller who
/// is not one of the duplicate's writers is told the route, and a caller who is
/// one is not.
#[test]
fn a_merge_refusal_names_a_clear_only_when_the_duplicates_lineage_licenses_it() {
    let survivor = handle("thread:alpha");
    let duplicate = handle("thread:beta");
    let carried: BTreeMap<String, String> =
        [(capacity::RECORD_CAPACITY.to_string(), "9".to_string())].into();
    let survivors = Lineage {
        writers: vec![handle("bot:sigma")],
        above_writers: vec![handle("bot:patty")],
        ..Default::default()
    };
    let opens = |duplicates: &Lineage| match refuses_merge_carrying(
        &handle("bot:sigma"),
        &survivor,
        &duplicate,
        &carried,
        Some(&survivors),
        Some(duplicates),
    )
    .expect("a writer of the survivor cannot raise its ceiling by merging")
    {
        MemoryError::MergeCarriesGuardedKeys { clear_opens, .. } => clear_opens,
        other => panic!("a different refusal: {other:?}"),
    };
    let no_writers_there = Lineage::default();
    let sigma_writes_there = Lineage {
        writers: vec![handle("bot:sigma")],
        above_writers: vec![handle("bot:patty")],
        ..Default::default()
    };
    assert!(
        opens(&no_writers_there),
        "nobody writes there, so the clear opens"
    );
    assert!(
        !opens(&sigma_writes_there),
        "sigma writes there, so the clear is refused to sigma and is not named"
    );
}

/// **A thing that was folded into another is not browsable, as one that was
/// archived is not**, and a live thing is. The handle of the folded one still
/// answers when it is asked for by name; a broad read just does not list it.
#[test]
fn a_folded_or_archived_entity_is_not_browsable_and_a_live_one_is() {
    let entity = |merged_into: Option<&str>, archived: bool| Entity {
        folded_names: Vec::new(),
        id: EntityId("thing:contract-thought-pointer-v1".into()),
        kind: EntityKind::THING,
        name: "Husk".into(),
        aliases: Vec::new(),
        source: "user-named".into(),
        crm: None,
        parent: None,
        boot: Boot::OnDemand,
        merged_into: merged_into.map(|h| EntityId(h.into())),
        badge: None,
        archived: archived.then(|| Archived {
            reason: "retired".into(),
            at: jiff::Timestamp::UNIX_EPOCH,
        }),
    };
    assert!(entity(None, false).browsable(), "a live thing is listed");
    assert!(
        !entity(Some("thing:contract-thought-pointer-v2"), false).browsable(),
        "a folded thing is not a thing any more"
    );
    assert!(!entity(None, true).browsable(), "an archived thing is out");
}

/// **The cutoff counts back the number of runs it is given**, not a fixed
/// twenty: three runs age on a setting of three and answer the oldest of them,
/// and the same three runs answer nothing on the default.
/// 🚨 **Fewer runs than the threshold asks no question at all** — a
/// true absence looks exactly like this: `None`, not a cutoff computed
/// from whatever runs do exist. A cutoff answered from too few runs
/// would age a thought no bot has had the chance to even reach.
/// **Exactly the threshold answers the oldest of them** — the run that,
/// counting back from today, is the [`AGES_AFTER_RUNS`]th.
/// 🚨 **More than the threshold answers the Nth-newest, never the
/// oldest of all of them** — extra runs beyond the window do not push
/// the cutoff back further, or a bot that has run for years would never
/// age anything.
#[test]
fn aging_cutoff_counts_threshold_runs_and_answers_the_nth_newest() {
    for (count, threshold, month, repeated, expected) in [
        (3, 3, 4, false, Some(0)),
        (3, 2, 4, false, Some(1)),
        (3, AGES_AFTER_RUNS, 4, false, None),
        (AGES_AFTER_RUNS - 1, AGES_AFTER_RUNS, 1, true, None),
        (AGES_AFTER_RUNS, AGES_AFTER_RUNS, 1, false, Some(0)),
        (AGES_AFTER_RUNS + 5, AGES_AFTER_RUNS, 2, false, Some(5)),
    ] {
        let stamp = |day| at(&format!("2026-{month:02}-{day:02}T00:00:00Z"));
        let starts: Vec<jiff::Timestamp> = (0..count)
            .map(|i| stamp(if repeated { 1 } else { i + 1 }))
            .collect();
        let cutoff = aging_cutoff(&starts, threshold);
        assert_eq!(cutoff, expected.map(|i| starts[i]), "{starts:?}");
        if count > AGES_AFTER_RUNS {
            assert_ne!(cutoff, Some(starts[0]), "{starts:?}");
        }
    }
}

/// **A setting that is not a whole number above zero reads as no setting**,
/// so a mistyped value never ages every thought at once. A good one is read as
/// written, trimmed.
#[test]
fn the_ageing_setting_reads_a_good_value_and_falls_back_on_a_bad_one() {
    let fold = |value: Option<&str>| -> BTreeMap<String, String> {
        value
            .map(|v| ("thought_ages_after_runs".to_string(), v.to_string()))
            .into_iter()
            .collect()
    };
    assert_eq!(ages_after_runs_of(&fold(Some("3"))), 3);
    assert_eq!(ages_after_runs_of(&fold(Some(" 7 "))), 7);
    assert_eq!(ages_after_runs_of(&fold(None)), AGES_AFTER_RUNS);
    for bad in ["0", "", "soon", "-2", "2.5"] {
        assert_eq!(
            ages_after_runs_of(&fold(Some(bad))),
            AGES_AFTER_RUNS,
            "{bad:?} is not a setting"
        );
    }
}

/// **The ageing setting is a key beside the capacity it is read with, and it is
/// written the way the capacity is.** Pinned by its stored spelling, which
/// nothing outside this process declares.
#[test]
fn the_ageing_setting_is_written_the_way_the_capacity_is() {
    let rule = GUARDED_KEYS
        .iter()
        .find(|rule| rule.key == "thought_ages_after_runs")
        .expect("thought_ages_after_runs is declared");
    assert_eq!(rule.may, MayWrite::WritersSuperior);
}

fn thought(id: &str, pointer: &str) -> Fact {
    build_fact(
        FactId(id.into()),
        EntityId("bot:contract-thought-capacity".into()),
        format!("a thought pointing at {pointer}"),
        Date::constant(2026, 1, 1),
    )
    .with_edge(Some(Edge::new(
        EdgeShape::Connection,
        EntityId(pointer.into()),
    )))
}

/// 🚨 **A room is counted once, and "over" means over the ceiling, not at it.**
/// A room that holds exactly its capacity is full and within it. A quiet thought
/// is outside the count whatever else is true of the room. Paired: the same room
/// counted with and without a cutoff gives different live counts, so a counter
/// that ignored ageing would fail the first half.
#[test]
fn a_room_is_over_only_past_its_capacity_and_a_quiet_thought_is_outside_the_count() {
    let cutoff = at("2026-03-10T00:00:00Z");
    let old = thought("f1", "thing:contract-thought-pointer-v1");
    let live_a = thought("f2", "thing:contract-thought-pointer-v2");
    let live_b = thought("f3", "thing:contract-thought-pointer-v3");
    let touched = std::collections::HashMap::from([
        (old.id.clone(), at("2026-03-09T00:00:00Z")),
        (live_a.id.clone(), at("2026-03-11T00:00:00Z")),
        (live_b.id.clone(), at("2026-03-11T00:00:00Z")),
    ]);
    let room = vec![old.clone(), live_a.clone(), live_b.clone()];

    // Two live of two: full, not over; the old one is outside the count.
    let counted = count_room(room.clone(), &touched, Some(cutoff), 2);
    assert_eq!(counted.live.len(), 2);
    assert_eq!(counted.aged_out.len(), 1);
    assert!(!counted.over(), "a room at its ceiling is not over it");
    assert!(counted.worth_a_block(), "a quiet thought is worth saying");

    // With no cutoff nothing is quiet, and the same three thoughts are over two.
    let nothing_quiet = count_room(room.clone(), &touched, None, 2);
    assert_eq!(nothing_quiet.live.len(), 3);
    assert!(nothing_quiet.over());
    assert!(
        nothing_quiet.worth_a_block(),
        "an over room is worth saying"
    );

    // A room that is neither has nothing to say.
    let plain = count_room(vec![live_a, live_b], &touched, Some(cutoff), 3);
    assert!(!plain.over());
    assert!(!plain.worth_a_block());
}

/// **One predicate says a thought is quiet**, and the boundary is part of it:
/// touched before the cutoff is quiet, touched at the cutoff is not. A thought
/// with no recorded touch, or a room with no cutoff, is never quiet.
#[test]
fn is_quiet_is_true_only_for_a_touch_before_a_cutoff() {
    let cutoff = at("2026-03-10T00:00:00Z");
    assert!(is_quiet(Some(at("2026-03-09T23:59:59Z")), Some(cutoff)));
    assert!(!is_quiet(Some(cutoff), Some(cutoff)));
    assert!(!is_quiet(None, Some(cutoff)));
    assert!(!is_quiet(Some(at("2020-01-01T00:00:00Z")), None));
}

/// **A room is full for a thought that joins it when its live count reaches the
/// ceiling, and over its ceiling only when it passes it.** The two differ by one,
/// and a quiet thought counts toward neither.
#[test]
fn a_room_is_full_at_its_ceiling_and_over_only_past_it() {
    let cutoff = at("2026-03-10T00:00:00Z");
    let live = thought("f1", "thing:contract-thought-pointer-v1");
    let quiet = thought("f2", "thing:contract-thought-pointer-v2");
    let touched = std::collections::HashMap::from([(quiet.id.clone(), at("2026-03-01T00:00:00Z"))]);
    let room = vec![live, quiet];
    let one_of_two = count_room(room.clone(), &touched, Some(cutoff), 2);
    assert!(
        !one_of_two.full(),
        "a quiet thought fills no slot: {one_of_two:?}"
    );
    let at_ceiling = count_room(room.clone(), &touched, Some(cutoff), 1);
    assert!(at_ceiling.full() && !at_ceiling.over(), "{at_ceiling:?}");
    let over = count_room(room, &std::collections::HashMap::new(), None, 1);
    assert!(over.full() && over.over(), "{over:?}");
}

/// 🚨 **A thought touched before the cutoff is aged out, and one touched
/// at or after it stays live** — the boundary itself counts as live, so
/// a run that touches something in its own window never ages it.
#[test]
fn split_by_age_separates_on_the_cutoff_boundary() {
    let cutoff = at("2026-03-10T00:00:00Z");
    let old = thought("f1", "thing:contract-thought-pointer-v1");
    let boundary = thought("f2", "thing:contract-thought-pointer-v2");
    let touched = std::collections::HashMap::from([
        (old.id.clone(), at("2026-03-09T23:59:59Z")),
        (boundary.id.clone(), cutoff),
    ]);
    let split = split_by_age(vec![old.clone(), boundary.clone()], &touched, Some(cutoff));
    assert_eq!(split.aged_out, vec![old], "{split:?}");
    assert_eq!(split.live, vec![boundary], "{split:?}");
}

/// 🚨 **A thought nobody ever recorded a touch for is never aged** —
/// absence in `touched` is not evidence of age, and treating it as one
/// would age exactly the rows a write predating this feature left
/// behind.
#[test]
fn a_thought_with_no_recorded_touch_stays_live() {
    let cutoff = at("2026-03-10T00:00:00Z");
    let untouched = thought("f1", "thing:contract-thought-pointer-v1");
    let split = split_by_age(
        vec![untouched.clone()],
        &std::collections::HashMap::new(),
        Some(cutoff),
    );
    assert_eq!(split.live, vec![untouched], "{split:?}");
    assert!(split.aged_out.is_empty(), "{split:?}");
}

/// **No cutoff ages nothing at all** — the shape every caller gets
/// before a bot has run enough times to ask the question.
#[test]
fn no_cutoff_ages_nothing() {
    let f = thought("f1", "thing:contract-thought-pointer-v1");
    let touched = std::collections::HashMap::from([(f.id.clone(), at("2020-01-01T00:00:00Z"))]);
    let split = split_by_age(vec![f.clone()], &touched, None);
    assert_eq!(split.live, vec![f]);
    assert!(split.aged_out.is_empty());
}

/// 🚨 **A refusal names the way forward.** `validate_field` backs a
/// name, a source, an alias, a crm value and an archive reason — one
/// shared shape, so one case here covers every caller of it. A caller
/// told only "too long" has no idea what "fixed" means.
#[test]
fn a_frontmatter_field_past_the_limit_is_told_the_limit() {
    assert!(validate_field("name", &"x".repeat(200)).is_ok());
    let refused = validate_field("name", &"x".repeat(201)).expect_err("and it is capped");
    let said = refused.to_string();
    assert!(
        said.contains("200"),
        "the refusal must name the limit a caller has to write under: {said}"
    );
}

/// 🚨 **Both halves of a stale handle, in one case**: a rename it survives,
/// and a handle that never existed, which must stay a miss.
///
/// A resolver that answered every handle would pass on the first half
/// alone; one that answered none would pass on the second.
#[test]
fn resolve_handle_follows_a_rename_and_a_never_existed_handle_still_misses() {
    let survivor = thing("person:milhouse-2", Some("k7h2mn"));
    let known = [survivor.clone()];
    let former = [FormerHandle {
        former: EntityId("person:milhouse".into()),
        badge: "k7h2mn".into(),
        changed_at: Date::constant(2026, 3, 1),
    }];

    assert_eq!(
        resolve_handle(&EntityId("person:milhouse".into()), &known, &former),
        Some(&survivor),
        "a handle that renamed must still resolve to whoever wears its badge now",
    );
    assert_eq!(
        resolve_handle(&EntityId("person:contract-zzz".into()), &known, &former),
        None,
        "a handle nothing ever answered to must stay a miss",
    );
}

/// One write of a key, at the place in that key's history it took.
fn wrote(key: &str, ordinal: u64, value: Option<&str>) -> KeyWrite {
    KeyWrite {
        removed: false,
        recorded_by: None,
        writer: None,
        run: None,
        provenance: Provenance::Inference,
        standing: Standing::Open,
        note: None,
        key: key.to_string(),
        ordinal,
        value: value.map(str::to_string),
        fact: FactId("f1".into()),
        status: FactStatus::Active,
        written_at: None,
    }
}

/// One write of a key that the store took in at `at`.
fn wrote_at(key: &str, ordinal: u64, value: Option<&str>, at: &str) -> KeyWrite {
    KeyWrite {
        removed: false,
        written_at: Some(at.parse().expect("a moment")),
        ..wrote(key, ordinal, value)
    }
}

/// **A key's age is the moment of the write that holds its value now.**
///
/// A key rewritten later carries the later moment and a key left alone carries
/// the first. A key taken off carries none, a counter is held by its newest
/// write, a key held by a write nobody stamped carries none rather than an older
/// moment, and a write inside a record that is no longer active is passed over
/// exactly as the value fold passes it over.
#[test]
fn a_keys_age_is_the_moment_of_the_write_that_holds_its_value() {
    let counter = types::DeclaredType::new("tally", vec![types::Field::summing("visits")]);
    let mut retracted = wrote_at("weight", 2, Some("12"), "2026-10-05T09:00:00Z");
    retracted.status = FactStatus::Archived;
    let writes = vec![
        wrote_at("colour", 1, Some("red"), "2026-08-03T12:00:00Z"),
        wrote_at("weight", 1, Some("10"), "2026-08-03T12:00:00Z"),
        retracted,
        wrote_at("size", 1, Some("big"), "2026-08-03T12:00:00Z"),
        wrote_at("size", 2, Some("small"), "2026-10-05T09:00:00Z"),
        wrote_at("gone", 1, Some("x"), "2026-08-03T12:00:00Z"),
        wrote_at("gone", 2, None, "2026-10-05T09:00:00Z"),
        wrote("unstamped", 1, Some("old")),
        wrote_at("visits", 1, Some("2"), "2026-08-03T12:00:00Z"),
        wrote_at("visits", 2, Some("3"), "2026-10-05T09:00:00Z"),
        wrote_at("restamped", 1, Some("first"), "2026-08-03T12:00:00Z"),
        wrote("restamped", 2, Some("second")),
    ];
    let declared = [counter];
    let ages = folded_ages(&writes, &declared);
    let at = |text: &str| -> jiff::Timestamp { text.parse().expect("a moment") };

    assert_eq!(ages["colour"], at("2026-08-03T12:00:00Z"), "left alone");
    assert_eq!(ages["size"], at("2026-10-05T09:00:00Z"), "rewritten later");
    assert_eq!(
        ages["weight"],
        at("2026-08-03T12:00:00Z"),
        "the retracted write is passed over, so the first holds it"
    );
    assert_eq!(
        ages["visits"],
        at("2026-10-05T09:00:00Z"),
        "a counter's newest"
    );
    assert!(!ages.contains_key("gone"), "a key taken off has no age");
    assert!(
        !ages.contains_key("unstamped"),
        "a write nobody stamped gives no day"
    );
    assert!(
        !ages.contains_key("restamped"),
        "the holding write is unstamped, so an older stamp is not borrowed: {ages:?}"
    );
    // The keys with an age are held keys, no more and no fewer than the ones
    // whose holding write was stamped.
    let held = folded_fields(&writes, &declared);
    for key in ages.keys() {
        assert!(held.contains_key(key), "{key} has an age and no value");
    }
}

/// **A field key has a length, and the domain is what says so.**
///
/// The column holding a key is 191 characters and a caller can write more,
/// so without a limit here the store is the thing deciding where a key
/// stops working: a short key round-trips and a long one comes back as a
/// store failure, which is a caller mistake wearing a broken-server answer
/// (rules 9 and 68).
///
/// **Both ends in one case.** A limit that refused everything would pass a
/// check that only sent the long key, and a limit that refused nothing
/// would pass a check that only sent the short one. The refusal has to say
/// the number, because a caller that cannot read the limit off the answer
/// finds it by bisection.
#[test]
fn a_field_key_is_bounded_by_the_domain_and_the_refusal_says_the_bound() {
    let at_the_limit = BTreeMap::from([("k".repeat(MAX_KEY_CHARS), "value".to_string())]);
    validate_fields(&at_the_limit).expect("a key at the limit is one a caller may write");

    let over = BTreeMap::from([("k".repeat(MAX_KEY_CHARS + 1), "value".to_string())]);
    let refused = validate_fields(&over)
        .expect_err("a key past the limit is refused before it reaches a store");
    let said = refused.to_string();
    assert!(
        said.contains(&MAX_KEY_CHARS.to_string()),
        "the refusal must carry the limit a caller has to write under: {said}"
    );
}

/// **A key declared a counter sums its writes; every other key still takes
/// the newest.**
///
/// Both halves in one case. A fold that summed every key would pass a check
/// that only looked at the counter, and a fold that summed nothing would
/// pass a check that only looked at the other key.
///
/// The last read is the negative the whole feature rests on: the same
/// writes, with nothing declared, fold the way they always have. Without it
/// the case passes on a build that sums every number it sees, and the
/// declaration would be buying nothing.
#[test]
fn a_counter_sums_its_writes_and_every_other_key_takes_the_newest() {
    let writes = vec![
        wrote("donuts", 1, Some("1")),
        wrote("donuts", 2, Some("1")),
        wrote("donuts", 3, Some("1")),
        wrote("mood", 1, Some("hungry")),
        wrote("mood", 2, Some("content")),
    ];
    let snacking = types::DeclaredType::new(
        "snacking",
        vec![
            types::Field::summing("donuts"),
            types::Field::new("mood", types::ValueType::Text),
        ],
    );

    let folded = folded_fields(&writes, std::slice::from_ref(&snacking));
    assert_eq!(
        folded.get("donuts").map(String::as_str),
        Some("3"),
        "three writes of one is three: {folded:?}",
    );
    assert_eq!(
        folded.get("mood").map(String::as_str),
        Some("content"),
        "a key nobody declared a counter reads back its newest write: {folded:?}",
    );

    let undeclared = folded_fields(&writes, &[]);
    assert_eq!(
        undeclared.get("donuts").map(String::as_str),
        Some("1"),
        "with nothing declared the same writes take the newest, which is what the \
             declaration changes: {undeclared:?}",
    );
}

/// **A key declared to describe its record never folds onto the thing; every
/// other key still takes the newest.** Both halves in one case: a fold that
/// dropped every key would pass a check that only looked at the described one,
/// and one that dropped none would pass a check that only looked at the other.
///
/// The last read is the negative the whole behaviour rests on: the same writes
/// with nothing declared fold the way they always have, so the declaration is
/// what changes them (rule 360: the build's vocabulary attaches behaviour, a
/// key nobody declared does not).
#[test]
fn a_key_that_describes_its_record_never_folds_and_every_other_key_still_does() {
    let writes = vec![
        wrote("starred", 1, Some("true")),
        wrote("subject", 1, Some("boot: claim and wake")),
        wrote("mood", 1, Some("hungry")),
        wrote("mood", 2, Some("content")),
    ];
    let labels = types::DeclaredType::shipped(
        "record-labels",
        vec![
            types::Field::describing("starred"),
            types::Field::describing("subject"),
        ],
    );

    let folded = folded_fields(&writes, std::slice::from_ref(&labels));
    assert!(
        !folded.contains_key("starred") && !folded.contains_key("subject"),
        "a label on one record is not a property of the thing: {folded:?}",
    );
    assert_eq!(
        folded.get("mood").map(String::as_str),
        Some("content"),
        "a key nobody declared folds as it always did: {folded:?}",
    );

    let undeclared = folded_fields(&writes, &[]);
    assert_eq!(
        undeclared.get("starred").map(String::as_str),
        Some("true"),
        "with nothing declared the same writes fold, which is what the declaration \
         changes: {undeclared:?}",
    );

    // Nothing wins a key that never folds, so there is no backing to name.
    let backing = folded_backing(&writes, std::slice::from_ref(&labels));
    assert!(!backing.contains_key("starred"), "{backing:?}");
    assert!(backing.contains_key("mood"), "{backing:?}");
}

/// **A folded value's backing names the app that wrote the record it came from**,
/// and a value a bot wrote has none.
#[test]
fn a_folded_backing_carries_the_app_that_recorded_the_value() {
    let stamp = crate::app::AppStamp {
        app: "springfield-ci".into(),
        grant: "record_deploy_event".into(),
        received_at: "2026-10-18T12:00:00Z".into(),
    };
    let by_app = KeyWrite {
        removed: false,
        recorded_by: Some(stamp.clone()),
        writer: None,
        run: None,
        ..wrote("host", 1, Some("host-alpha"))
    };
    let by_bot = wrote("unit", 1, Some("web"));
    let backing = folded_backing(&[by_app, by_bot], &[]);
    assert_eq!(backing["host"].recorded_by, Some(stamp));
    assert_eq!(backing["unit"].recorded_by, None);
}

/// **A blank write takes the key off, and its backing goes with the value.** The
/// fold holds no value for a blank, so the backing names no source for it: one
/// rule, asked of the same function. A view's declaration key is the exception
/// and keeps the blank it was given, so it keeps its backing.
#[test]
fn a_blank_write_takes_the_backing_off_with_the_key() {
    let backing = folded_backing(
        &[
            wrote("mood", 1, Some("calm")),
            wrote("mood", 2, Some("  ")),
            wrote("tone", 1, Some("flat")),
            wrote("selects", 1, Some("")),
        ],
        &[],
    );
    assert!(!backing.contains_key("mood"), "{backing:?}");
    assert!(backing.contains_key("tone"), "{backing:?}");
    assert!(backing.contains_key("selects"), "{backing:?}");
}

/// **A key a declared type holds as a list keeps its key when it is emptied**
/// (rule 751): a blank is an empty list there, and takes the key off only where
/// the key holds one value. Each negative sits beside its positive: the list key
/// and the plain key are blanked together, and only the plain one goes.
#[test]
fn a_blank_write_keeps_a_list_key_and_takes_a_single_valued_key_off() {
    let declared = [types::DeclaredType::new(
        "outing",
        vec![
            types::Field::listing("guests", types::ValueType::Text),
            types::Field::new("venue", types::ValueType::Text),
        ],
    )];
    let writes = [
        wrote("guests", 1, Some("milhouse,nelson")),
        wrote("guests", 2, Some("")),
        wrote("venue", 1, Some("the rink")),
        wrote("venue", 2, Some("")),
        wrote("mood", 1, Some("calm")),
        wrote("mood", 2, Some("")),
    ];
    let backing = folded_backing(&writes, &declared);
    assert!(backing.contains_key("guests"), "{backing:?}");
    assert!(!backing.contains_key("venue"), "{backing:?}");
    assert!(!backing.contains_key("mood"), "{backing:?}");
    let (folded, _) = fold(&writes, &declared);
    assert_eq!(
        folded.get("guests").map(String::as_str),
        Some(""),
        "{folded:?}"
    );
    assert!(!folded.contains_key("venue"), "{folded:?}");
    assert!(!folded.contains_key("mood"), "{folded:?}");
}

/// **Only the build declares a key that describes its record** (rule 360). A
/// type a caller declares is refused over it, and the same field in a shipped
/// type is taken: a bot that could declare it could make any key stop folding
/// for everybody. A described key is optional by nature, so one declared
/// required is refused too, since no thing could ever hold it.
#[test]
fn only_a_shipped_type_may_declare_a_key_that_describes_its_record() {
    let fields = || vec![types::Field::describing("starred")];
    assert!(types::validate_type(&types::DeclaredType::shipped("labels", fields())).is_ok());
    let refused = types::validate_type(&types::DeclaredType::new("labels", fields()))
        .expect_err("a caller does not attach behaviour to a key");
    assert!(
        matches!(refused, MemoryError::InvalidType(_)),
        "{refused:?}"
    );
    let required =
        types::DeclaredType::shipped("labels", vec![types::Field::describing("starred").needed()]);
    assert!(
        types::validate_type(&required).is_err(),
        "a key no thing can hold is not one to require"
    );
}

/// **The token round-trips**, because the store keeps a declaration's fold as
/// text and reads it back.
#[test]
fn a_fold_that_describes_reads_back_from_its_token() {
    assert_eq!(
        types::Fold::of_token(types::Fold::Describes.as_token()),
        Some(types::Fold::Describes)
    );
    // A counter declared beside it keeps its behaviour: the more specific one
    // wins when two types name one key.
    let both = [
        types::DeclaredType::shipped("a", vec![types::Field::describing("k")]),
        types::DeclaredType::new("b", vec![types::Field::summing("k")]),
    ];
    assert_eq!(types::fold_of("k", &both), types::Fold::Sum);
    assert_eq!(types::fold_of("k", &both[..1]), types::Fold::Describes);
}

/// **A clear ends a total, and the writes after it start a new one.**
///
/// A clear is a write and takes the key off the thing. On a counter that
/// has to reset it, or a key somebody cleared would keep counting from
/// whatever it held before nobody held it.
#[test]
fn clearing_a_counter_ends_its_total_and_the_next_write_starts_over() {
    let snacking = types::DeclaredType::new("snacking", vec![types::Field::summing("donuts")]);
    let cleared = folded_fields(
        &[
            wrote("donuts", 1, Some("2")),
            wrote("donuts", 2, Some("3")),
            wrote("donuts", 3, None),
        ],
        std::slice::from_ref(&snacking),
    );
    assert_eq!(
        cleared.get("donuts"),
        None,
        "a clear takes a counter off the thing exactly as it takes any key off: {cleared:?}",
    );

    // **Two writes after the clear, so the three answers are three different
    // numbers.** Counting since the clear is five; counting every write is
    // ten; taking the newest is four. One write after the clear would leave
    // the first and the third indistinguishable, and the case would pass on
    // a build that sums nothing at all.
    let again = folded_fields(
        &[
            wrote("donuts", 1, Some("2")),
            wrote("donuts", 2, Some("3")),
            wrote("donuts", 3, None),
            wrote("donuts", 4, Some("1")),
            wrote("donuts", 5, Some("4")),
        ],
        std::slice::from_ref(&snacking),
    );
    assert_eq!(
        again.get("donuts").map(String::as_str),
        Some("5"),
        "the total after a clear counts the writes since it, not the five before: {again:?}",
    );
}

/// **Only the writes that count are counted.**
///
/// A write carried by a record somebody took back is not what the thing is
/// now, and the rule already holds for newest-wins. A sum that added every
/// row would resurrect the retracted one as arithmetic, where the old fold
/// merely passed it over.
#[test]
fn a_counter_passes_over_a_write_whose_record_no_longer_counts() {
    let snacking = types::DeclaredType::new("snacking", vec![types::Field::summing("donuts")]);
    let folded = folded_fields(
        &[
            wrote("donuts", 1, Some("1")),
            KeyWrite {
                removed: false,
                status: FactStatus::Archived,
                ..wrote("donuts", 2, Some("40"))
            },
            wrote("donuts", 3, Some("1")),
        ],
        std::slice::from_ref(&snacking),
    );
    assert_eq!(
        folded.get("donuts").map(String::as_str),
        Some("2"),
        "the retracted forty is passed over and the two standing ones add: {folded:?}",
    );
}

/// 🚨 **The four class tokens, pinned as literals.** They are stored in a column
/// and nothing outside this process declares them, so an assertion built from the
/// constants would move with them and pin nothing.
#[test]
fn the_four_write_classes_are_stored_as_legacy_own_sets_and_stays() {
    use crate::memory::WriteClass;
    assert_eq!(WriteClass::Legacy.as_token(), "legacy");
    assert_eq!(WriteClass::Own.as_token(), "own");
    assert_eq!(WriteClass::Sets.as_token(), "sets");
    assert_eq!(WriteClass::Stays.as_token(), "stays");
    for class in [
        WriteClass::Legacy,
        WriteClass::Own,
        WriteClass::Sets,
        WriteClass::Stays,
    ] {
        assert_eq!(WriteClass::from_token(class.as_token()), class);
    }
    // **Only `stays` stays.** A row written before the change, as an own field,
    // reaches its thing as it always did.
    for reaches in [WriteClass::Legacy, WriteClass::Own, WriteClass::Sets] {
        assert!(crate::memory::reaches_the_thing(reaches), "{reaches:?}");
    }
    assert!(!crate::memory::reaches_the_thing(WriteClass::Stays));
    assert_eq!(
        WriteClass::from_token("something-newer"),
        WriteClass::Legacy,
        "a token this build does not know reads as the class every write once had",
    );
}

/// **The class a key is written under, case by case.** A new own field is `own`
/// before the switch and `stays` after; a setting is `sets`; a computed key is
/// `sets`, except where the record already holds it as a key that reaches.
#[test]
fn the_class_of_a_key_follows_its_bag_and_whether_jojobot_computed_it() {
    use crate::memory::{WriteClass, classes_for_write};
    use std::collections::{BTreeMap, BTreeSet};
    let value = |keys: &[&str]| -> BTreeMap<String, String> {
        keys.iter()
            .map(|key| (key.to_string(), "v".to_string()))
            .collect()
    };
    let set = |keys: &[&str]| -> BTreeSet<String> { keys.iter().map(|k| k.to_string()).collect() };
    let class_of = |held: &[(&str, WriteClass)],
                    written: &[&str],
                    sets: &[&str],
                    derived: &[&str],
                    stay: bool,
                    key: &str|
     -> Result<WriteClass, ()> {
        let held: BTreeMap<String, WriteClass> =
            held.iter().map(|(k, c)| (k.to_string(), *c)).collect();
        classes_for_write(
            &held,
            &value(written),
            &set(sets),
            &set(derived),
            &[],
            &[],
            stay,
        )
        .map(|classes| classes[key])
        .map_err(|_| ())
    };
    use WriteClass::{Legacy, Own, Sets, Stays};
    for (held, setting, computed, stay, expected) in [
        // A new own field: before the switch and after.
        (None, false, false, false, Ok(Own)),
        (None, false, false, true, Ok(Stays)),
        // A setting is `sets` either way; a computed key is `sets` either way.
        (None, true, false, true, Ok(Sets)),
        (None, false, true, true, Ok(Sets)),
        (None, false, true, false, Ok(Sets)),
        // A key keeps the class it is held under when it is written as a field.
        (Some(Legacy), false, false, true, Ok(Legacy)),
        (Some(Own), false, false, true, Ok(Own)),
        (Some(Stays), false, false, true, Ok(Stays)),
        // A computed key over a key that reaches keeps that class; over one that stays
        // it becomes `sets`, because jojobot's own arithmetic reaches.
        (Some(Legacy), false, true, true, Ok(Legacy)),
        (Some(Own), false, true, true, Ok(Own)),
        (Some(Stays), false, true, true, Ok(Sets)),
        // An own field named as a setting MOVES to the setting bag, whichever class it
        // is held under; a setting named as an own field is refused.
        (Some(Legacy), true, false, true, Ok(Sets)),
        (Some(Own), true, false, true, Ok(Sets)),
        (Some(Stays), true, false, true, Ok(Sets)),
        (Some(Sets), false, false, true, Err(())),
    ] {
        let held: Vec<_> = held.map(|class| ("a", class)).into_iter().collect();
        let sets: &[&str] = if setting { &["a"] } else { &[] };
        let derived: &[&str] = if computed { &["a"] } else { &[] };
        assert_eq!(
            class_of(&held, &["a"], sets, derived, stay, "a"),
            expected,
            "{held:?}, setting={setting}, computed={computed}, stay={stay}"
        );
    }
    // Except a key jojobot computes: a caller's edit of it goes on reaching.
    for computed in crate::attention::COMPUTED_KEYS {
        assert_eq!(
            class_of(
                &[(computed, WriteClass::Sets)],
                &[computed],
                &[],
                &[],
                true,
                computed
            ),
            Ok(WriteClass::Sets),
            "{computed}"
        );
    }
}

/// **A renewal that names the keys as computed is still a plain renewal.** The
/// store answers a plain renewal by keeping the lease moment in the heartbeat home and appending
/// nothing, and the keys the role writer marks as computed are no reason to
/// answer it as an ordinary edit.
#[test]
fn a_renewal_marked_as_computed_is_still_a_plain_renewal() {
    use crate::memory::is_a_plain_renewal;
    use crate::session::{ROLE_CLAIMED_AT, ROLE_HOLDER, RoleMove, RoleMoveKind};
    let keys = [ROLE_HOLDER, ROLE_CLAIMED_AT];
    let renewal = build_fact_patch()
        .with_fields(
            keys.iter()
                .map(|key| (key.to_string(), "v".to_string()))
                .collect(),
        )
        .with_derived(keys.iter().map(|key| key.to_string()).collect())
        .with_role_move(Some(RoleMove {
            kind: RoleMoveKind::Renew,
            role: "gamma".into(),
            claimant: "a1b2".into(),
        }));
    assert!(is_a_plain_renewal(&renewal));
    let edit = renewal.with_content(Some("other words".into()));
    assert!(
        !is_a_plain_renewal(&edit),
        "an edit with a renewal inside is not plain"
    );
}

/// **The decision on a write to a role object, one row per case.** A renewal or a
/// release applies only while its own sid holds the role; a claim is refused only
/// while another sid's lease is fresh, and the lease ends exactly at the freshness
/// window.
#[test]
fn a_write_to_a_role_object_is_refused_by_the_holder_and_the_lease() {
    use crate::session::{
        LEASE_FRESHNESS, ROLE_CLAIMED_AT, ROLE_HOLDER, RoleMove, RoleMoveKind, RoleState,
    };
    let claimed = at("2026-07-01T00:00:00Z");
    let held_by_delta = RoleState {
        holder: Some("delta".into()),
        claimed_at: Some(claimed),
    };
    let released = RoleState {
        holder: None,
        claimed_at: Some(at("1970-01-01T00:00:00Z")),
    };
    let claim = |claimant: &str, moment: jiff::Timestamp| {
        BTreeMap::from([
            (ROLE_HOLDER.to_string(), claimant.to_string()),
            (ROLE_CLAIMED_AT.to_string(), moment.to_string()),
        ])
    };
    let moving = |kind, claimant: &str| RoleMove {
        kind,
        role: "gamma".into(),
        claimant: claimant.into(),
    };
    let refused_move = |kind, claimant: &str, state: &RoleState| {
        refuses_role_write(
            "gamma",
            Some(&moving(kind, claimant)),
            &BTreeMap::new(),
            state,
        )
    };
    let refused_claim = |claimant: &str, moment, state: &RoleState| {
        refuses_role_write("gamma", None, &claim(claimant, moment), state)
    };

    for kind in [RoleMoveKind::Renew, RoleMoveKind::Release] {
        assert!(
            refused_move(kind, "delta", &held_by_delta).is_none(),
            "the holder's own move: {kind:?}"
        );
        assert!(
            matches!(
                refused_move(kind, "epsilon", &held_by_delta),
                Some(MemoryError::RoleNotHeld { role, claimant })
                    if role == "gamma" && claimant == "epsilon"
            ),
            "a move by a sid that is not the holder: {kind:?}"
        );
        assert!(
            matches!(
                refused_move(kind, "delta", &released),
                Some(MemoryError::RoleNotHeld { .. })
            ),
            "a move that arrives after the release: {kind:?}"
        );
    }

    let inside = claimed + LEASE_FRESHNESS - jiff::SignedDuration::from_secs(1);
    let ends = claimed + LEASE_FRESHNESS;
    assert!(
        matches!(
            refused_claim("epsilon", inside, &held_by_delta),
            Some(MemoryError::RoleTaken { role, holder, until })
                if role == "gamma" && holder == "delta" && until == ends
        ),
        "a rival inside the lease is told who holds it and until when"
    );
    assert!(refused_claim("epsilon", ends, &held_by_delta).is_none());
    assert!(refused_claim("delta", inside, &held_by_delta).is_none());
    assert!(refused_claim("epsilon", inside, &released).is_none());
    assert!(refused_claim("epsilon", inside, &RoleState::default()).is_none());
    assert!(
        refuses_role_write(
            "gamma",
            None,
            &BTreeMap::from([("agent".to_string(), "x".to_string())]),
            &held_by_delta
        )
        .is_none(),
        "a write that names no claim is not a lease question"
    );
}

/// **A bot is an entity like any other.** Its handle validates by the same
/// grammar, so the codec, the guard, `search`, `recall` and `list_entities`
/// need no per-kind branch to carry it.
#[test]
fn a_bot_handle_is_an_ordinary_entity_id() {
    // **The set is this case's subject, not its setup.** The claim is that
    // `bot` sits in the set beside the other kinds and is read the same
    // way, so what is loaded is the thing being asserted.
    let id = EntityId("bot:otto".into());
    assert_eq!(id.as_str(), "bot:otto");
    assert_eq!(id.kind(), Some(EntityKind::BOT));
    assert!(validate_subject(&id).is_ok());
    // And it is spelled out on a bare handle, exactly as every non-person is.
    assert_eq!(EntityId::person("bot:otto").as_str(), "bot:otto");
}

/// An id is `kind:slug` — the kind and the slug are readable off it, which is
/// what lets the guard compare slugs and the codec stamp a kind.
#[test]
fn an_id_splits_into_its_kind_and_slug() {
    // **The set is this case's subject, not its setup.** The kind half of
    // the split is answered from the set, so what comes back is a read of
    // it rather than of the string.
    let id = EntityId("project:jojobot-server".into());
    assert_eq!(id.as_str(), "project:jojobot-server");
    assert_eq!(id.kind(), Some(EntityKind::PROJECT));
    assert_eq!(id.slug(), "jojobot-server");
    // A malformed id yields no kind rather than panicking — reads never hard-fail.
    assert_eq!(EntityId("nonsense".into()).kind(), None);
}

/// The grammar is `kind:slug` with slug `[a-z0-9-]+`: an unknown kind, a
/// missing kind, an underscore, or a second colon is not an entity id.
/// **A session is readable and is not writable through the memory verbs.**
///
/// 🚨 **Selectable must not mean writable.** A session is given a handle so
/// a bot can ask the graph about its own past runs. A memory write onto
/// that handle would step past the state machine the session verbs hold —
/// bound to its bot, wrapped once and never reopened, only an abandoned run
/// walking back — none of which the memory path knows about.
///
/// **Both halves, and they are the point:** the write gate refuses it and
/// the read gate does NOT. A check that refused both would make the handle
/// useless, and the handle is the whole capability.
///
/// The ordinary kind is here because a gate that refused every subject
/// would satisfy the first assertion on its own.
#[test]
fn a_session_is_refused_by_the_write_gate_and_allowed_by_the_read_gate() {
    // A handle is parsed against the kinds this process loaded, so the
    // set arrives the way a boot delivers it.
    let run = EntityId("session:contract-gamma-run".into());
    let ordinary = EntityId::person("person:milhouse");

    assert!(
        validate_write_subject(&run).is_err(),
        "a memory write onto a session steps past the verbs that hold its life",
    );
    assert!(
        validate_subject(&run).is_ok(),
        "…and reading one is exactly what giving it a handle was for",
    );
    assert!(
        validate_write_subject(&ordinary).is_ok(),
        "…and an ordinary subject is still written, or the gate refuses everything",
    );
}

/// **A week of usage is read and never written**, the same split a run has: the
/// read gate accepts its handle and the write gate refuses it, naming the read.
#[test]
fn a_week_of_usage_is_refused_by_the_write_gate_and_allowed_by_the_read_gate() {
    let week = EntityId("usage:contract-gamma-2026-w42".into());

    let refused = validate_write_subject(&week).expect_err("nothing is written to a week");
    assert!(
        matches!(&refused, MemoryError::WeekOfUsageWritten(_))
            && refused.to_string().contains("recall"),
        "the refusal names the read: {refused:?}",
    );
    assert!(
        validate_subject(&week).is_ok(),
        "…and reading one is what its handle is for",
    );
}

#[test]
fn validate_subject_enforces_the_kind_slug_grammar() {
    // **The set is this case's subject, not its setup.** The grammar's
    // first half is "a kind", and only the set can say whether a token is
    // one.
    for good in [
        "person:alpha",
        "topic:widgets",
        "org:springfield-town-council",
        "thing:red-bike",
    ] {
        assert!(
            validate_subject(&EntityId(good.into())).is_ok(),
            "must accept {good:?}"
        );
    }
    for bad in [
        "alpha",               // no kind
        "receipt:il-2026",     // not one of the nine
        "person:",             // empty slug
        ":alpha",              // empty kind
        "person:contract-a_b", // underscore is out of the slug charset
        "person:contract-a:b", // one colon only
    ] {
        assert!(
            validate_subject(&EntityId(bad.into())).is_err(),
            "must reject {bad:?}"
        );
    }
}

/// The compound address `doc#local-id` — what `recall` hands back and
/// `update_fact` targets — round-trips, and a malformed one is rejected.
#[test]
fn a_fact_address_round_trips_through_its_wire_form() {
    // **This case runs in a booted process.** It parses a handle and asserts
    // about something else, so the set is setup — and setup comes from
    // standing a store up, filled from what that store holds.
    let addr = FactAddress::new(EntityId::person("person:alpha"), FactId("f3".into()));
    assert_eq!(addr.to_string(), "person:alpha#f3");
    assert_eq!(FactAddress::parse("person:alpha#f3").unwrap(), addr);
    for bad in [
        "person:alpha",
        "#f3",
        "person:alpha#",
        "person:alpha#f 3",
        "",
    ] {
        assert!(FactAddress::parse(bad).is_err(), "must reject {bad:?}");
    }
}

/// Both lifecycle states have tokens; an unknown or blank cell degrades to
/// active (the tolerant-read rule: never drop a fact over a bad cell).
///
/// And every **legacy token reads as archived**. `superseded` and
/// `retracted` were once two variants and are now one; `negated` is
/// older still, from before negation was a status at all. Rows written
/// under any of the three are on disk, and a schema removal must never
/// hard-fail a read any more than a schema addition may. Archived is the
/// honest landing spot for all three: the behaviour that mattered,
/// excluded-by-default, is identical.
#[test]
fn fact_status_tokens_round_trip_and_every_legacy_token_reads_as_archived() {
    for status in [FactStatus::Active, FactStatus::Archived] {
        assert_eq!(FactStatus::from_token(status.as_token()), status);
    }
    for legacy in ["superseded", "retracted", "negated"] {
        assert_eq!(
            FactStatus::from_token(legacy),
            FactStatus::Archived,
            "a row from before the two statuses merged still reads, and stays out of a \
                 default search: {legacy}"
        );
    }
    assert_eq!(FactStatus::from_token(""), FactStatus::Active);
    assert_eq!(FactStatus::from_token("garbled"), FactStatus::Active);
}

/// Four shapes, no more — and each has two spellings on purpose: the token a
/// caller passes (and the table stores) and the schema.org name a response
/// renders. `membership`/`memberOf` and `attendance`/`attendee` are where
/// they diverge; input stays lowercase, always.
#[test]
fn the_edge_shapes_round_trip_and_the_set_is_closed() {
    let all = [
        (EdgeShape::Location, "location", "location"),
        (EdgeShape::Membership, "membership", "memberOf"),
        (EdgeShape::Attendance, "attendance", "attendee"),
        (EdgeShape::About, "about", "about"),
        (EdgeShape::Connection, "connection", "relatedTo"),
    ];
    for (shape, token, name) in all {
        assert_eq!(shape.as_token(), token);
        assert_eq!(shape.as_name(), name);
        assert_eq!(EdgeShape::from_token(token), Some(shape));
    }
    assert_eq!(
        EdgeShape::ALL.len(),
        5,
        "four shapes from M2, plus the untyped one events point with"
    );
    // A response name is NOT an input token: the input grammar is unchanged.
    for unknown in ["memberOf", "attendee", "knows", "Location", "", "locaton"] {
        assert_eq!(
            EdgeShape::from_token(unknown),
            None,
            "{unknown:?} is not a shape token"
        );
    }
    // A filter takes either word, and only those: the written token or the
    // read name of the same shape, nothing else.
    for (shape, token, name) in all {
        assert_eq!(EdgeShape::from_word(token), Some(shape));
        assert_eq!(EdgeShape::from_word(name), Some(shape));
    }
    for unknown in ["knows", "Location", "MemberOf", "", "locaton"] {
        assert_eq!(EdgeShape::from_word(unknown), None, "{unknown:?}");
    }
}

/// **The fifth shape, and the whole point of it is that it is not the
/// fourth.**
///
/// An event may point at entities whose relationship nobody recorded. The
/// tempting move is to file those as `about`, since `about` already takes
/// any kind — and that is exactly the move this shape exists to refuse.
/// `about` ASSERTS that the record is about that entity, which is a claim
/// somebody made; a `connection` ADMITS a link whose meaning is unknown.
/// Collapsing the two launders an unknown into an assertion, and every
/// reader downstream then reads a claim nobody ever made.
///
/// The pointer is real either way — that is the other half. Only the NATURE
/// of the link is deferred, so it must still be walkable, which is what
/// `an_untyped_edge_is_walkable_like_any_other` holds it to.
#[test]
fn the_untyped_shape_is_its_own_shape_and_never_about() {
    // **This case runs in a booted process.** It parses a handle and asserts
    // about something else, so the set is setup — and setup comes from
    // standing a store up, filled from what that store holds.
    assert_eq!(EdgeShape::Connection.as_token(), "connection");
    assert_eq!(
        EdgeShape::from_token("connection"),
        Some(EdgeShape::Connection)
    );
    assert_ne!(
        EdgeShape::Connection,
        EdgeShape::About,
        "an admitted link and an asserted one are not the same edge"
    );
    // …and they do not share a response name either, or a reader sorting by
    // name would put them back together.
    assert_ne!(EdgeShape::Connection.as_name(), EdgeShape::About.as_name());

    // **Any kind, like `about`** — an event points at whatever it points at,
    // and refusing a kind here would be jojobot deciding what the link
    // means, which is the thing it does not know.
    assert_eq!(EdgeShape::Connection.object_kind(), None);
    for object in ["person:alpha", "place:daredevil-gorge", "event:krusty-fest"] {
        assert!(
            validate_edge(&Edge::new(EdgeShape::Connection, EntityId(object.into()))).is_ok(),
            "an untyped edge takes {object}"
        );
    }
    // The id grammar is still enforced: unknown MEANING is not unknown SHAPE.
    assert!(
        validate_edge(&Edge::new(EdgeShape::Connection, EntityId("a|b".into()))).is_err(),
        "a malformed handle is malformed whatever the link means"
    );
}

/// Each shape pins its object's kind — `about` is the one open shape. A
/// `location` pointing at a person is a mis-drawn edge, not a nuance, and it
/// is refused before anything is written.
#[test]
fn an_edge_object_must_be_the_kind_its_shape_requires() {
    // **The set is this case's subject, not its setup.** The kind of the
    // object is what this refuses on, read from the set.
    let ok = [
        (EdgeShape::Location, "place:daredevil-gorge"),
        (EdgeShape::Membership, "org:springfield-town-council"),
        (EdgeShape::Attendance, "event:krusty-fest"),
        (EdgeShape::About, "topic:widgets"),
        (EdgeShape::About, "person:alpha"),
    ];
    for (shape, object) in ok {
        assert!(
            validate_edge(&Edge::new(shape, EntityId(object.into()))).is_ok(),
            "{shape} must accept {object}"
        );
    }
    let bad = [
        (EdgeShape::Location, "person:alpha"),
        (EdgeShape::Membership, "place:daredevil-gorge"),
        (EdgeShape::Attendance, "project:atlas"),
    ];
    for (shape, object) in bad {
        let err = validate_edge(&Edge::new(shape, EntityId(object.into())))
            .expect_err("a wrong-kind object must be refused");
        assert!(
            matches!(err, MemoryError::InvalidEdge(_)),
            "expected InvalidEdge for {shape}/{object}, got {err:?}"
        );
    }
    // The object is an entity id first: the grammar is checked as a subject's is.
    let err = validate_edge(&Edge::new(EdgeShape::About, EntityId("a|b".into())))
        .expect_err("a malformed object must be refused");
    assert!(matches!(err, MemoryError::InvalidSubject(_)), "got {err:?}");
}

/// A **bare `\r`** is refused exactly as `\n` is in content: a claim is the
/// headline, and search, the boot and the receipts rely on it being one line.
#[test]
fn a_bare_carriage_return_is_refused_like_a_newline_in_content() {
    for bad in ["hello\rworld", "trailing\r", "\rleading", "a\r\nb", "a\nb"] {
        assert!(
            validate_content(bad).is_err(),
            "content must refuse a line break: {bad:?}"
        );
    }
    assert!(validate_content("hello world").is_ok());
}

/// **The refusal says where the rest of the text goes.** A claim is one line
/// and `details` holds paragraph breaks, so a caller refused for a line break
/// is told the argument by name.
#[test]
fn a_multi_line_content_refusal_names_details() {
    let said = validate_content("first line\nsecond line")
        .expect_err("a line break is refused")
        .to_string();
    assert!(said.contains("details"), "{said}");
}

/// **An entity answers to more than one name.** The display name is what it
/// is *called*; an alias is what someone actually says — the nickname, the
/// short form, the initials. Without them the guard cannot recognize a name
/// the user uses every day, and search cannot find it.
///
/// An alias is a plain one-line label, exactly as `name` is, with one extra
/// rule: **no comma**, because the frontmatter carries the set on one
/// comma-separated line and an alias with a comma in it would silently
/// become two.
#[test]
fn an_alias_is_a_plain_label_and_never_carries_the_separator() {
    assert!(validate_aliases(&["Max Power".into(), "H.".into()]).is_ok());
    assert!(
        validate_aliases(&[]).is_ok(),
        "no aliases is the ordinary case"
    );
    for bad in ["", "   ", "one, two", "two\nlines", "back`tick"] {
        assert!(
            validate_aliases(&[bad.into()]).is_err(),
            "must refuse the alias {bad:?}"
        );
    }
}

/// Aliases patch like every other metadata field: `None` leaves them alone,
/// `Some` replaces the whole set — including `Some(vec![])`, which is how a
/// caller says "it has none", a thing they must be able to say.
#[test]
fn an_alias_set_is_replaced_whole_or_left_alone() {
    let mut entity = Entity {
        folded_names: Vec::new(),
        id: EntityId::person("person:alpha"),
        kind: EntityKind::PERSON,
        name: "Alpha".into(),
        aliases: vec!["Al".into()],
        source: "user-named".into(),
        crm: None,
        parent: None,
        boot: Boot::OnDemand,
        merged_into: None,
        badge: None,
        archived: None,
    };

    apply_entity_patch(
        &mut entity,
        &build_entity_patch().with_source(Some("crm-card".into())),
    )
    .expect("patch ok");
    assert_eq!(
        entity.aliases,
        vec!["Al".to_string()],
        "an omitted field is left alone"
    );

    apply_entity_patch(
        &mut entity,
        &build_entity_patch().with_aliases(Some(vec!["  Al  ".into(), "Alph".into()])),
    )
    .expect("patch ok");
    assert_eq!(
        entity.aliases,
        vec!["Al".to_string(), "Alph".to_string()],
        "the set is replaced whole, and trimmed the way a name is"
    );

    apply_entity_patch(
        &mut entity,
        &build_entity_patch().with_aliases(Some(Vec::new())),
    )
    .expect("patch ok");
    assert!(
        entity.aliases.is_empty(),
        "an empty set is a set, not an omission"
    );

    assert!(
        apply_entity_patch(
            &mut entity,
            &build_entity_patch().with_aliases(Some(vec!["one, two".into()]))
        )
        .is_err(),
        "a malformed alias is refused before anything is mutated"
    );
}

/// The **labels** of an entity: its name and every alias, which is the set
/// the guard screens and search indexes. One definition, so "what is this
/// thing called" cannot come to mean two different things in two places.
#[test]
fn an_entitys_labels_are_its_name_and_its_aliases() {
    let entity = |name: &str, aliases: Vec<String>| Entity {
        folded_names: Vec::new(),
        id: EntityId::person("person:alpha"),
        kind: EntityKind::PERSON,
        name: name.into(),
        aliases,
        source: "user-named".into(),
        crm: None,
        parent: None,
        boot: Boot::OnDemand,
        merged_into: None,
        badge: None,
        archived: None,
    };
    assert_eq!(
        entity("Alpha", vec!["Al".into(), "Alph".into()]).labels(),
        vec!["Alpha", "Al", "Alph"],
        "the display name leads; it is the one the entity is filed under"
    );
    assert_eq!(entity("Alpha", Vec::new()).labels(), vec!["Alpha"]);
    let folded_into = Entity {
        folded_names: vec!["Beta".into()],
        ..entity("Alpha", Vec::new())
    };
    assert_eq!(
        folded_into.labels(),
        vec!["Alpha", "Beta"],
        "a thing answers to the names folded into it"
    );
    assert!(
        entity("", vec!["  ".into()]).labels().is_empty(),
        "an entity with nothing written on it has no labels, not blank ones"
    );
}
#[test]
fn provenance_tokens_round_trip_and_degrade_to_inference() {
    assert_eq!(Provenance::from_token("testimony"), Provenance::Testimony);
    assert_eq!(Provenance::from_token("inference"), Provenance::Inference);
    assert_eq!(Provenance::from_token(""), Provenance::Inference);
    assert_eq!(Provenance::from_token("garbled"), Provenance::Inference);
}

/// **A bot's seats are the number it carries, and anything that is not a whole
/// number above zero reads as no key at all.** Each non-number is paired with
/// the number that is read, or a reader that ignored the key would pass them.
#[test]
fn a_bots_seats_read_a_whole_number_and_nothing_else() {
    let held = |value: &str| -> BTreeMap<String, String> {
        [(RULE_SEATS.to_string(), value.to_string())]
            .into_iter()
            .collect()
    };
    assert_eq!(rule_seats_of(&held("8")), 8);
    assert_eq!(rule_seats_of(&held(" 12 ")), 12);
    let default = crate::text::CARRIED_RULES;
    assert_eq!(rule_seats_of(&BTreeMap::new()), default);
    assert_eq!(rule_seats_of(&held("0")), default);
    assert_eq!(rule_seats_of(&held("many")), default);
    assert_eq!(rule_seats_of(&held("-3")), default);
}

/// **A seat count a write names is a whole number above zero, trimmed, or a
/// refusal that quotes what was written.** No count is no refusal. Zero, a
/// negative, text, an empty or blank string and a number past `usize` are all
/// refused, each beside the number that is read.
#[test]
fn a_seat_count_a_write_names_is_a_whole_number_above_zero() {
    use super::seats::seat_count_written;
    assert!(matches!(seat_count_written(None), Ok(None)));
    assert!(matches!(seat_count_written(Some("1")), Ok(Some(1))));
    assert!(matches!(seat_count_written(Some("8")), Ok(Some(8))));
    assert!(matches!(seat_count_written(Some(" 12 ")), Ok(Some(12))));
    for written in [
        "0",
        " 0 ",
        "-3",
        "many",
        "",
        "   ",
        "99999999999999999999999999",
    ] {
        match seat_count_written(Some(written)) {
            Err(MemoryError::InvalidFact(said)) => {
                assert!(
                    said.contains(&format!("'{written}'")),
                    "{written:?}: {said}"
                );
            }
            other => panic!("{written:?} must be refused, got {other:?}"),
        }
    }
}

/// **The seats-full sentence follows the bot's own seats.** Short of them
/// there is nothing to say; at the count and past it there is.
#[test]
fn the_seat_status_counts_against_the_bots_own_seats() {
    let rules = |n: u64| -> Vec<Fact> { (1..=n).map(|i| starred_rule(i, None)).collect() };
    assert!(carried_seats_status(&rules(7), 8).is_none());
    let full = carried_seats_status(&rules(8), 8).expect("every seat taken says so");
    assert_eq!(full.starred, 8);
    assert!(
        full.sentence.contains("update_fact") && full.sentence.contains("starred:"),
        "the sentence names the route that changes a star: {}",
        full.sentence
    );
    assert_eq!(
        carried_seats_status(&rules(9), 8)
            .expect("one over says so")
            .starred,
        9
    );
}

/// A starred rule on `bot:sigma` with local id `f{n}`, taken in at `at`.
fn starred_rule(n: u64, at: Option<&str>) -> Fact {
    build_fact(
        FactId(format!("f{n}")),
        EntityId("bot:sigma".into()),
        format!("rule {n}"),
        jiff::civil::date(2026, 8, 1),
    )
    .with_provenance(Provenance::Testimony)
    .with_standing(Standing::Settled)
    .with_fields(
        [("starred".to_string(), "true".to_string())]
            .into_iter()
            .collect(),
    )
    .with_inserted_at(at.map(|at| at.parse().expect("a moment")))
}

fn addresses_of(rules: &[&Fact]) -> Vec<String> {
    rules
        .iter()
        .map(|rule| rule.address().to_string())
        .collect()
}

/// **A bot over its seats keeps the newest rules by age, whatever order the
/// store serves them in.** The real store serves a bot's records by local id
/// as text, so `f10`, `f11`, `f9`; the seats still go to the tenth and the
/// eleventh. A record with no moment of its own is older than every stamped one,
/// and the moment decides before the number does.
#[test]
fn a_bot_over_its_seats_keeps_the_newest_rules_by_age_not_by_the_text_of_their_ids() {
    let text_order: Vec<Fact> = [10, 11, 9].map(|n| starred_rule(n, None)).into();
    assert_eq!(
        addresses_of(&seats::seated(&text_order, 2)),
        ["bot:sigma#f10", "bot:sigma#f11"]
    );
    assert_eq!(seats::unstar_to_fit(&text_order, 2), 1);
    let stamped = vec![
        starred_rule(10, Some("2026-10-01T00:00:00Z")),
        starred_rule(9, Some("2026-10-02T00:00:00Z")),
        starred_rule(11, None),
    ];
    assert_eq!(
        addresses_of(&seats::seated(&stamped, 2)),
        ["bot:sigma#f10", "bot:sigma#f9"]
    );
    // Within its seats, every starred rule is seated.
    assert_eq!(seats::seated(&text_order, 3).len(), 3);
    assert_eq!(seats::unstar_to_fit(&text_order, 3), 0);
}

/// **A merge refusal for a key a different identity writes does not call every
/// such key a ceiling.** `claims_role` is a role the bot claims, not a ceiling,
/// and it is refused for the same relation as `rule_seats`.
#[test]
fn the_merge_refusal_for_a_different_identitys_key_calls_a_role_no_ceiling() {
    let said = MemoryError::MergeCarriesGuardedKeys {
        duplicate: "bot:epsilon".into(),
        survivor: "bot:psi".into(),
        keys: "claims_role".into(),
        may: MayWrite::DifferentIdentity,
        allowed: Vec::new(),
        clear_opens: true,
        judged_on_duplicate: false,
    }
    .to_string();
    assert!(said.contains("claims_role"), "{said}");
    assert!(said.contains("different identity"), "{said}");
    assert!(!said.contains("ceiling"), "{said}");
}

/// **A field value is served as the thing each link in it became.** The links are
/// followed to the end of the merges by the one thing walk, a list that comes to
/// name a thing twice names it once, and a value naming no folded thing is left
/// as it was. A loop among the merges is the one error.
#[test]
fn a_field_value_is_forwarded_to_the_end_of_the_merges() {
    use claim_walk::MergeLoop;
    let survivor_of = |pairs: &'static [(&'static str, &'static str)]| {
        move |thing: &EntityId| -> Result<Option<EntityId>, MergeLoop> {
            Ok(pairs
                .iter()
                .find(|(folded, _)| *folded == thing.as_str())
                .map(|(_, survivor)| EntityId((*survivor).into())))
        }
    };
    let marked = |ids: &[&str]| {
        ids.iter()
            .map(|id| marked_stored_handle(id))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let chain: &'static [(&str, &str)] = &[("a", "b"), ("b", "c")];

    assert_eq!(
        forward_field_value(&marked(&["a"]), survivor_of(chain)),
        Ok(Some(marked(&["c"]))),
        "a link is followed through a survivor folded in its turn"
    );
    assert_eq!(
        forward_field_value(&marked(&["a", "c", "z"]), survivor_of(chain)),
        Ok(Some(marked(&["c", "z"]))),
        "a list that comes to name a thing twice names it once"
    );
    assert_eq!(
        forward_field_value(&marked(&["c", "z"]), survivor_of(chain)),
        Ok(None),
        "a value naming no folded thing is left as it was"
    );
    let looped: &'static [(&str, &str)] = &[("a", "b"), ("b", "a")];
    assert_eq!(
        forward_field_value(&marked(&["a"]), survivor_of(looped)),
        Err(MergeLoop {
            things: vec!["a".into(), "b".into()]
        }),
        "a loop among the merges is the one error"
    );
}

/// **A survivor is named the folded display name and then its aliases, once
/// each, leaving out a name the survivor already answers to, whatever its case,
/// and a name repeated within the list.** Through a survivor folded in its turn,
/// and for nobody that was folded away itself.
#[test]
fn a_survivor_is_named_each_folded_name_once() {
    let row = |slug: &str, name: &str, aliases: &[&str], into: Option<&str>| {
        let mut entity = thing(&format!("org:{slug}"), None);
        entity.name = name.to_string();
        entity.aliases = aliases.iter().map(|alias| alias.to_string()).collect();
        entity.merged_into = into.map(|slug| EntityId(format!("org:{slug}")));
        entity
    };
    let mut rows = vec![
        row("kept", "Kept", &["Shared"], None),
        row(
            "spare",
            "Spare",
            &["SHARED", "Extra", "extra"],
            Some("kept"),
        ),
        row("older", "Older", &["Ancient"], Some("spare")),
        row("alone", "Alone", &["Solo"], None),
    ];
    with_folded_names(&mut rows).expect("no loop");
    assert_eq!(
        rows[0].folded_names,
        ["Older", "Ancient", "Spare", "Extra"],
        "the folded things come in handle order, each with its display name first; a name the survivor wears is skipped, a repeat is kept once, and what was folded into the folded thing is named too"
    );
    let mut reversed = rows.clone();
    for row in &mut reversed {
        row.folded_names.clear();
    }
    reversed.reverse();
    with_folded_names(&mut reversed).expect("no loop");
    let survivor = reversed
        .iter()
        .find(|row| row.id.as_str() == format!("org:{}", "kept"))
        .expect("the survivor");
    assert_eq!(
        survivor.folded_names, rows[0].folded_names,
        "the order does not follow the order the rows were listed in"
    );
    assert!(
        rows[1].folded_names.is_empty(),
        "a thing that was folded away is named for nobody: {:?}",
        rows[1].folded_names
    );
    assert!(
        rows[3].folded_names.is_empty(),
        "nothing was folded into it"
    );
    assert_eq!(rows[0].aliases, ["Shared"], "no alias was moved");
}

/// **Things folded into each other are a loop, and no survivor is named for them.**
/// The listing names the folded things on a survivor through the walk of what was
/// folded in, and a loop among the rows is the walk's one error, naming the
/// things in it. **Paired** with the same rows without the loop.
#[test]
fn a_loop_among_the_rows_is_the_one_error_and_not_a_survivor_named_for_it() {
    let row = |slug: &str, name: &str, into: Option<&str>| {
        let mut entity = thing(&format!("org:{slug}"), None);
        entity.name = name.to_string();
        entity.merged_into = into.map(|slug| EntityId(format!("org:{slug}")));
        entity
    };
    let mut sound = vec![
        row("kept", "Kept", None),
        row("spare", "Spare", Some("kept")),
    ];
    with_folded_names(&mut sound).expect("rows that end name their survivor");
    assert_eq!(sound[0].folded_names, ["Spare"]);

    // The spare thing and the older one are each folded into the other.
    let mut looped = vec![
        row("kept", "Kept", None),
        row("spare", "Spare", Some("older")),
        row("older", "Older", Some("spare")),
    ];
    let refused = with_folded_names(&mut looped);
    let Err(found) = refused else {
        panic!("a loop among the rows named a survivor: {looped:?}");
    };
    assert_eq!(
        found.things.len(),
        2,
        "the two things in the loop are named, and no more: {found:?}"
    );
}

/// **A ceiling is a whole number of zero or more, and anything else is refused
/// where it is written** — by capture and by edit alike, because both run the
/// same validator. Each refusal is paired with a value that reads.
#[test]
fn a_ceiling_that_does_not_read_as_a_whole_number_is_refused() {
    let one = |key: &str, value: &str| -> BTreeMap<String, String> {
        [(key.to_string(), value.to_string())].into_iter().collect()
    };
    for key in [THOUGHT_CAPACITY, THOUGHT_BODY_CAP] {
        for fine in ["0", "5", " 12 "] {
            assert!(
                validate_fields(&one(key, fine)).is_ok(),
                "{key} = {fine:?} reads as a whole number"
            );
        }
        for bad in ["unlimited", "5.0", "-1", "", "5 chars"] {
            assert!(
                matches!(
                    validate_fields(&one(key, bad)),
                    Err(MemoryError::InvalidFact(_))
                ),
                "{key} = {bad:?} must be refused"
            );
        }
        // The key is matched as the store keeps it, trimmed.
        assert!(
            validate_fields(&one(&format!(" {key}"), "unlimited")).is_err(),
            "a padded key is the same key"
        );
    }
    // Another key holding the same words is none of this validator's business.
    assert!(validate_fields(&one("note", "unlimited")).is_ok());
}

/// **The mark a stored link wears is jojobot's, and a caller cannot write it.**
///
/// A value whose item starts with the mark is read back as the id of whatever
/// wears that badge, so a caller who could write one could draw a link to any
/// thing without the guard that checks it exists. Every item of a list is held
/// to it, and each refusal is paired with a value that reads.
#[test]
fn a_caller_cannot_write_the_stored_mark_into_a_field_value() {
    let one = |value: &str| -> BTreeMap<String, String> {
        [("blocks".to_string(), value.to_string())]
            .into_iter()
            .collect()
    };
    for bad in ["@#k7h2mn", "  @#k7h2mn", "work:sigma, @#k7h2mn"] {
        let refused =
            validate_fields(&one(bad)).expect_err("a value carrying the stored mark is refused");
        assert!(
            matches!(refused, MemoryError::InvalidFact(_)),
            "{bad:?} is refused as an invalid fact: {refused:?}"
        );
    }
    for fine in [
        "work:sigma",
        "mail me @ home",
        "see @#",
        "email a@#b.example",
    ] {
        assert!(
            validate_fields(&one(fine)).is_ok(),
            "{fine:?} does not start an item with the stored mark"
        );
    }
}

/// **The refusal about a thing the build supplies speaks of things.** A
/// session knows things, and the store's rows are not a word it was taught.
#[test]
fn the_supplied_record_refusal_does_not_speak_of_rows() {
    let moved = MemoryError::SuppliedHandle {
        attempted: "view:loops".into(),
    }
    .to_string();
    // "thing" as a whole word: "nothing", which the same refusal says, must not
    // satisfy it.
    assert!(
        moved.contains("view:loops")
            && moved
                .split(|c: char| !c.is_alphanumeric())
                .any(|word| word == "thing"),
        "the rename refusal does not name the thing: {moved}"
    );
    assert!(
        !moved
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word == "row"),
        "the rename refusal speaks of a row: {moved}"
    );
}

/// **A value that is empty or only whitespace takes its key off the thing.**
///
/// The build writes `line ""` and `shelf ""` to mean unset, so the fold reads
/// them that way: an empty write clears like `None`, and a real value sets. One
/// row for each rule, and a key written again after a clear comes back.
#[test]
fn an_empty_or_blank_value_takes_the_key_off_the_thing() {
    let rows: [(&str, Option<&str>, bool); 4] = [
        ("a real value sets", Some("x"), true),
        ("an empty value removes", Some(""), false),
        ("a whitespace value removes", Some("  \t"), false),
        ("a clear removes", None, false),
    ];
    for (rule, value, held) in rows {
        let writes = vec![wrote("probe", 1, Some("first")), wrote("probe", 2, value)];
        let folded = folded_fields(&writes, &[]);
        assert_eq!(folded.contains_key("probe"), held, "{rule}: {folded:?}");
    }
    let again = vec![
        wrote("probe", 1, Some("first")),
        wrote("probe", 2, Some("")),
        wrote("probe", 3, Some("back")),
    ];
    assert_eq!(folded_fields(&again, &[])["probe"], "back");
}

/// **The keys a view reads as its declaration keep a blank**, so the view stays
/// refused rather than running unscoped. A key that is no declaration still
/// clears, and so does one of these on a write with no value.
#[test]
fn a_views_declaration_keys_keep_a_blank() {
    for key in [
        "selects",
        "answers_type",
        "follow_shape",
        "follow_relation",
        "follow_direction",
        "follow_fits_type",
    ] {
        let blank = vec![wrote(key, 1, Some("x")), wrote(key, 2, Some(" "))];
        assert_eq!(
            folded_fields(&blank, &[]).get(key).map(String::as_str),
            Some(" "),
            "{key} written blank"
        );
        let cleared = vec![wrote(key, 1, Some("x")), wrote(key, 2, None)];
        assert!(
            !folded_fields(&cleared, &[]).contains_key(key),
            "{key} cleared"
        );
    }
    let other = vec![wrote("where", 1, Some("x")), wrote("where", 2, Some(" "))];
    assert!(!folded_fields(&other, &[]).contains_key("where"));
}

/// **A number written blank is a bad number, not an absent one.** The fold reads
/// a blank value as unset, so what the numbering sees of a write is the keys the
/// write set blank; a member given one is refused as no number, and a member
/// whose write set no blank key is left unnumbered.
#[test]
fn a_blank_number_on_a_numbered_member_is_refused_not_unset() {
    use super::numbered::{Member, Numbered, refuses_numbering};
    use std::collections::BTreeSet;
    let sign = EntityId("topic:milhouse-moves".into());
    let before = Numbered {
        collection: EntityId("topic:marge-baking".into()),
        key: "number".into(),
        members: vec![Member {
            handle: sign.clone(),
            value: None,
        }],
        issued: BTreeSet::new(),
        withdrawn: BTreeSet::new(),
    };
    let rows: [(&str, &str, bool); 3] = [
        ("an empty number is refused", "", true),
        ("a whitespace number is refused", " \t", true),
        ("a real number is not refused", "7", false),
    ];
    for (rule, written, refused) in rows {
        let fields = BTreeMap::from([("number".to_string(), written.to_string())]);
        // What the fold serves: a blank value is not there.
        let after = folded_fields(&[wrote("number", 1, Some(written))], &[]);
        let mut next = before.clone();
        next.members[0].value = after.get("number").cloned();
        let blank = if types::holds_a_value(&fields["number"]) {
            BTreeSet::new()
        } else {
            BTreeSet::from([sign.clone()])
        };
        assert_eq!(
            matches!(
                refuses_numbering(
                    Some(&before),
                    Some(&next),
                    &BTreeSet::from([sign.clone()]),
                    &blank
                ),
                Some(MemoryError::NotANumber { .. })
            ),
            refused,
            "{rule}"
        );
    }
}

/// **A listing by kind returns the things of that kind and no others, and a pet
/// is a kind of its own.** The kind is read off the handle, so a pet is never
/// listed with the things beside it.
#[tokio::test]
async fn a_listing_by_kind_holds_a_pet_apart_from_a_thing() {
    let (writes, reads, _log) = crate::memory::testing::state_log::state_log();
    for (handle, name) in [("pet:snowball", "Snowball"), ("thing:alpha", "Alpha")] {
        writes
            .add_entity(NewEntity::new(EntityId(handle.into()), name, "fixture"))
            .await
            .unwrap()
            .written()
            .unwrap();
    }
    let listed = |kind| {
        let reads = reads.clone();
        async move {
            reads
                .list_entities(Some(kind))
                .expect("a listing by kind")
                .into_iter()
                .map(|entity| (entity.id.as_str().to_string(), entity.kind))
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(
        listed(EntityKind::PET).await,
        [("pet:snowball".to_string(), EntityKind::PET)],
        "the pet comes back as a pet and the thing does not"
    );
    assert_eq!(
        listed(EntityKind::THING).await,
        [("thing:alpha".to_string(), EntityKind::THING)],
        "a pet is not a thing"
    );
}

/// **A field value naming nobody is blocked and lands nothing**, on a capture and
/// on an edit.
#[tokio::test]
async fn a_field_value_naming_nobody_is_blocked_by_both_writes_and_lands_nothing() {
    let (writes, reads, _log) = crate::memory::testing::state_log::state_log();
    let thing = EntityId("thing:alpha".into());
    writes
        .add_entity(NewEntity::new(thing.clone(), "Alpha", "fixture"))
        .await
        .unwrap()
        .written()
        .unwrap();
    let naming = || [("loaned_to".to_string(), "person:moe".to_string())].into();
    let day = jiff::civil::date(2026, 5, 1);

    let missing = writes
        .capture(build_new_fact(thing.clone(), "lent it to somebody", day).with_fields(naming()))
        .await
        .expect("a miss is an answer, not a failure");
    assert!(
        matches!(&missing, Guarded::Blocked { attempted, .. } if attempted.as_str() == "person:moe"),
        "{missing:?}"
    );
    assert!(reads.recall(&thing).unwrap().is_empty());

    let lent = writes
        .capture(build_new_fact(thing.clone(), "out on loan", day))
        .await
        .unwrap()
        .written()
        .unwrap();
    let edited = writes
        .update_fact(
            &lent.address(),
            build_fact_patch().with_fields(naming()),
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("a miss is an answer, not a failure");
    assert!(
        matches!(&edited, Guarded::Blocked { attempted, .. } if attempted.as_str() == "person:moe"),
        "{edited:?}"
    );
    let held = reads.recall(&thing).unwrap();
    assert_eq!(held.len(), 1);
    assert!(held[0].fields.is_empty(), "{held:?}");
}

/// **The histories of a thing hold every write of each of its claims, oldest
/// first**, and a thing nobody created is a miss rather than an empty history.
#[tokio::test]
async fn the_histories_of_a_thing_hold_each_claims_writes_and_a_ghost_is_a_miss() {
    let (writes, reads, _log) = crate::memory::testing::state_log::state_log();
    let thing = EntityId("thing:alpha".into());
    writes
        .add_entity(NewEntity::new(thing.clone(), "Alpha", "fixture"))
        .await
        .unwrap()
        .written()
        .unwrap();
    let day = jiff::civil::date(2026, 4, 18);
    let mut claims = Vec::new();
    for words in ["said once", "lent to Ralph"] {
        claims.push(
            writes
                .capture(build_new_fact(thing.clone(), words, day))
                .await
                .unwrap()
                .written()
                .unwrap(),
        );
    }
    writes
        .update_fact(
            &claims[1].address(),
            build_fact_patch()
                .with_content(Some("Ralph gave it back".into()))
                .with_provenance(Some(Provenance::Inference)),
            &EntityId("bot:sigma".into()),
        )
        .await
        .unwrap()
        .written()
        .unwrap();

    let batched = reads.claim_histories(&thing).unwrap();
    assert_eq!(batched.len(), 2);
    let words = |at: usize| {
        batched[&claims[at].id]
            .iter()
            .map(|write| write.content.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(words(0), ["said once"]);
    assert_eq!(words(1), ["lent to Ralph", "Ralph gave it back"]);

    let ghost = reads.claim_histories(&EntityId("thing:omega".into()));
    assert!(
        matches!(ghost, Err(MemoryError::UnknownEntity { .. })),
        "{ghost:?}"
    );
}

/// **Each version of a thing says when it was written and by which session**, and
/// a handle that names nothing is a miss rather than an empty history.
#[tokio::test]
async fn an_entity_history_dates_each_version_and_misses_a_ghost() {
    let (writes, reads, _log) = crate::memory::testing::state_log::state_log();
    let thing = EntityId("thing:alpha".into());
    writes
        .add_entity(NewEntity {
            session: Some("s001".into()),
            ..NewEntity::new(thing.clone(), "Alpha", "fixture")
        })
        .await
        .unwrap()
        .written()
        .unwrap();
    writes
        .update_entity(
            &thing,
            build_entity_patch()
                .with_name(Some("Beta".into()))
                .with_session(Some("s002".into())),
        )
        .await
        .unwrap()
        .written()
        .unwrap();

    let versions = reads.entity_history(&thing).unwrap();
    assert_eq!(
        versions
            .iter()
            .map(|version| version.session.clone().unwrap_or_default())
            .collect::<Vec<_>>(),
        ["s001", "s002"]
    );
    assert!(
        versions.iter().all(|version| version.written_at.is_some()),
        "{versions:?}"
    );
    let ghost = reads.entity_history(&EntityId("thing:omega".into()));
    assert!(
        matches!(ghost, Err(MemoryError::UnknownEntity { .. })),
        "{ghost:?}"
    );
}

/// **A case's subject check, over the kinds this build ships.** A store asks its own
/// kinds through [`validate_subject_in`]; a case with no store asks the shipped ones.
pub(crate) fn validate_subject(subject: &EntityId) -> Result<(), MemoryError> {
    validate_subject_in(&kinds::KindSet::shipped(), subject)
}

/// [`validate_subject`], for a write.
pub(crate) fn validate_write_subject(subject: &EntityId) -> Result<(), MemoryError> {
    validate_write_subject_in(&kinds::KindSet::shipped(), subject)
}
