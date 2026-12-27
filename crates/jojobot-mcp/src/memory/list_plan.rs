//! **What a plan's period holds, read when the plan is read.**
//!
//! A list that carries `covers` is a plan for one calendar day or one ISO week.
//! Its read adds what falls due in that period, what fell due before it and is
//! still owed, and which of that work can be started. Nothing here is stored on
//! the plan: the questions are the ones the `due` and `ready` views ask, so a plan
//! cannot say a different thing from the views.

use jiff::civil::Date;
use jojobot_domain::attention::{Due, Owes};
use jojobot_domain::log::claims::{Moment, Passes};
use jojobot_domain::memory::graph::Selection;
use serde_json::{Value, json};

use super::*;

/// **The most items one section of a plan names**, whole items only. What is left
/// out is counted, and the due view reads all of it.
const SECTION_ROOM: usize = 25;

/// **The plan block for a list that covers `from` to `to`.** A thing that cannot be read is
/// named beside it, and every readable thing is planned (rule 130).
pub(crate) fn plan_of(
    now: &Moment,
    covers: &str,
    (from, to): (Date, Date),
) -> Result<Value, MemoryError> {
    let mut picked = now.pick(&Selection::default())?;
    let passes = Passes {
        owed_on: Some(to),
        ..Passes::default()
    };
    now.pass(&mut picked, &passes, None)?;
    let (mut due, mut overdue, mut ready) = (Vec::new(), Vec::new(), Vec::new());
    for object in &picked.things {
        let thing = now.one_of(object)?;
        let holds = thing.fields()?;
        let named = json!({ "handle": thing.row.id.as_str(), "name": thing.row.name });
        if matches!(thing.row.kind, EntityKind::WORK | EntityKind::PROJECT)
            && thing.blockers(&holds)?.is_empty()
        {
            ready.push(named.clone());
        }
        let mut item = named;
        // One that cannot say by how much is late, loudly.
        let late = match thing.owes(&holds)? {
            Owes::Due(day @ Due::On(on)) => {
                item["due_on"] = on.to_string().into();
                day.days_overdue(from)
            }
            _ => None,
        };
        match late {
            Some(days) if days <= 0 => due.push(item),
            late => {
                if let Some(days) = late {
                    item["overdue_by_days"] = days.into();
                }
                overdue.push(item);
            }
        }
    }
    let mut plan =
        json!({ "covers": covers.trim(), "from": from.to_string(), "to": to.to_string() });
    for (name, left_out, items) in [
        ("due", "due_left_out", due),
        ("overdue", "overdue_left_out", overdue),
        ("ready", "ready_left_out", ready),
    ] {
        if items.len() > SECTION_ROOM {
            plan[left_out] = json!({
                "count": items.len() - SECTION_ROOM,
                "how_to_read": "recall the due view, or the ready view, to read all of it",
            });
        }
        plan[name] = items.into_iter().take(SECTION_ROOM).collect();
    }
    if !picked.unreadable.is_empty() {
        plan["unreadable"] = super::recall::unreadable_things_json(&picked.unreadable);
    }
    Ok(plan)
}
