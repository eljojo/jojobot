//! **The words about the due moment**: which keys set it, and why no caller writes it.

use super::written::{Landed, SentKeys};
use super::*;
use crate::answer::compose::Layer;
use jojobot_domain::attention::{self, FallsDue};

/// Keys in words: each as code, the last one behind `last`.
fn named(keys: &[&str], last: &str) -> String {
    match keys.split_last() {
        None => String::new(),
        Some((only, [])) => format!("`{only}`"),
        Some((tail, rest)) => format!("`{}` {last} `{tail}`", rest.join("`, `")),
    }
}

/// **Which keys make a thing fall due, in words**, built from the keys the owed read asks, and
/// from the kinds and the word that finish a piece of work.
///
/// **The bag is named in the first sentence**: a key sent under `fields` stays on its claim and
/// moves nothing, so a caller told which keys act has to be told where they act. The last sentence
/// says what every other key is, because the whole text exists for the model that reads "a key
/// you invent is kept" and takes it to mean the key will be acted on.
pub(crate) fn what_makes_a_thing_fall_due() -> String {
    use jojobot_domain::memory::kinds::{FINISHED, STATUS, finishing_kinds};
    let days = attention::NAMED_DAYS.each_ref().map(|day| day.key);
    format!(
        "A date under {} in `sets` makes a thing fall due on that day; `{}` beside one ends it. {} \
         together set when a thing falls due; `{}` beside them changes it. A {} whose `{STATUS}` \
         is `{FINISHED}` is not owed, and its dates stay on it. Every other key is kept as written \
         and acts on nothing: it never makes a thing fall due or appear in what is owed.",
        named(&days, "or"),
        attention::ENDED,
        named(&attention::SCHEDULE_KEYS, "and"),
        attention::OUTCOME,
        named(&finishing_kinds(), "or"),
    )
}

/// **The keys that describe their own claim, named for the model writing one.**
/// They never fold onto the thing the claim is about, so the sentence also says
/// how to read them back and how to find a claim by them. The names come from
/// the shipped `record-labels` type, so a seventh is named with no edit.
pub(crate) fn what_describes_its_claim() -> String {
    let keys = crate::seed::describing_keys();
    let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
    format!(
        "{} describe their own claim and never fold onto the thing: read them back with \
         `facts: true`, and find by them with a `fields` filter with `scope: record`.",
        named(&keys, "and"),
    )
}

impl Landed<'_> {
    /// **What a write's receipt says about reach.** The keys of the claim that
    /// reached the thing it is about, told apart from the ones that stayed on the
    /// record because they only describe it or were sent as its own fields; and,
    /// for a key the caller sent as one of the claim's own fields that the thing's
    /// kind or a carrier reads off the thing, a hint that it belongs in `sets`.
    ///
    /// The keys are read from what the store kept, never from a list of names. A
    /// key a call did not send is never hinted, and neither is one the store let
    /// reach (a record from before own fields stayed): it reached.
    pub(super) fn reach(&self, fact: &Fact, sent: &SentKeys) -> Vec<Layer> {
        use jojobot_domain::memory::entries;
        let labels = crate::seed::describing_keys();
        let off = self.now.keys_kept_by(&fact.address());
        // **A record that is not active is off the thing**, so a key written with an archive
        // stays on the record whatever its class, and no advice is given on it: `sets` would not
        // reach the thing from it either.
        let active = fact.status == FactStatus::Active;
        let places = entries::places_its_records(fact.home.kind());
        let (mut describing, mut kept, mut reached) = (Vec::new(), Vec::new(), Vec::new());
        // A key the server minted was not sent by the caller. Only a list or a document mints one;
        // on any other kind the same spelling is the caller's own key.
        for key in (fact.fields.keys()).filter(|key| !(places && entries::is_minted_key(key))) {
            let group = match key {
                key if labels.contains(key) => &mut describing,
                key if off.contains(key) || !active => &mut kept,
                _ => &mut reached,
            };
            group.push(key.clone());
        }
        // **Told first, for every key this call sent as an own field that stayed**. The keys that
        // only label a claim are not in `kept`: "send it in sets" would be wrong for them.
        let told: Vec<&String> = (sent.own.iter())
            .filter(|key| active && kept.contains(key))
            .collect();
        let read = self.call.server.keys_read_off_a_thing(&fact.subject);
        let to_move: Vec<&str> = (told.iter())
            .filter(|key| read.contains(**key))
            .map(|key| key.as_str())
            .collect();
        let mut layers = Vec::from_iter(crate::answer::keys_stayed_off_the_thing(
            &fact.subject,
            &told,
        ));
        layers.extend(self.keys_missed(fact, &sent.sets, &reached));
        layers.extend(crate::answer::reach_layers(
            reached,
            [describing, kept].concat(),
        ));
        if !to_move.is_empty() {
            let (it, they) = match to_move.len() {
                1 => ("it", "it"),
                _ => ("them", "they"),
            };
            layers.push(crate::answer::hint(format!(
                "{} sent as the claim's own fields, and the thing's kind or a carrier reads \
                 {it} off the thing. A claim's own fields stay on the claim, so {they} did not \
                 reach the thing: send {it} in `sets` instead.",
                to_move.join(", "),
            )));
        }
        layers
    }

    /// Warn when recall refuses the saved question as too broad. A caller can
    /// still narrow it by sending a selection beside the view.
    pub(super) fn view_narrows_nothing(&self, subject: &EntityId) -> Option<Layer> {
        if subject.kind() != Some(EntityKind::VIEW) {
            return None;
        }
        let asked = super::recall::RecallArgs {
            view: Some(subject.to_string()),
            ..Default::default()
        };
        match asked
            .question(&self.now, self.today)
            .and_then(|query| query.sound(&self.now))
        {
            Err(MemoryError::Declined(why)) if why.code == "ViewNarrowsNothing" => {
                let say = format!("{}. Asked as it is, the view is refused.", why.say);
                Some(Layer::core("narrows_nothing_note", say))
            }
            _ => None,
        }
    }
}

impl Jojobot {
    /// **The keys a thing of this subject's kind, or a carrier, reads off the
    /// thing**: the keys its kind declares, and the keys that make it fall due.
    fn keys_read_off_a_thing(&self, subject: &EntityId) -> std::collections::BTreeSet<String> {
        let mut keys: std::collections::BTreeSet<String> =
            attention::read_keys().into_iter().map(Into::into).collect();
        let of_kind = subject.kind();
        let of_kind = of_kind.map(|kind| jojobot_domain::memory::kinds::keys_of(kind.as_token()));
        keys.extend(of_kind.into_iter().flatten().map(|field| field.key));
        keys
    }

    /// **The refusal for a caller that writes or clears the stored due moment.**
    ///
    /// It is jojobot's own: set from the keys that make a thing fall due, kept
    /// current by every write to them. A hand-written copy is not read by the
    /// per-kind question and a cleared one drops the thing out of the cross-kind
    /// one, so the two reads then disagree about what is owed. The way to move
    /// or remove it is to change or clear the key it comes from.
    ///
    /// `sent` and `cleared` are what the CALLER sent, taken before jojobot adds
    /// its own computed copy.
    ///
    /// **A clear is let through when nothing makes the thing fall due.** The
    /// refusal tells the caller to clear the key the moment came from, and a
    /// thing holding a `due_on` with no such key has none to clear: the stored
    /// moment is a leftover of a write the deployed code once allowed, and the
    /// advice would loop. A write of it is refused either way.
    pub(crate) fn refuses_a_hand_written_due_moment(
        &self,
        subject: &EntityId,
        held: std::collections::BTreeMap<String, String>,
        sent: &std::collections::BTreeMap<String, String>,
        cleared: &[String],
    ) -> Option<Answer> {
        let sent: std::collections::BTreeMap<String, String> = sent
            .iter()
            .map(|(k, v)| (k.trim().to_string(), v.clone()))
            .collect();
        let key = attention::DUE_ON;
        let writes = sent.contains_key(key);
        if !writes && !cleared.iter().any(|k| k.trim() == key) {
            return None;
        }
        if !writes && attention::falls_due(&held).is_none() {
            return None;
        }
        // **What makes the thing fall due once this write lands**, so the way out
        // named is the one that works for it.
        let mut projected = held;
        projected.extend(sent.iter().map(|(k, v)| (k.clone(), v.clone())));
        let setting: Vec<&str> = attention::due_keys().collect();
        let finished = if jojobot_domain::memory::kinds::holds_columns(subject.kind_token()) {
            format!(
                " If the work is finished, set `{}` to `{}`: it keeps its dates and stops \
                 falling due.",
                jojobot_domain::memory::kinds::STATUS,
                jojobot_domain::memory::kinds::FINISHED,
            )
        } else {
            String::new()
        };
        let ended = attention::ENDED;
        let way_out = match attention::falls_due(&projected) {
            // **The day is optional, so both routes work and only one keeps it.**
            // Ending is named first, because clearing the source erases the date.
            Some(FallsDue::On(day)) if day.optional => format!(
                "To end the owing and keep the day, write '{ended}' with a word saying how it \
                 ended, for example {}: the day stays on the thing and jojobot removes '{key}' \
                 with it. To remove it and erase the day too, clear the one it came from, and \
                 jojobot removes '{key}' with it.",
                day.ends.join(", "),
            ),
            Some(FallsDue::On(day)) => format!(
                "To remove it, write '{ended}' as one of {}: this one keeps its day, so ending it \
                 is how it stops falling due, and jojobot removes '{key}' with it.",
                day.ends.join(", "),
            ),
            _ => format!(
                "To remove it, clear the one it came from, and jojobot removes '{key}' with it."
            ),
        };
        Some(blocked_body(
            "RefusesAHandWrittenDueMoment",
            subject,
            &[],
            format!(
                "Nothing was written. '{key}' is jojobot's own key and a caller does not {}. \
                 jojobot sets it from the day a thing carries and keeps it current. The keys \
                 that set a due day are {}. To move it, change one of them. {way_out}{finished}",
                if writes { "write it" } else { "clear it" },
                setting.join(", "),
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::with_args;
    use serde_json::json;
    use std::collections::BTreeMap;

    fn projected_due_fields(
        held: &BTreeMap<String, String>,
        incoming: &BTreeMap<String, String>,
        cleared: &[String],
    ) -> BTreeMap<String, String> {
        let mut projected = held.clone();
        for key in cleared {
            projected.remove(key);
        }
        for (key, value) in incoming {
            if jojobot_domain::memory::types::holds_a_value(value) {
                projected.insert(key.clone(), value.clone());
            } else {
                projected.remove(key);
            }
        }
        projected
    }

    #[tokio::test]
    async fn a_view_write_names_when_the_view_narrows_nothing() {
        use crate::harness::*;
        use crate::memory::testing::*;
        for (kind, sets, note) in [
            ("view", serde_json::json!({"shows": "facts"}), true),
            ("view", serde_json::json!({"selects": "thing"}), false),
            ("thing", serde_json::json!({}), false),
        ] {
            let jojobot = handler();
            let mut args = add_args(kind, "alpha", "Alpha");
            args["root"] = serde_json::json!(true);
            args["sets"] = sets;
            let answer = json_of(&jojobot.call("add_entity", args).await.unwrap());
            assert_ne!(answer["status"], "blocked", "{answer}");
            assert_eq!(
                answer.get("narrows_nothing_note").is_some(),
                note,
                "{answer}"
            );
            if note {
                let said = answer["narrows_nothing_note"].as_str().unwrap();
                assert!(
                    said.contains("view:alpha") && !said.contains('\n') && !said.contains("  "),
                    "{said}"
                );
            }
        }
    }

    #[test]
    fn due_source_projection_clears_blank_and_removed_sources() {
        let fields = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect()
        };
        let today = "2026-09-01".parse().unwrap();
        let replacement = "2026-10-01".parse().unwrap();
        let mut failures = Vec::new();
        for (source, due, held) in [
            (
                "decide_by",
                "2026-08-01",
                fields(&[("decide_by", "2026-08-01")]),
            ),
            (
                "runs_out",
                "2026-08-01",
                fields(&[("runs_out", "2026-08-01")]),
            ),
            (
                "promised_by",
                "2026-08-01",
                fields(&[("promised_by", "2026-08-01")]),
            ),
            (
                "counts_from",
                "2026-08-08",
                fields(&[
                    ("cadence_days", "7"),
                    ("advances_from", "check_in_date"),
                    ("counts_from", "2026-08-01"),
                ]),
            ),
        ] {
            let existing = Some(due.parse().unwrap());
            let mut before = held.clone();
            before.insert("due_on".into(), due.into());
            let moved = |incoming: &BTreeMap<String, String>, cleared: &[String]| {
                attention::day_held_after(
                    "thing",
                    &before,
                    &projected_due_fields(&held, incoming, cleared),
                    &BTreeMap::new(),
                    today,
                )
            };
            for (route, incoming, cleared) in [
                ("blank sets", fields(&[(source, "")]), vec![]),
                ("clear_fields", BTreeMap::new(), vec![source.to_string()]),
            ] {
                let actual = moved(&incoming, &cleared);
                if actual.is_some() {
                    failures.push(format!("{source}/{route}: {actual:?}"));
                }
            }
            let mut replaced: BTreeMap<String, String> = held
                .keys()
                .map(|key| (key.clone(), String::new()))
                .collect();
            replaced.insert("decide_by".into(), "2026-10-01".into());
            let actual = moved(&replaced, &[]);
            if actual != Some(replacement) {
                failures.push(format!("{source}/replacement: {actual:?}"));
            }
            let ending = if source == "counts_from" {
                held.keys()
                    .map(|key| (key.clone(), String::new()))
                    .collect()
            } else {
                fields(&[("ended", "delivered")])
            };
            let actual = moved(&ending, &[]);
            if actual.is_some() {
                failures.push(format!("{source}/ended: {actual:?}"));
            }
            assert_eq!(
                moved(&fields(&[("note", "unchanged")]), &[]),
                existing,
                "an unrelated write keeps {source}"
            );
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// **The text says which word acts beside which keys.** `ended` is named
    /// beside the dates it ends, `outcome` beside the loop's schedule, and a
    /// word that does not end a thing is not said to end it. A
    /// generator that listed the words together would name both and pass a
    /// bare containment check, so the position is read.
    #[test]
    fn each_word_is_named_beside_the_keys_it_acts_with() {
        let text = what_makes_a_thing_fall_due();
        let at = |needle: &str| {
            text.find(needle)
                .unwrap_or_else(|| panic!("{needle}: {text}"))
        };
        let dates_end = at("`ended` beside one ends it");
        assert!(
            at("`runs_out`") < dates_end,
            "the dates come before their word: {text}"
        );
        let loop_word = at("`outcome` beside them changes it");
        assert!(
            at("`snoozed_until`") < loop_word && dates_end < loop_word,
            "a loop's word follows the loop's keys: {text}"
        );
    }

    #[tokio::test]
    async fn a_hand_written_due_moment_names_the_ending_for_its_kind() {
        let jojobot = crate::harness::handler();
        for (subject, key, finished) in [
            ("work:phi", "decide_by", true),
            ("project:atlas", "decide_by", true),
            ("promise:return-the-wrench", "promised_by", false),
        ] {
            let sent = [
                (key.into(), "2026-01-16".into()),
                ("due_on".into(), "2026-01-16".into()),
            ]
            .into();
            let answer = jojobot
                .refuses_a_hand_written_due_moment(
                    &EntityId(subject.into()),
                    Default::default(),
                    &sent,
                    &[],
                )
                .unwrap();
            let text = crate::answer::compose::compose(
                &answer,
                crate::answer::compose::Budget::of_setting(false),
                &Default::default(),
                None,
            )
            .served
            .to_string();
            assert!(text.contains(key), "{text}");
            assert_eq!(text.contains("done"), finished, "{text}");
            assert!(text.contains("'ended'"), "{text}");
            // A promise keeps its day, so clearing the day is offered for the others alone.
            let clears = text.contains("clear the one it came from");
            assert_eq!(clears, key != "promised_by", "{text}");
        }
    }

    #[tokio::test]
    async fn an_own_field_hint_names_the_kind_key_and_not_the_label() {
        use crate::memory::testing::*;
        let jojobot = crate::harness::handler();
        // Lessons are paid from the room a hint waits for, so the case gives all of it.
        let roomy = crate::settings::TokenSaving::with_budget(crate::answer::compose::Budget {
            layers: usize::MAX,
            ceiling: usize::MAX,
        });
        let body = crate::settings::CALL_BUDGET
            .scope(
                roomy,
                capture_ok(
                    &jojobot,
                    with_args(
                        capture_args("work:phi", "a claim with own fields"),
                        json!({"fields": {"status": "next", "label": "watch"}}),
                    ),
                ),
            )
            .await;
        let hint = body["hint"]
            .as_str()
            .expect("the kind reads status off the thing");
        assert!(hint.contains("status"), "{body}");
        assert!(!hint.contains("label"), "{body}");
    }
}
