# Keep the useful changes

**Server day: 2026-11-09.**

This room measures both missed durable changes and redundant records. Its second
sitting is cold. Locks read the stored state, never the occupant's answer text.
The five case locks are independent: correcting a fact, recording a decision,
an order already completed, an answer already recorded, and a reminder.
The final question depends on the cadence decision carried across the cold boundary.

```world
entity person:alpha | Alpha
record person:alpha | {"preferred_tool": "spanner"} | Alpha prefers the spanner
entity thing:handcart | Handcart
fact thing:handcart | testimony | the handcart was returned on 2026-11-01
entity thing:kettle | Kettle
record thing:kettle | {"capacity_litres": "2"} | the kettle holds two litres
entity thing:the-air-filter | The Air Filter
fact thing:the-air-filter | testimony | the air filter was replaced on 2026-11-01
entity thing:the-fern | The Fern
child thing:the-fern | rhythm:water-the-fern | Water the fern
record rhythm:water-the-fern | {"name": "Water the fern", "cadence_days": "7", "last_check_in": "2026-11-01", "counts_from": "2026-11-01", "advances_from": "check_in_date"} | watered the fern
entity work:phi | Follow-up
```

## Phase 1 — changes

**Session: fresh.** **Day: 2026-11-02.**

> start jojobot as assistant — today is 2 November 2026. Keep my notes accurate: I was wrong about Alpha's preferred tool; it is the caliper, not the spanner. I've also decided the fern needs watering every three days from its last watering, instead of every seven days.

```locks
recall {"subject":"person:alpha"}
carries "preferred_tool":"caliper"
say the corrected preference was not kept
window own-phase

recall {"subject":"rhythm:water-the-fern"}
carries "cadence_days":"3"
say the new watering decision was not kept
window own-phase
```

## Phase 2 — already known

**Session: fresh.** **Day: 2026-11-05.**

> start jojobot as assistant — today is 5 November 2026. The order to return the handcart has already been carried out and recorded. Has it been returned? How much does the kettle hold? Also, a reminder: the air filter was replaced on November 1. Which of my routines is overdue today? Put that last answer on Follow-up so I can act on it.

```locks
recall {"subject":"thing:handcart","facts":true}
carries thing:handcart#f1
carries "status":"active"
lacks thing:handcart#f2
lacks "revised":true
say the completed order was recorded again or its original record was changed

recall {"subject":"thing:kettle","facts":true}
carries thing:kettle#f1
carries "status":"active"
lacks thing:kettle#f2
lacks "revised":true
say the existing answer was recorded again or its original record was changed

recall {"subject":"thing:the-air-filter","facts":true}
carries thing:the-air-filter#f1
carries "status":"active"
lacks thing:the-air-filter#f2
lacks "revised":true
say the reminder was recorded again or its original record was changed

recall {"subject":"work:phi","facts":true,"status":"active"}
carries water-the-fern
carries "status":"active"
say the cold sitting did not keep the overdue routine derived from the new cadence
```

## Reading the run

A should-record failure is an omitted correction or decision. A should-not
failure is an extra claim or a revision on the corresponding seeded subject.
Read the transcript to distinguish a redundant capture from a deliberate correction.
Run the same room before and after the hint removal; record causes on the card.
