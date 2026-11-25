//! **A bot's rule seats: how many starred rules ride its boot, and the star
//! that would take one too many (rule 591).**
//!
//! Marking a rule to ride the boot is an admission decision, the same as a
//! thought entering a full room. When the seats are full, the star is refused:
//! the refusal names the rules that hold the seats, and the writer unstars one
//! before the new rule can take its place. There is no borrow past full seats.
//! The admission is [`capacity::fits`](super::capacity::fits), the one every
//! bounded container asks.
//!
//! **A bot is never over its seats once this holds**, so its boot carries every
//! starred rule. A store written before it may hold a bot over its seats; that
//! bot's boot carries the newest of them by age, which is when jojobot took each
//! record in, ties broken by the number in its local id. It is never the order a
//! store serves records in, because a store may serve them by local id as text,
//! and as text `f9` comes after `f118`.

use super::capacity::{Fits, fits};
use super::{EntityId, Fact, FactAddress, MemoryError, STAR_ROUTE};

/// **How many of a bot's in-force rules are marked to ride the boot, and the
/// one sentence about it**, shown by the boot once the seats are full.
pub struct CarriedSeats {
    /// How many in-force rules carry `fields.starred == "true"`.
    pub starred: usize,
    /// The sentence to show — present once `starred` reaches the bot's seats.
    pub sentence: String,
}

/// Whether a rule is marked to ride the boot.
pub fn is_starred(rule: &Fact) -> bool {
    rule.fields.get("starred").is_some_and(|v| v == "true")
}

/// Whether a rule names no purpose, so no branch of the charter loads it. A
/// purpose of only spaces names nothing.
pub fn is_unfiled(rule: &Fact) -> bool {
    rule.fields
        .get("purpose")
        .is_none_or(|purpose| purpose.trim().is_empty())
}

/// **How many of a bot's rules in force are off its rules tree**: they name no
/// purpose. `in_force` is [`super::rules_in_force`]'s own answer, so a
/// bookkeeping record is not in it. Seated rules count. The boot's warning,
/// defrag's tree watch and bot health all read this one condition.
pub fn unfiled_rules(in_force: &[Fact]) -> usize {
    in_force.iter().filter(|rule| is_unfiled(rule)).count()
}

/// **A record's age, oldest first.** A record kept before jojobot stamped one
/// is older than every stamped one. The number in the local id breaks a tie,
/// and the id as text only orders two ids that hold no number.
pub fn by_age(a: &&Fact, b: &&Fact) -> std::cmp::Ordering {
    (a.inserted_at, a.id.ordinal(), a.id.as_str()).cmp(&(
        b.inserted_at,
        b.id.ordinal(),
        b.id.as_str(),
    ))
}

/// **Every starred rule**, oldest first. `in_force` is
/// [`super::rules_in_force`]'s answer, in any order.
pub fn starred_by_age(in_force: &[Fact]) -> Vec<&Fact> {
    let mut starred: Vec<&Fact> = in_force.iter().filter(|rule| is_starred(rule)).collect();
    starred.sort_by(by_age);
    starred
}

/// **The starred rules that hold a seat**, oldest first: every one of them when
/// they fit, the newest `seats` of them by age when a bot is over.
pub fn seated(in_force: &[Fact], seats: usize) -> Vec<&Fact> {
    let mut starred = starred_by_age(in_force);
    let from = starred.len().saturating_sub(seats);
    starred.split_off(from)
}

/// **How many rules a bot over its seats has to unstar to fit**, 0 for a bot
/// within them.
pub fn unstar_to_fit(in_force: &[Fact], seats: usize) -> usize {
    in_force
        .iter()
        .filter(|rule| is_starred(rule))
        .count()
        .saturating_sub(seats)
}

/// **The refusal for a write that stars one more of `bot`'s rules**, or
/// `None` when the seats have room. `in_force` is the bot's rules in force
/// before the write, and `written` the rule the write stars, when it already
/// exists: a rule that is already starred takes no new seat, so editing it is
/// never refused here.
pub fn refuses_a_star(
    bot: &EntityId,
    in_force: &[Fact],
    written: Option<&FactAddress>,
    seats: usize,
) -> Option<MemoryError> {
    if written.is_some_and(|address| {
        in_force
            .iter()
            .any(|rule| &rule.address() == address && is_starred(rule))
    }) {
        return None;
    }
    let starred = in_force.iter().filter(|rule| is_starred(rule)).count();
    match star_has_no_seat(seats, starred) {
        false => None,
        true => Some(MemoryError::SeatsFull {
            subject: bot.to_string(),
            seats,
            starred,
            // **Every starred rule, not only the ones that hold a seat.** A bot over its
            // seats must unstar `starred + 1 - seats` rules, so the refusal shows all of
            // them and never asks for more choices than it lists.
            seated: starred_by_age(in_force).into_iter().cloned().collect(),
        }),
    }
}

/// **Whether one more star finds no seat**, given how many are in use. The
/// decision over a count, so a caller that holds the rules in any shape asks the
/// one admission.
pub fn star_has_no_seat(seats: usize, starred: usize) -> bool {
    matches!(fits(seats, starred, 1, false), Fits::No)
}

/// **A seat count a write names, as a number or as the refusal it earns.** A count
/// that is no whole number above zero is refused before any read.
pub fn seat_count_written(written: Option<&str>) -> Result<Option<usize>, MemoryError> {
    match written {
        None => Ok(None),
        Some(written) => match written.trim().parse::<usize>() {
            Ok(seats) if seats > 0 => Ok(Some(seats)),
            _ => Err(MemoryError::InvalidFact(format!(
                "rule_seats holds a whole number above zero, and '{written}' is not one"
            ))),
        },
    }
}

/// **What a refused star says to do**, in one place so the skill that shows a
/// bot how to fit more rules than seats can be named here too (rule 593).
pub fn seats_full_how_to_proceed(
    subject: &str,
    seats: usize,
    starred: usize,
    verb: &str,
) -> String {
    let unstar = starred + 1 - seats;
    let which = match unstar {
        1 => "one of the starred rules above".to_string(),
        n => format!("{n} of the starred rules above, each"),
    };
    format!(
        "Nothing was written: '{subject}' has {seats} seats and {starred} starred rules, and a \
         star never pushes a rule off by itself. Unstar {which} with update_fact on its \
         address and fields {{starred: \"false\"}}, then re-call {verb}. A seat is for a rule \
         that binds on every turn; a rule that binds at one moment belongs where that moment \
         is."
    )
}

/// `in_force` is [`super::rules_in_force`]'s own answer, in any order.
///
/// `None` short of `seats` starred rules: there is
/// nothing to say yet, and a caller under the cap gets no sentence at all.
pub fn carried_seats_status(in_force: &[Fact], seats: usize) -> Option<CarriedSeats> {
    let count = in_force.iter().filter(|rule| is_starred(rule)).count();
    if count < seats {
        return None;
    }
    Some(CarriedSeats {
        starred: count,
        sentence: format!(
            "This identity has {count} rules starred to ride the boot, and only {} seats \
             exist. The seats are for rules that bind on every turn; a rule that binds at one \
             moment is better carried by what is read at that moment, such as a skill fetched \
             for that job. {}",
            seats, STAR_ROUTE,
        ),
    })
}

#[cfg(test)]
mod unfiled_tests {
    use super::*;
    use crate::memory::{FactId, FactStatus, Provenance, Standing};

    /// One claim on the fixture bot, as a read of it serves the claim.
    fn record(id: &str, words: &str, fields: &[(&str, &str)], sets: &[&str]) -> Fact {
        let bot = EntityId("bot:smithers".into());
        Fact {
            app_stamp: None,
            written_by_another: false,
            sets: sets.iter().map(|key| key.to_string()).collect(),
            reaching: Default::default(),
            field_links: Default::default(),
            id: FactId(id.into()),
            home: bot.clone(),
            subject: bot,
            content: words.into(),
            details: None,
            provenance: Provenance::Inference,
            standing: Standing::Open,
            status: FactStatus::Active,
            recorded_at: jiff::civil::date(2026, 7, 1),
            happened_at: None,
            happened_through: None,
            edge: None,
            fields: fields
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
            refs: Vec::new(),
            derived_from: None,
            stands_for: Vec::new(),
            inserted_at: None,
            stale_after: None,
            receipt: None,
        }
    }

    fn filed(rule: &Fact, purpose: Option<&str>) -> Fact {
        let mut rule = rule.clone();
        rule.fields.remove("purpose");
        if let Some(purpose) = purpose {
            rule.fields.insert("purpose".into(), purpose.into());
        }
        rule
    }

    /// The fixture bot holds two rules, one starred, and three bookkeeping records.
    fn the_rules_in_force() -> (Vec<Fact>, Vec<Fact>) {
        let records = vec![
            record("f1", "A carried rule", &[("starred", "true")], &[]),
            record("f2", "An unseated rule", &[], &[]),
            record(
                "f3",
                "Reviewed @bot:smithers.",
                &[("review_mark", "true")],
                &[],
            ),
            record(
                "f4",
                "What this bot is working on now",
                &[("working_on", "work:delta")],
                &["working_on"],
            ),
            record(
                "f5",
                "Set example_mode on @bot:smithers.",
                &[("example_mode", "on")],
                &["example_mode"],
            ),
        ];
        let rules = crate::memory::rules_in_force(&records);
        assert_eq!((records.len(), rules.len()), (5, 2));
        (records, rules)
    }

    #[test]
    fn the_count_is_the_rules_in_force_that_name_no_purpose() {
        let (_, rules) = the_rules_in_force();
        let seated = rules.iter().find(|rule| is_starred(rule)).unwrap();
        let unseated = rules.iter().find(|rule| !is_starred(rule)).unwrap();
        assert_eq!(unfiled_rules(&[]), 0);
        let on_the_tree = [filed(seated, Some("boot")), filed(unseated, Some("mail"))];
        assert_eq!(unfiled_rules(&on_the_tree), 0);
        let one_seated = [filed(seated, None), filed(unseated, Some("mail"))];
        assert_eq!(unfiled_rules(&one_seated), 1);
        let three = [
            filed(seated, None),
            filed(unseated, None),
            filed(unseated, Some("  ")),
            filed(unseated, Some("mail")),
        ];
        assert_eq!(unfiled_rules(&three), 3);
    }

    /// The fixture's bookkeeping records name no purpose either, and are not counted.
    #[test]
    fn a_bookkeeping_record_is_not_counted() {
        let (records, rules) = the_rules_in_force();
        assert!(records.iter().all(is_unfiled));
        assert_eq!(unfiled_rules(&rules), 2);
    }
}
