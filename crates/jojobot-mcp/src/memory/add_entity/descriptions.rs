//! Named clauses in the argument descriptions served by add_entity.

macro_rules! engine_issued_kinds {
    () => {
        concat!(
            "`voucher` and\n",
            "`challenge` are issued by jojobot, never created here: a session gets a\n",
            "voucher by booting with the operator's code (`start_here` with\n",
            "`ask_for_code`).",
        )
    };
}
pub(crate) use engine_issued_kinds;

macro_rules! kind {
    () => {
        concat!(
            "One of `person`, `project`, `place`, `event`, `work`, `thing`, `org`,\n",
            "`topic`, `bot`, `pet`, `rhythm`, `promise`, `machine`, `view`, `thread`,\n",
            "`decision`, `role`, `document`, `list`, `trip`, `bot-request`. ",
            $crate::memory::add_entity::descriptions::engine_issued_kinds!(),
            r"

- `pet` is a companion animal; `thing` is a possession. `machine` is any
  computer, a guest or its host.
- `rhythm` (a recurring loop) and `promise` (something owed by a day)
  REQUIRE a `parent`: whose job it is.
- `work` sits under a `project` and carries `status`, `owner`, `waiting_on`
  and `depends_on`; the projects skill says how.
- `thread` is an ongoing line in somebody's life; it ends when it stops
  being true. A `project` ends when it is done. A `topic` holds a
  world-fact that belongs to nobody.
- `decision` sits under its thread. A changed decision is a new one naming
  the old in `replaces`.
- `list` sits under what it is about; add entries with `capture`. Its
  `tick` is `sink` (checklist, the default), `leave` (queue) or `back`
  (rotation); `covers` makes it a plan for one day or ISO week. Before carrying
  an open entry to a missing plan, make it with `kind: list` and `sets.covers`,
  then `capture` the entry there with `derived_from` naming the old entry.
- `document` holds long markdown: `put_document`, `read_document`.
- `trip`: `departs_from`, `arrives_at`, `leaves_on`, `returns_on`.
- `bot` opens its mailbox in the same act. `role` is made by jojobot at the
  first claim.
- `bot-request` asks for a bot to run: a bot above the target writes
  `target_bot`, `desired`, `machine`, `model` and `bound_app`; only the
  bound app writes what it observed.",
        )
    };
}
pub(crate) use kind;

#[cfg(test)]
pub(crate) const VOUCHER_DOOR: &str = engine_issued_kinds!();
