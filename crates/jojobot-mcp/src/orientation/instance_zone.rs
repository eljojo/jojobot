//! **The zone the instance's operator lives in, held as data on the instance's
//! own record** and read when a session sends none.
//!
//! A session that boots with no `timezone` used to be answered in UTC, so it
//! disagreed with its operator about the day for part of every twenty-four
//! hours unless it had been told to send one. The operator writes the zone once
//! and every run that sends none is answered in it. A run that sends one still
//! wins. Nothing here names a zone: the software holds a handle and a key.

use super::*;
use std::collections::BTreeMap;

use jojobot_domain::log::claims::Reads;

/// The record the instance holds about itself. The operator creates it and
/// writes [`INSTANCE_ZONE_KEY`] on it once.
pub(crate) const INSTANCE_RECORD: &str = jojobot_domain::memory::INSTANCE_RECORD;

/// The key on [`INSTANCE_RECORD`] that holds the zone, as an IANA name.
pub(crate) use jojobot_query_api::words::ZONE_KEY as INSTANCE_ZONE_KEY;

/// The key on [`INSTANCE_RECORD`] that holds the operator, as the handle of a
/// person. A work thing that waits on the operator holds the same handle under
/// `waiting_on`.
pub(crate) const INSTANCE_OPERATOR_KEY: &str = jojobot_domain::memory::OPERATOR;

/// What the instance's record says about its zone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum InstanceZone {
    /// The record or the key is absent.
    Unset,
    /// The key holds a value this build cannot resolve as a zone.
    Unresolvable(String),
    /// A zone this build resolves, by its IANA name.
    Set(String),
}

impl InstanceZone {
    /// The IANA name of the zone, when the record holds one this build resolves.
    pub(crate) fn name(&self) -> Option<&str> {
        match self {
            InstanceZone::Set(name) => Some(name),
            _ => None,
        }
    }
}

/// **What the instance's record holds for its zone**, asked of a Memory
/// directly so a reader that is not a [`Jojobot`] can ask too.
pub(crate) async fn instance_zone_of(reads: &Reads) -> InstanceZone {
    instance_zone_from(&reads.instance_fields())
}

pub(crate) fn instance_zone_from(fields: &BTreeMap<String, String>) -> InstanceZone {
    match fields.get(INSTANCE_ZONE_KEY).map(|raw| raw.trim()) {
        None | Some("") => InstanceZone::Unset,
        Some(raw) => match jiff::tz::TimeZone::get(raw) {
            Ok(zone) => InstanceZone::Set(zone.iana_name().unwrap_or(raw).to_string()),
            Err(_) => InstanceZone::Unresolvable(raw.to_string()),
        },
    }
}

/// **The zone a read that states none is answered in**: the instance's, and UTC
/// when the instance holds none or one this build cannot resolve, because a
/// day-grained call must still be answered. One answer for every unzoned read, public so the operator's window reads the day
/// the same way the verbs do.
pub async fn unzoned_frame(reads: &Reads) -> jiff::tz::TimeZone {
    frame_of_fields(&reads.instance_fields())
}

pub use jojobot_query_api::words::{frame_of_fields, operator_is_not_a_person};

impl Jojobot {
    /// **What the instance's record holds for its zone.**
    pub(crate) async fn instance_zone(&self) -> InstanceZone {
        instance_zone_of(&self.reads).await
    }

    /// The frame an unzoned read is answered in; see [`unzoned_frame`].
    pub(crate) async fn unzoned_frame(&self) -> jiff::tz::TimeZone {
        unzoned_frame(&self.reads).await
    }
}

/// **The sentence that says the operator has no entity yet, and which two
/// writes make one.** The boot carries it as its operator line and a post to a
/// person who is not named carries it as the way forward, so the two cannot
/// tell a caller different things.
pub(crate) fn no_operator_yet() -> String {
    format!(
        "no entity yet: add_entity a person, then capture {INSTANCE_OPERATOR_KEY} in sets on \
         {INSTANCE_RECORD}"
    )
}

pub use jojobot_query_api::{OperatorIs, operator_of};

impl Jojobot {
    /// **The boot's one line about the operator**: the handle the instance's
    /// record holds under [`INSTANCE_OPERATOR_KEY`], or a sentence saying there
    /// is no entity yet and which two writes make one. A record that is absent
    /// and a key that is absent say the same thing.
    /// One core layer under `operator`.
    pub(crate) fn operator_value_from(fields: &BTreeMap<String, String>) -> String {
        match OperatorIs::of(fields) {
            OperatorIs::Person(operator) => operator.0,
            OperatorIs::NotAPerson(held) => operator_is_not_a_person(&held),
            OperatorIs::Nobody => no_operator_yet(),
        }
    }
}

jojobot_domain::closed_set! {
    /// **Where a run's zone came from**, as the boot says it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum ZoneFrom {
        /// The session sent it on this call.
        Session => "session",
        /// The session sent none, and the instance's record holds one.
        Instance => "instance",
        /// A resumed run keeps the zone it already had.
        Run => "run",
        /// Neither the session nor the instance named one: UTC.
        Default => "default",
    }

    fn token;
}

/// **The zone a boot used and where it came from**, for the boot's answer. It
/// is kept to those two words because the anonymous boot is near its ceiling;
/// the essay says where the operator writes a zone. A value on the record that
/// is no zone is named, because nothing else would tell the operator it failed.
/// One core layer under `timezone`.
pub(crate) fn zone_layers(
    zone: Option<&str>,
    from: ZoneFrom,
    instance: &InstanceZone,
) -> Vec<crate::answer::compose::Layer> {
    let mut answer = serde_json::json!({
        "zone": zone.unwrap_or(crate::memory::parse::FALLBACK_ZONE),
        "from": from.token(),
    });
    // **A zone the session sent that is not the instance's is said once, naming
    // both.** A sent zone wins, so a guessed one moves what today means for the
    // whole run and nothing else would show it. The boot is not refused for it.
    if let (ZoneFrom::Session, Some(sent), Some(held), Some(object)) =
        (from, zone, instance.name(), answer.as_object_mut())
        && sent != held
    {
        object.insert(
            "note".into(),
            format!(
                "this run sent {sent} and the instance holds {held}; the sent zone decides this \
                 run's days. Omit timezone to be answered in {held}."
            )
            .into(),
        );
    }
    if let (ZoneFrom::Default, InstanceZone::Unresolvable(raw), Some(object)) =
        (from, instance, answer.as_object_mut())
    {
        object.insert(
            "note".into(),
            format!(
                "{INSTANCE_ZONE_KEY} on {INSTANCE_RECORD} is {raw:?}, no zone this build knows"
            )
            .into(),
        );
    }
    vec![crate::answer::compose::Layer::core("timezone", answer)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::with_args;
    use crate::harness::*;
    use crate::memory::testing::*;
    use serde_json::json;

    /// The day it is right now in a zone.
    fn day_in(zone: &str) -> String {
        jiff::Timestamp::now()
            .to_zoned(jiff::tz::TimeZone::get(zone).expect("a zone this build resolves"))
            .date()
            .to_string()
    }

    /// **A zone whose day is not UTC's at this moment**, so a day stamped in it
    /// cannot be mistaken for the fallback. One of the two widest zones always
    /// qualifies, whatever hour this runs at.
    fn a_zone_whose_day_is_not_utcs() -> &'static str {
        ["Etc/GMT+12", "Pacific/Kiritimati"]
            .into_iter()
            .find(|zone| day_in(zone) != day_in("UTC"))
            .expect("one of the widest zones is on another day than UTC")
    }

    /// **The other of the two widest zones**, so a session's own zone and the
    /// instance's are two different ones whichever was chosen first.
    fn the_other_wide_zone(zone: &str) -> &'static str {
        ["Etc/GMT+12", "Pacific/Kiritimati"]
            .into_iter()
            .find(|other| *other != zone)
            .expect("two zones")
    }

    /// Write the zone onto the instance's record, the way the operator does.
    async fn the_operator_sets_the_zone(jojobot: &Jojobot, zone: &str) {
        let mut args = capture_args(INSTANCE_RECORD, "where the operator lives");
        args["provenance"] = serde_json::json!("testimony");
        args["sets"] = serde_json::json!({(INSTANCE_ZONE_KEY.to_string()): zone.to_string()});
        capture_ok(jojobot, args).await;
    }

    async fn stamped_with_no_date(jojobot: &Jojobot, sid: &str) -> String {
        let mut args = capture_args("person:milhouse", "no date on this one");
        args["sid"] = serde_json::json!(sid.to_string());
        args["recorded_at"] = serde_json::json!(null);
        capture_held(jojobot, args).await["recorded_at"]
            .as_str()
            .expect("a capture is stamped with a day")
            .to_string()
    }

    /// **A boot that sends no zone is answered in the instance's, and says
    /// so.** The day a capture gets is the instance zone's own day, which is
    /// not UTC's, so nothing here passes by the hour it runs at.
    #[tokio::test]
    async fn a_boot_with_no_zone_resolves_days_in_the_instances_zone() {
        let jojobot = handler();
        make_bot(&jojobot, "otto").await;
        ensure(&jojobot, "person:milhouse").await;
        let zone = a_zone_whose_day_is_not_utcs();
        the_operator_sets_the_zone(&jojobot, zone).await;

        let body = boot_answering_dated(&jojobot, "otto", "new", None, None).await;
        assert_eq!(body["timezone"]["zone"], zone, "{body}");
        assert_eq!(body["timezone"]["from"], "instance", "{body}");
        let sid = sid_of(&body).unwrap_or_else(|| panic!("a boot with a handle: {body}"));
        assert_eq!(stamped_with_no_date(&jojobot, &sid).await, day_in(zone));
    }

    /// **A session that sends a zone wins over the instance's**, and the answer
    /// says it came from the session.
    #[tokio::test]
    async fn a_zone_the_session_sends_wins_over_the_instances() {
        let jojobot = handler();
        make_bot(&jojobot, "otto").await;
        ensure(&jojobot, "person:milhouse").await;
        let instance = a_zone_whose_day_is_not_utcs();
        let sent = the_other_wide_zone(instance);
        the_operator_sets_the_zone(&jojobot, instance).await;

        let body = boot_answering_dated(&jojobot, "otto", "new", None, Some(sent)).await;
        assert_eq!(body["timezone"]["zone"], sent, "{body}");
        assert_eq!(body["timezone"]["from"], "session", "{body}");
        let sid = sid_of(&body).unwrap_or_else(|| panic!("a boot with a handle: {body}"));
        assert_eq!(stamped_with_no_date(&jojobot, &sid).await, day_in(sent));
    }

    /// **An instance whose operator set no zone says so and answers in UTC**, as
    /// every instance did. The essay a full boot carries names the record and the
    /// key that set one.
    #[tokio::test]
    async fn an_instance_with_no_zone_says_so_and_uses_utc() {
        let jojobot = handler();
        make_bot(&jojobot, "otto").await;
        ensure(&jojobot, "person:milhouse").await;

        let body = boot_answering_dated(&jojobot, "otto", "new", None, None).await;
        assert_eq!(body["timezone"]["zone"], "UTC", "{body}");
        assert_eq!(body["timezone"]["from"], "default", "{body}");
        let sid = sid_of(&body).unwrap_or_else(|| panic!("a boot with a handle: {body}"));
        assert_eq!(stamped_with_no_date(&jojobot, &sid).await, day_in("UTC"));

        let essay = crate::orientation::essay::testing::orientation();
        assert!(
            essay.contains(INSTANCE_RECORD) && essay.contains(INSTANCE_ZONE_KEY),
            "the essay names the record and the key that set a zone"
        );
    }

    /// **A value on the record that is no zone is said, not guessed at.** The
    /// run is answered in UTC and the note says the value did not resolve.
    #[tokio::test]
    async fn a_value_that_is_no_zone_is_said_and_answers_in_utc() {
        let jojobot = handler();
        make_bot(&jojobot, "otto").await;
        the_operator_sets_the_zone(&jojobot, "Not/A_Zone").await;

        let body = boot_answering_dated(&jojobot, "otto", "new", None, None).await;
        assert_eq!(body["timezone"]["zone"], "UTC", "{body}");
        assert_eq!(body["timezone"]["from"], "default", "{body}");
        let note = body["timezone"]["note"].as_str().unwrap_or_default();
        assert!(
            note.contains("Not/A_Zone"),
            "the bad value is named: {body}"
        );
    }

    /// **A resume that sends none keeps the zone the run had**, rather than
    /// moving it to the instance's.
    #[tokio::test]
    async fn a_resume_that_sends_no_zone_keeps_the_runs_own() {
        let jojobot = handler();
        make_bot(&jojobot, "otto").await;
        ensure(&jojobot, "person:milhouse").await;
        let instance = a_zone_whose_day_is_not_utcs();
        let own = the_other_wide_zone(instance);
        the_operator_sets_the_zone(&jojobot, instance).await;
        let sid = booted_in(&jojobot, "otto", own, Some("new")).await;
        // The card is lazy: a first write is what puts the run on the board.
        stamped_with_no_date(&jojobot, &sid).await;

        let body = boot_answering_dated(&jojobot, "otto", &sid, None, None).await;
        assert_eq!(body["timezone"]["zone"], own, "{body}");
        assert_eq!(body["timezone"]["from"], "run", "{body}");
        let sid = sid_of(&body).expect("a resume hands back the run's new key");
        assert_eq!(stamped_with_no_date(&jojobot, &sid).await, day_in(own));
    }

    /// 🚨 **A resume that sends no zone reads the boot's own day in the run's
    /// zone.** The reported zone and every later stamp were the run's, but the
    /// day the BOOT used, which decides whether the bot's rules have aged, came
    /// from the instance's zone. The run is in the zone whose day is later and
    /// the instance in the earlier one, and a rule is good through the
    /// instance's day: past in the run's day, not past in the instance's. The
    /// control is a fresh boot that sends none, which is the instance's, and
    /// reads the rule as good.
    #[tokio::test]
    async fn a_resume_that_sends_no_zone_reads_a_rules_staleness_in_the_runs_day() {
        let (runs, instances) = ("Pacific/Kiritimati", "Etc/GMT+12");
        assert!(
            day_in(runs) > day_in(instances),
            "the case needs the run's zone a day ahead of the instance's"
        );
        let jojobot = handler();
        make_bot(&jojobot, "otto").await;
        ensure(&jojobot, "person:milhouse").await;
        capture_ok(
            &jojobot,
            with_args(
                capture_args("bot:otto", "checks the board before starting"),
                json!({"stale_after": day_in(instances),"fields": {"starred": "true"}}),
            ),
        )
        .await;
        the_operator_sets_the_zone(&jojobot, instances).await;
        let sid = booted_in(&jojobot, "otto", runs, Some("new")).await;
        stamped_with_no_date(&jojobot, &sid).await;

        let stale = |body: &serde_json::Value| {
            body["identity"]["rules"]
                .as_array()
                .and_then(|rules| rules.first().cloned())
                .unwrap_or_else(|| panic!("the boot carries the bot's rules: {body}"))
                .get("stale")
                .is_some()
        };
        // A running claim and a report name no run to resume, so they read the
        // day in the instance's zone.
        for args in [
            json!({"bot": "otto","claim": "dev-dispatch","sid": sid.clone()}),
            json!({"bot": "otto","compacted": true,"sid": sid.clone()}),
        ] {
            let answer = json_of(
                &jojobot
                    .call("start_here", args)
                    .await
                    .expect("start_here ok"),
            );
            assert_eq!(answer["session"]["sid"], sid.as_str(), "{answer}");
            assert_eq!(answer["timezone"]["from"], "instance", "{answer}");
            assert!(!stale(&answer), "{answer}");
        }
        let resumed = boot_answering_dated(&jojobot, "otto", &sid, None, None).await;
        assert_eq!(resumed["timezone"]["from"], "run", "{resumed}");
        assert!(
            stale(&resumed),
            "the boot read the rule in the instance's day, not the run's: {resumed}"
        );

        // A wrap code names no run either: the block says the run's zone and the
        // day is the instance's.
        let resumed_key = sid_of(&resumed).expect("a resume hands back a key");
        let wrapped = json_of(
            &jojobot
                .call("wrap_session", json!({"story": "done","sid": resumed_key}))
                .await
                .expect("wrap answers"),
        );
        let reopened = boot_answering(
            &jojobot,
            "otto",
            wrapped["wrap_code"].as_str().expect("a code"),
        )
        .await;
        assert_eq!(reopened["timezone"]["from"], "run", "{reopened}");
        assert!(!stale(&reopened), "{reopened}");

        let fresh = boot_answering_dated(&jojobot, "otto", "new", None, None).await;
        assert_eq!(fresh["timezone"]["from"], "instance", "{fresh}");
        assert!(
            !stale(&fresh),
            "a fresh boot with no zone is the instance's, where the rule still stands: {fresh}"
        );
    }

    /// **A read that carries no handle is answered in the instance's zone too.**
    #[tokio::test]
    async fn a_read_with_no_handle_is_answered_in_the_instances_zone() {
        let jojobot = handler();
        let zone = a_zone_whose_day_is_not_utcs();
        the_operator_sets_the_zone(&jojobot, zone).await;

        let day = jojobot.dated_as(None, None).await.expect("a day");
        assert_eq!(day.to_string(), day_in(zone));
    }
    /// 🚨 **A record that names something other than a person as operator is
    /// said to, not passed off as an operator and not called an absence.** The
    /// operator is a person. A record can still hold a handle of another kind
    /// (data from before a retype was refused), and the boot used to hand that
    /// handle over as the operator. The line now names what the record holds,
    /// says it is not a person, and says where a person is written. It is NOT
    /// "no entity yet": the entity exists. Paired with a record that names a
    /// person, which the boot hands over as before.
    #[tokio::test]
    async fn a_record_naming_a_bot_as_operator_is_said_not_to_be_a_person() {
        let (jojobot, served) = crate::harness::handler_staged();
        make_bot(&jojobot, "otto").await;
        make_bot(&jojobot, "gamma").await;
        let names = |handle: &str| {
            let mut args = capture_args(INSTANCE_RECORD, "who the operator is");
            args["provenance"] = serde_json::json!("testimony");
            args["sets"] = serde_json::json!({(INSTANCE_OPERATOR_KEY): handle.to_string()});
            args
        };

        // The shipped topic kind declares the operator key a reference to a
        // person, so a bot named there is refused. A record written before that
        // was declared holds it, and the boot has to say what it finds: the
        // state is staged past the guard, as the damage it is.
        ensure(&jojobot, INSTANCE_RECORD).await;
        served.fields_past_the_guard(INSTANCE_RECORD, &[(INSTANCE_OPERATOR_KEY, "bot:gamma")]);
        let body = boot_answering_dated(&jojobot, "otto", "new", None, None).await;
        let said = body["operator"].as_str().expect("one operator line");
        assert!(
            said.contains("bot:gamma"),
            "names what the record holds: {said}"
        );
        assert!(
            !said.starts_with("bot:"),
            "a bot is not handed over as the operator: {said}"
        );
        assert!(
            !said.contains("no entity yet"),
            "the entity exists, so that would be false: {said}"
        );
        assert!(
            said.contains(INSTANCE_RECORD),
            "and where to write a person: {said}"
        );

        // **Changing the operator once one is named is the head of the chart's**,
        // so the assistant is put under otto.
        let head = as_bot(&jojobot, "otto");
        make_bot(&jojobot, "assistant").await;
        capture_as(
            &jojobot,
            &as_bot(&jojobot, "assistant"),
            with_args(
                capture_args("bot:assistant", "who heads the chart"),
                json!({"sets": {"reports_to": "bot:otto"}}),
            ),
        )
        .await;
        ensure(&jojobot, "person:lisa").await;
        capture_as(&jojobot, &head, names("person:lisa")).await;
        let body = boot_answering_dated(&jojobot, "otto", "new", None, None).await;
        assert_eq!(body["operator"], "person:lisa", "{body}");
    }

    /// **The zone and operator are mandatory boot fields**, under their served keys.
    #[tokio::test]
    async fn the_zone_and_operator_layers_keep_the_boot_fields() {
        use crate::answer::compose::{self, Answer, Weight};
        let served = |layers: Vec<crate::answer::compose::Layer>| {
            compose::compose(
                &Answer::new(serde_json::json!({}), layers),
                compose::Budget {
                    layers: 1,
                    ceiling: 1,
                },
                &std::collections::BTreeSet::new(),
                None,
            )
            .served
        };
        let zones = [
            (Some("Etc/GMT+12"), ZoneFrom::Session, InstanceZone::Unset),
            (Some("Etc/GMT+12"), ZoneFrom::Instance, InstanceZone::Unset),
            (Some("Etc/GMT+12"), ZoneFrom::Run, InstanceZone::Unset),
            (None, ZoneFrom::Default, InstanceZone::Unset),
            (
                None,
                ZoneFrom::Default,
                InstanceZone::Unresolvable("Mars/Base".into()),
            ),
        ];
        for (zone, from, instance) in zones {
            let layers = zone_layers(zone, from, &instance);
            assert_eq!(layers.len(), 1, "{from:?}");
            assert_eq!(
                (layers[0].name, layers[0].weight),
                ("timezone", Weight::Always)
            );
            let body = served(layers);
            assert_eq!(body["timezone"]["zone"], zone.unwrap_or("UTC"));
            let expected_from = match from {
                ZoneFrom::Session => "session",
                ZoneFrom::Instance => "instance",
                ZoneFrom::Run => "run",
                ZoneFrom::Default => "default",
            };
            assert_eq!(body["timezone"]["from"], expected_from);
            assert!(body.get("over_budget").is_some(), "{body}");
        }
        let jojobot = handler();
        let operator = jojobot
            .boot_parts(
                None,
                super::super::Answering::Nothing,
                jiff::civil::date(2026, 6, 1),
            )
            .await
            .unwrap()
            .unwrap()
            .core["operator"]
            .take();
        let layers = vec![crate::answer::compose::Layer::core("operator", operator)];
        assert_eq!(layers.len(), 1);
        assert_eq!(
            (layers[0].name, layers[0].weight),
            ("operator", Weight::Always)
        );
        let body = served(layers);
        let operator = body["operator"].as_str().expect("operator guidance");
        assert!(!operator.is_empty());
        assert!(!operator.contains(['\n', '\r']));
        assert!(!operator.contains("  "));
        assert!(body.get("over_budget").is_some(), "{body}");
    }
}

#[cfg(test)]
mod closed_set_words {
    #[test]
    fn closed_set_words_zone_from() {
        use super::ZoneFrom;

        let cases = [
            (ZoneFrom::Session, "session"),
            (ZoneFrom::Instance, "instance"),
            (ZoneFrom::Run, "run"),
            (ZoneFrom::Default, "default"),
        ];
        for (variant, word) in cases {
            assert_eq!(variant.token(), word);
        }
    }
}
