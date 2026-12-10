//! **The receipt argument `capture` and `update_fact` share.**
//!
//! A promotion to settled carries one: a check that ran, or the operator's
//! confirmation with its day and place. The two shapes are told apart on the
//! wire by which key is present, and exactly one must be.

use jojobot_domain::memory::Receipt;

use super::parse::parse_date;
use super::*;

/// What a claim was settled on.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ReceiptArg {
    /// **A check that ran**: what was checked, written so another agent can run
    /// it again. It records that a check ran and never runs it.
    #[serde(default)]
    pub(crate) check: Option<String>,
    /// **The operator confirmed it**: the day, and where (a message id or the
    /// session).
    #[serde(default)]
    pub(crate) confirmed: Option<ConfirmedArg>,
}

/// Where and when the operator confirmed a claim.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ConfirmedArg {
    /// The day the operator confirmed it, `YYYY-MM-DD`.
    pub(crate) on: String,
    /// Where: a message id or the session.
    pub(crate) at: String,
}

/// The domain receipt a call's `receipt` argument names. **Exactly one of
/// `check` and `confirmed`**: neither is no receipt, and both would be two
/// receipts under one name.
pub(crate) fn parse_receipt(arg: &ReceiptArg) -> Result<Receipt, McpError> {
    match (&arg.check, &arg.confirmed) {
        (Some(check), None) => Ok(Receipt::Check(check.clone())),
        (None, Some(confirmed)) => {
            let on = parse_date(Some(&confirmed.on))?.ok_or_else(|| {
                crate::answer::protocol_error(
                    rmcp::model::ErrorCode::INVALID_PARAMS,
                    "a confirmed receipt needs the day the operator confirmed it, `on`, as \
                     YYYY-MM-DD"
                        .to_string(),
                    None,
                    "ProtocolError",
                    None,
                )
            })?;
            Ok(Receipt::Confirmed {
                on,
                at: confirmed.at.clone(),
            })
        }
        _ => Err(crate::answer::protocol_error(
            rmcp::model::ErrorCode::INVALID_PARAMS,
            "a receipt names exactly one of `check` (what was checked, written so another agent \
             can run it again) and `confirmed` (the operator confirmed it: `on` the day, `at` \
             where, a message id or the session)"
                .to_string(),
            None,
            "ProtocolError",
            None,
        )),
    }
}

/// The teaching that stays ahead of the ranked notes, so it is rendered at once.
const AHEAD_OF_THE_NOTES: &str = "unstars_without_a_summary";

/// The parts the finisher of a single write reads or trims in the body.
const FINISHED_IN_THE_BODY: [&str; 9] = [
    "changed",
    "changed_left_out",
    "changed_note",
    "delta",
    "delta_note",
    "derived",
    "dropped_keys",
    "dropped_keys_note",
    "possible_subject_note",
];

/// **The body a later composition starts from, and the layers it still takes.**
/// A single write renders what its finisher reads or trims.
pub(crate) fn split(
    mut body: serde_json::Value,
    layers: Vec<crate::answer::compose::Layer>,
) -> (serde_json::Value, Vec<crate::answer::compose::Layer>) {
    let single = crate::write_receipts::single_write();
    let (now, later): (Vec<_>, Vec<_>) = layers.into_iter().partition(|layer| {
        layer.name == AHEAD_OF_THE_NOTES || single && FINISHED_IN_THE_BODY.contains(&layer.name)
    });
    crate::answer::write_legacy_layers(&mut body, now);
    (body, later)
}

/// Names share one optional layer; the ordinary omission account names its read.
pub(crate) fn alias_layer(body: &mut serde_json::Value) -> Option<crate::answer::compose::Layer> {
    use crate::answer::compose::{Kind, Layer, Tier};
    let fields = body.as_object_mut()?;
    let mut names = serde_json::Map::new();
    for key in ["alternateName", "foldedNames"] {
        if let Some(value) = fields.remove(key) {
            names.insert(key.into(), value);
        }
    }
    (!names.is_empty())
        .then(|| Layer::new("aliases", Kind::Detail, Tier::High, "recall", names.into()).at_root())
}

/// **Whether the receipt holds a hint**, in its body or its layers.
pub(crate) fn holds_a_hint(
    body: &serde_json::Value,
    layers: &[crate::answer::compose::Layer],
) -> bool {
    body.get("hint").is_some() || layers.iter().any(|layer| layer.name == "hint")
}

/// **Add `more` to a receipt's layers. A receipt holds one hint**, so a hint in
/// `more` takes the place of the one the receipt already holds.
pub(crate) fn take_over_hint(
    body: &mut serde_json::Value,
    layers: &mut Vec<crate::answer::compose::Layer>,
    more: Vec<crate::answer::compose::Layer>,
) {
    if more.iter().any(|layer| layer.name == "hint") {
        layers.retain(|layer| layer.name != "hint");
        if let Some(object) = body.as_object_mut() {
            object.remove("hint");
        }
    }
    layers.extend(more);
}

/// **A write's core always ships.** Its aliases and advisory parts share the
/// final answer's ceiling; an oversized core is served whole and says so.
pub(crate) fn composed_receipt(
    mut body: serde_json::Value,
    mut layers: Vec<crate::answer::compose::Layer>,
) -> serde_json::Value {
    use crate::answer::compose::Answer;
    if crate::write_receipts::single_write() {
        let (body, later) = split(body, layers);
        crate::write_receipts::defer_layers(later);
        return body;
    }
    layers.extend(alias_layer(&mut body));
    // A teaching the body already holds stays ahead of the layers' teachings.
    super::receipt_owner::TeachingSelection::answer(
        Answer::new(body, Vec::new()).with_layers(&layers),
    )
    .before_delivery()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(text: &str) -> ReceiptArg {
        ReceiptArg {
            check: Some(text.into()),
            confirmed: None,
        }
    }

    fn confirmed(on: &str, at: &str) -> ReceiptArg {
        ReceiptArg {
            check: None,
            confirmed: Some(ConfirmedArg {
                on: on.into(),
                at: at.into(),
            }),
        }
    }

    /// **Exactly one shape.** Each of the two names its receipt; none, both and
    /// a day that is no day are refused as malformed calls. The positives sit
    /// beside the refusals so a parser that refused everything would fail here.
    #[test]
    fn a_receipt_names_exactly_one_shape() {
        assert_eq!(
            parse_receipt(&check("counted the locks")).expect("a check parses"),
            Receipt::Check("counted the locks".into())
        );
        assert_eq!(
            parse_receipt(&confirmed("2026-10-12", "message q7w2ke"))
                .expect("a confirmation parses"),
            Receipt::Confirmed {
                on: jiff::civil::date(2026, 10, 12),
                at: "message q7w2ke".into(),
            }
        );

        let neither = ReceiptArg {
            check: None,
            confirmed: None,
        };
        let both = ReceiptArg {
            check: Some("counted".into()),
            ..confirmed("2026-10-12", "message q7w2ke")
        };
        for refused in [neither, both] {
            let err = parse_receipt(&refused).expect_err("not exactly one shape");
            assert_eq!(err.code, rmcp::model::ErrorCode::INVALID_PARAMS);
        }
        let err = parse_receipt(&confirmed("last tuesday", "message q7w2ke"))
            .expect_err("a day that is no day");
        assert_eq!(err.code, rmcp::model::ErrorCode::INVALID_PARAMS);
        let err = parse_receipt(&confirmed("", "message q7w2ke")).expect_err("no day at all");
        assert_eq!(err.code, rmcp::model::ErrorCode::INVALID_PARAMS);
    }

    /// **A receipt core ships whole, and one above the ceiling says it is over.**
    /// The small core comes back as it went in, so a composer that rewrote
    /// every receipt would fail here too.
    #[test]
    fn a_receipt_core_above_the_ceiling_is_served_whole_and_says_so() {
        use crate::answer::compose::OVER_BUDGET_KEY;
        let small = serde_json::json!({"id": "thing:kettle", "success": true});
        assert_eq!(composed_receipt(small.clone(), Vec::new()), small);

        let words = "k".repeat(jojobot_domain::text::ANSWER_CEILING + 100);
        let large = serde_json::json!({"id": "thing:kettle", "note": words});
        let served = composed_receipt(large.clone(), Vec::new());
        assert_eq!(served["note"], large["note"], "the core is not cut");
        assert!(
            served[OVER_BUDGET_KEY]
                .as_u64()
                .is_some_and(|over| over > 0),
            "an oversize core says so: {}",
            served
                .get(OVER_BUDGET_KEY)
                .unwrap_or(&serde_json::Value::Null)
        );
    }

    #[tokio::test]
    async fn s6_alias_write_exact_ceiling_counts_pending_layers_and_waiting_mail() {
        use crate::answer::compose::{Answer, Layer};
        use crate::mailboxes::testing::{mailbox_world, owning, send};
        use crate::memory::receipt_owner::TeachingSelection;
        use jojobot_domain::text::ANSWER_CEILING;
        use serde_json::json;

        let (handler, _) = mailbox_world();
        let reader = owning(&handler, "otto").await;
        owning(&handler, "gamma").await;
        send(&handler, "otto", "gamma", "the shipment landed").await;
        let layers = vec![
            Layer::core("alpha_note", "a".into()),
            Layer::core("beta_note", "b".into()),
        ];
        let bar = handler.status_bar_candidate(Some(&reader)).await;
        let render = |mut body| {
            let mut parts = layers.clone();
            parts.extend(alias_layer(&mut body));
            TeachingSelection::answer(Answer::new(body, parts))
                .with_status(bar.clone())
                .untracked()
        };
        let aliases = json!(["a".repeat(200)]);
        let folded = json!(["Beta"]);
        let base = json!({"id": "person:alpha", "alternateName": aliases,
                          "foldedNames": folded, "filler": ""});
        let whole = render(base.clone());
        assert_eq!(whole["status_bar"]["mail_waiting"], 1, "{whole}");
        let room = ANSWER_CEILING - crate::answer::served_len(&whole);
        for over in [0, 1] {
            let mut body = base.clone();
            body["filler"] = "x".repeat(room + over).into();
            let served = render(body);
            assert_eq!(served["id"], "person:alpha", "{served}");
            assert_eq!(served["alpha_note"], "a", "{served}");
            assert_eq!(served["beta_note"], "b", "{served}");
            assert_eq!(served["status_bar"]["mail_waiting"], 1, "{served}");
            assert!(crate::answer::served_len(&served) <= ANSWER_CEILING);
            if over == 0 {
                assert_eq!(crate::answer::served_len(&served), ANSWER_CEILING);
                assert_eq!(served["alternateName"], aliases);
                assert_eq!(served["foldedNames"], folded);
                assert!(served.get("left_out").is_none(), "{served}");
            } else {
                assert!(served.get("alternateName").is_none(), "{served}");
                assert!(served.get("foldedNames").is_none(), "{served}");
                assert!(served.get("alternateName_count").is_none(), "{served}");
                assert!(served.get("foldedNames_count").is_none(), "{served}");
                assert_eq!(
                    served["left_out"],
                    json!([{"layer": "aliases", "call": "recall"}])
                );
            }
        }
    }

    #[test]
    fn s6_alias_write_small_receipts_keep_their_original_bytes() {
        for names in [serde_json::json!([]), serde_json::json!(["Al", "Beta"])] {
            let body = serde_json::json!({"id": "person:alpha", "alternateName": names,
                                          "foldedNames": ["Gamma"]});
            let before = body.to_string();
            let served = composed_receipt(body, Vec::new());
            assert_eq!(served.to_string(), before);
            assert!(served.get("alternateName_count").is_none(), "{served}");
            assert!(served.get("foldedNames_count").is_none(), "{served}");
        }
    }
}
