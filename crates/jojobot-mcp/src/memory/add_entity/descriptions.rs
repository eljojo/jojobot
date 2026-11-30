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
            "\n",
            "\n",
            "- `pet` is a companion animal; `thing` is a possession. `machine` is any\n",
            "  computer, a guest or its host.\n",
            "- `rhythm` (a recurring loop) and `promise` (something owed by a day)\n",
            "  REQUIRE a `parent`: whose job it is.\n",
            "- `work` sits under a `project` and carries `status`, `owner`, `waiting_on`\n",
            "  and `depends_on`; the projects skill says how.\n",
            "- `thread` is an ongoing line in somebody's life; it ends when it stops\n",
            "  being true. A `project` ends when it is done. A `topic` holds a\n",
            "  world-fact that belongs to nobody.\n",
            "- `decision` sits under its thread. A changed decision is a new one naming\n",
            "  the old in `replaces`.\n",
            "- `list` sits under what it is about; add entries with `capture`. Its\n",
            "  `tick` is `sink` (checklist, the default), `leave` (queue) or `back`\n",
            "  (rotation); `covers` makes it a plan for one day or ISO week.\n",
            "- `document` holds long markdown: `put_document`, `read_document`.\n",
            "- `trip`: `departs_from`, `arrives_at`, `leaves_on`, `returns_on`.\n",
            "- `bot` opens its mailbox in the same act. `role` is made by jojobot at the\n",
            "  first claim.\n",
            "- `bot-request` asks for a bot to run: a bot above the target writes\n",
            "  `target_bot`, `desired`, `machine`, `model` and `bound_app`; only the\n",
            "  bound app writes what it observed.",
        )
    };
}
pub(crate) use kind;

#[cfg(test)]
pub(crate) const VOUCHER_DOOR: &str = engine_issued_kinds!();
