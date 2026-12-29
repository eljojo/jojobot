//! The read-only boundary shared by the verbs and their other renderers.

mod list_ticks;
mod mail;
mod recalled;
mod runs;
mod view;
mod working_on;

#[cfg(doctest)]
#[path = "boundary.rs"]
mod read_path_boundary;

pub use jojobot_domain::log::claims::{LeftOut, Moment, Thing};
pub use jojobot_domain::memory::graph::{GraphQuery, Include, Selection};
pub use jojobot_domain::memory::{EntityId, FieldAges, FieldBacking, MemoryError};
pub use list_ticks::TickRead;
pub use mail::{MailPage, OperatorIs, Refused, operator_of};
pub mod left_out;
pub mod words;
pub use recalled::RecalledView;
pub use runs::{Listed, runs_and_withheld, runs_of};
pub use view::{Board, ViewAnswer, ViewOutcome, run_view};
pub use words::parse_date;
pub use working_on::{Declaration, declarations};

use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::Reads;

/// **The read handle the pages and the app's surface are given.** It gives what can be read, and
/// no way to write or to reach what it reads from. Whose runs may be read is [`runs_of`]'s
/// question (rule 444).
#[derive(Clone)]
pub struct QueryHandle {
    reads: Reads,
    clock: Clock,
}

impl QueryHandle {
    /// On the clock the server runs on, which says when a run went quiet.
    pub fn new(reads: Reads, clock: Clock) -> Self {
        QueryHandle { reads, clock }
    }

    /// **The memory as it stands now**, which a page reads every part of itself from.
    pub fn moment(&self) -> Result<Moment, MemoryError> {
        self.reads.moment(self.clock.now(), None)
    }
}
