//! **What a plan's period holds, read when the plan is read.**
//!
//! A list that carries `covers` is a plan for one calendar day or one ISO week.
//! Its read adds what falls due in that period, what fell due before it and is
//! still owed, and which of that work can be started. Nothing here is stored on
//! the plan: the questions are the ones the `due` and `ready` views ask, through
//! the same passes ([`view_run::keep_owed`], [`ready::verdicts_of`]), so a plan
//! cannot say a different thing from the views.

use jiff::civil::Date;
use jojobot_domain::attention;
use jojobot_domain::memory::graph;

use super::view_run;
use super::*;

/// **The most items one section of a plan names**, whole items only. What is left
/// out is counted, and the due view reads all of it.
const SECTION_ROOM: usize = 25;

/// The work read, and the things the read could not take whole.
type PlanRead = (Vec<graph::Object>, Vec<(EntityId, MemoryError)>);

/// **The work that owes, read once for all the plans of one answer**: everything
/// owed by `by`, the last day any of them covers. Each plan keeps its own part.
pub(crate) struct OwedWork {
    by: Date,
    read: Option<PlanRead>,
}

impl OwedWork {
    pub(crate) fn by(by: Date) -> Self {
        Self { by, read: None }
    }
}

impl Jojobot {
    /// **The plan block for a list that covers `from` to `to`**, read now. A read
    /// that fails is the store's failure, never a list that leaves its plan out
    /// without a word: the plan was asked for (rule 130).
    pub(crate) async fn plan_of_period(
        &self,
        covers: &str,
        from: Date,
        to: Date,
        owed: &mut OwedWork,
    ) -> Result<serde_json::Value, MemoryError> {
        let instance = self.instance_fields().await?;
        let carriers = self.carriers();
        if owed.read.is_none() {
            let question = view_run::Question::new(
                graph::Selection {
                    owed: true,
                    ..graph::Selection::default()
                },
                graph::Include {
                    facts: false,
                    prose: false,
                    stood_for: false,
                    counted: false,
                    status: None,
                },
                None,
                None,
            );
            // What owes nothing by the last day is dropped before it is read whole.
            let context = view_run::Context {
                carriers: &carriers,
                instance: &instance,
            };
            let due = Some((owed.by, &context));
            let mut selected =
                view_run::select(&self.reads, &[], &question.query, None, due).await?;
            // The walk keeps an unreadable scan or history beside its answer. A thing
            // that cannot be read cannot be planned: it is named beside the plan, as
            // a recall names it, and every readable thing is planned (rule 130).
            let unreadable =
                graph::take_unreadable(&mut selected.objects, &selected.unreadable_scans);
            owed.read = Some((selected.objects, unreadable));
        }
        let (mut found, unreadable) = owed.read.clone().unwrap_or_default();
        // Owed by the last day of the period, measured from the first: a thing
        // that fell due before the period began is that many days late at its
        // start.
        view_run::keep_owed(&mut found, &carriers, &instance, to, from);

        let mut due = Vec::new();
        let mut overdue = Vec::new();
        for object in &found {
            let mut item = serde_json::json!({
                "handle": object.entity.id.to_string(),
                "name": object.entity.name,
            });
            match view_run::owed_by(&carriers, object, &instance) {
                attention::Due::On(day) if day >= from => {
                    item["due_on"] = day.to_string().into();
                    due.push(item);
                }
                attention::Due::On(day) => {
                    item["due_on"] = day.to_string().into();
                    let late = from
                        .since(day)
                        .map_err(|e| MemoryError::InvalidFact(e.to_string()))?;
                    item["overdue_by_days"] = i64::from(late.get_days()).into();
                    overdue.push(item);
                }
                // Late and unable to say by how much: it is overdue, loudly.
                _ => overdue.push(item),
            }
        }

        let asked: Vec<ready::Asked<'_>> = found
            .iter()
            .filter(|object| matches!(object.entity.kind, EntityKind::WORK | EntityKind::PROJECT))
            .map(|object| ready::Asked {
                kind: object.entity.kind.as_token(),
                fields: &object.fields,
                archived: object.entity.archived.is_some(),
            })
            .collect();
        let verdicts = ready::verdicts_of(&self.reads, &asked).await?;
        let ready_items: Vec<serde_json::Value> = found
            .iter()
            .filter(|object| matches!(object.entity.kind, EntityKind::WORK | EntityKind::PROJECT))
            .zip(&verdicts)
            .filter(|(_, verdict)| verdict.ready)
            .map(|(object, _)| {
                serde_json::json!({
                    "handle": object.entity.id.to_string(),
                    "name": object.entity.name,
                })
            })
            .collect();

        // **One page for each section, in one answer.** A section holds whole
        // items up to its room and says what it left out with the call that reads
        // all of it, since a section of a plan has no offset to read on from. The
        // ceiling of the whole read is fitted where the plan rides, so these
        // pages are bounded by their room alone.
        use crate::answer::compose::{Answer, Kind, Layer, Page, PageItem, Tier};
        let section = |name: &'static str,
                       left_out: &'static str,
                       items: Vec<serde_json::Value>| {
            let total = items.len();
            Layer::items(
                    name,
                    Kind::Core,
                    Tier::High,
                    "recall",
                    Page {
                        items: items.into_iter().map(PageItem::new).collect(),
                        what: name,
                        offset: 0,
                        limit: SECTION_ROOM,
                        total,
                        not_shown: left_out,
                        by_id: None,
                    },
                ).with_frame(move |frame, selected| {
                    let count = total.saturating_sub(selected.len());
                    if count > 0 {
                        frame.insert(left_out.into(), serde_json::json!({
                            "count": count,
                            "how_to_read": "recall the due view, or the ready view, to read all of it",
                        }));
                    }
                })
        };
        let layers = vec![
            section("due", "due_left_out", due),
            section("overdue", "overdue_left_out", overdue),
            section("ready", "ready_left_out", ready_items),
        ];
        let mut core = serde_json::json!({
            "covers": covers,
            "from": from.to_string(),
            "to": to.to_string(),
        });
        if !unreadable.is_empty() {
            core["unreadable"] = super::recall::unreadable_things_json(&unreadable);
        }
        Ok(Answer::new(core, layers).candidates())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn s7_plan_sections_do_not_compose_an_answer() {
        let handler = crate::harness::handler();
        let count: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));
        let setting = crate::settings::TokenSaving::with_budget(
            crate::answer::compose::Budget::of_setting(false),
        )
        .with_composition_counter(Some(count));
        let day = Date::new(2026, 12, 10).expect("the plan day");
        let plan = crate::settings::CALL_BUDGET
            .scope(
                setting,
                handler.plan_of_period("2026-12-10", day, day, &mut OwedWork::by(day)),
            )
            .await
            .expect("the plan answers");
        assert_eq!(plan["covers"], "2026-12-10");
        for section in ["due", "overdue", "ready"] {
            assert!(plan[section].is_array(), "{plan}");
        }
        assert_eq!(
            count.load(Ordering::SeqCst),
            0,
            "plan sections leave answer composition to dispatch",
        );
    }
}
