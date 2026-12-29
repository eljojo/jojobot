//! Text fitted to a field — one engine, and a **named strategy per call site**.
//!
//! [`Capped`] is the same idea one level up: a *collection* of prose fitted to
//! one response, for an answer that would otherwise grow with the record behind
//! it until no client could read it.
//!
//! Several places in this system take prose somebody wrote and put it somewhere
//! narrow: a card's title, a session's focus line, the outcome record on a
//! retired message. They all need the same mechanics — flatten to one line, cut
//! on a word boundary, say that you cut — and they had all grown their own
//! copy, which is how three call sites came to disagree about something as
//! small as whether the ellipsis counts against the budget without anybody
//! deciding that they should.
//!
//! The copies are gone; **the disagreements are not**, because they are real.
//! Each call site declares a [`Fitted`] naming exactly what its field can
//! carry, and the differences between them are now written down in one place
//! where they can be compared, rather than inferred by diffing three functions.
//!
//! **Most of these outputs are stored bytes.** A message's title sits on a page
//! and a focus sits in a session's row, so changing what those strategies
//! produce rewrites records that already exist — each is pinned by a golden at
//! its own call site, and a change to the rules has to go there and say so.
//! [`BODY_DIGEST`] is the exception: it is computed per response and stored
//! nowhere, so its golden sits here beside it rather than at a call site.

/// Whether the ellipsis a cut adds is counted against the budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ellipsis {
    /// The budget is the field's capacity: text is cut to `budget - 1` so the
    /// ellipsis fits inside it.
    WithinBudget,
}

/// One field's rules for taking prose and making it fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fitted {
    /// What this strategy is for. Carried so a failure names the call site
    /// rather than a line number in here.
    pub(crate) name: &'static str,
    /// How many characters the field holds — see [`Ellipsis`] for whether that
    /// includes the one a cut adds.
    pub budget: usize,
    /// Where the ellipsis is counted from.
    pub(crate) ellipsis: Ellipsis,
    /// Whether runs of whitespace collapse to one line first.
    ///
    /// Off for a field whose input is **already** one line and whose internal
    /// spacing is the writer's: an outcome record says what a person typed, and
    /// collapsing their double spaces would be an edit nobody asked for.
    pub(crate) flatten: bool,
    /// Whether backticks and control characters are removed.
    ///
    /// On only where the text rides **above a fenced machine block**: a
    /// backtick there can close the fence and turn the block into prose, which
    /// is a corrupt card rather than an ugly one.
    pub(crate) strip_unprintable: bool,
    /// What to render when nothing survives. `None` renders the empty string —
    /// right for a field that is a fragment of a longer line, wrong for one
    /// that is the whole of what a reader sees.
    pub(crate) when_empty: Option<&'static str>,
}

impl Fitted {
    /// Fit `text` to this field.
    pub fn render(&self, text: &str) -> String {
        let flat = if self.flatten {
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        } else {
            text.to_string()
        };
        let flat: String = if self.strip_unprintable {
            flat.chars()
                .filter(|c| *c != '`' && !c.is_control())
                .collect()
        } else {
            flat
        };
        let flat = flat.trim();

        if flat.is_empty()
            && let Some(fallback) = self.when_empty
        {
            return fallback.to_string();
        }
        if flat.chars().count() <= self.budget {
            return flat.to_string();
        }

        let room = match self.ellipsis {
            // Saturating because `Fitted` is public with public fields: a
            // budget of zero is no strategy anyone here declares, and it must
            // still not be an arithmetic panic in a library type.
            Ellipsis::WithinBudget => self.budget.saturating_sub(1),
        };
        let mut kept = String::new();
        for word in flat.split(' ') {
            if kept.chars().count() + word.chars().count() + 1 > room {
                break;
            }
            if !kept.is_empty() {
                kept.push(' ');
            }
            kept.push_str(word);
        }
        // A single word longer than the whole budget has no boundary to cut on.
        if kept.is_empty() {
            kept = flat.chars().take(room).collect();
        }
        format!("{kept}…")
    }
}

/// The focus a session gets when it materializes with nothing better to say.
pub const FRESH_FOCUS: &str = "working";

/// **A session's focus line** — what the card says it is working on now.
///
/// The one strategy that strips, because this line rides above the card's
/// fenced machine block. Its budget is the store's hard limit, so the ellipsis
/// has to fit inside it, and it falls back rather than rendering blank: a focus
/// is the whole of what a reader sees at a glance.
pub const FOCUS_LINE: Fitted = Fitted {
    name: "focus-line",
    budget: 200,
    ellipsis: Ellipsis::WithinBudget,
    flatten: true,
    strip_unprintable: true,
    when_empty: Some(FRESH_FOCUS),
};

/// **The opening of a long block, wherever the whole block is not shown up
/// front.**
///
/// Enough to recognize which record this is beside its byte count, which is
/// what an author verifying their own write actually needs — they wrote the
/// body, so sending it back to them is the one reader it teaches nothing.
///
/// **A message body is the first case, not the only one.** A chronology entry
/// is somebody's writing at the same lengths a body reaches, and a page that
/// folds one asks the same question: how much of this is enough to recognize it
/// by. That question has one answer here rather than one per surface, so a
/// caller that needs to know whether a block is long asks whether this strategy
/// cut it instead of reading the budget again.
pub const BODY_DIGEST: Fitted = Fitted {
    name: "body-digest",
    budget: 120,
    ellipsis: Ellipsis::WithinBudget,
    flatten: true,
    strip_unprintable: false,
    when_empty: None,
};

/// **An outcome record** on a retired message — what a consumer says happened.
///
/// Does not flatten: the caller's spacing is theirs, and the field is validated
/// to be one line already. Generous, and a cut rather than a refusal, because
/// the crash contract asks for this record and a cap that rejected the call
/// destroyed the very thing it was policing.
pub const OUTCOME_NOTES: Fitted = Fitted {
    name: "outcome-notes",
    budget: 2000,
    ellipsis: Ellipsis::WithinBudget,
    flatten: false,
    strip_unprintable: false,
    when_empty: None,
};

/// **A collection fitted to one response**, where [`Fitted`] fits one field.
///
/// A response that carries a growing record grows with it, and past some size a
/// client cannot read it at all — which makes the answer a failure rather than a
/// long one. This is the bound: how much of a collection an answer carries.
///
/// **The budget is characters, not items.** A count of items bounds nothing when
/// one item can be thousands of characters, and what has to be bounded is the
/// payload.
///
/// **Whole items only, and never none.** These are records somebody wrote, and
/// half of one is a record that says something its writer did not. So an item
/// larger than the whole budget is still served whole — the bound holds for
/// every real case and gives way rather than serving a fragment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capped {
    /// How many characters of the collection an answer carries.
    pub budget: usize,
}

/// **What a response carries of a collection, and how much it does not.**
///
/// The fields are private and [`Capped::tail`] is the only constructor, so a
/// renderer cannot be written that serves a collection without passing through
/// the cap. That is the part of this a compiler can hold: the discipline is
/// unskippable, while the byte count itself depends on what somebody wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kept<'a, T> {
    kept: &'a [T],
    omitted: usize,
}

impl Capped {
    /// The **newest** end of `all` that fits this budget, sized by `size`.
    ///
    /// The tail rather than the head: the reader of a record is resuming it, so
    /// the last thing that happened is the thing they need first.
    pub fn tail<'a, T>(&self, all: &'a [T], size: impl Fn(&T) -> usize) -> Kept<'a, T> {
        let mut spent = 0usize;
        let mut taken = 0usize;
        for item in all.iter().rev() {
            let cost = size(item);
            // The first item is taken whatever it costs — see [`Capped`] on why
            // a bound that could serve nothing is the wrong bound here.
            if taken > 0 && spent + cost > self.budget {
                break;
            }
            spent += cost;
            taken += 1;
        }
        Kept::of(&all[all.len() - taken..], all.len() - taken)
    }
}

impl Capped {
    /// The characters it has, for a caller that stops making items once they are spent.
    pub fn room(&self) -> usize {
        self.budget
    }

    /// The **best-ranked** end of `all` that fits this budget, sized by `size`.
    ///
    /// The head rather than the tail: this is for a collection somebody has
    /// already ordered by what matters most, where the first item is the one a
    /// reader needs and the last is the one they can do without. The same
    /// whole-items rule holds — one item over the whole budget is still served
    /// whole, because half a record says something its writer did not.
    pub fn head<'a, T>(&self, all: &'a [T], size: impl Fn(&T) -> usize) -> Kept<'a, T> {
        self.head_kept(all, size, false)
    }

    /// **The same ranked prefix as [`Capped::head`], except it may keep
    /// NOTHING** — a first candidate that alone exceeds the budget is
    /// declined rather than served regardless.
    ///
    /// `head`'s always-take-the-first guarantee is right for a COLLECTION:
    /// returning nothing out of a non-empty one is worse than one oversized
    /// entry, because the caller cannot tell empty from withheld. A single
    /// piece of PROSE ranked on its own does not have that problem when its
    /// caller has another way to reach the whole of it — see the essay's own
    /// core-and-remainder split in `jojobot-mcp`'s `orient` module, the one
    /// caller this exists for. Reach for `head` unless a real caller needs
    /// this instead.
    pub fn head_or_none<'a, T>(&self, all: &'a [T], size: impl Fn(&T) -> usize) -> Kept<'a, T> {
        self.head_kept(all, size, true)
    }

    fn head_kept<'a, T>(
        &self,
        all: &'a [T],
        size: impl Fn(&T) -> usize,
        strict: bool,
    ) -> Kept<'a, T> {
        let mut spent = 0usize;
        let mut taken = 0usize;
        for item in all {
            let cost = size(item);
            if (strict || taken > 0) && spent + cost > self.budget {
                break;
            }
            spent += cost;
            taken += 1;
        }
        Kept::of(&all[..taken], all.len() - taken)
    }
}

impl<'a, T> Kept<'a, T> {
    /// **The only way to build one**, so a renderer cannot serve a collection
    /// without passing through a cap.
    fn of(kept: &'a [T], omitted: usize) -> Self {
        Kept { kept, omitted }
    }

    /// What the response carries, in the collection's own order.
    pub fn kept(&self) -> &'a [T] {
        self.kept
    }

    /// How many items were left out — **the number an answer has to state**, so
    /// a reader can tell a short record from a long one it is seeing the end of.
    pub fn omitted(&self) -> usize {
        self.omitted
    }

    /// Whether anything was left out at all.
    pub fn elided(&self) -> bool {
        self.omitted > 0
    }
}

/// **A session's chronology, as a boot serves it.**
///
/// Measured against a real record: entries run to a few thousand characters
/// each, so this budget is the newest seven or eight beats — the window a
/// resuming run reads before it starts working. The record itself is untouched
/// and `entry_count` still states its whole length.
pub const SESSION_CHRONOLOGY: Capped = Capped { budget: 12_000 };

/// **What a read of a thing carries about who holds what, unasked.**
///
/// It is spent on context nobody asked for, so it is small on purpose: a
/// rendered entitlement runs to a couple of hundred characters, which makes
/// this roughly a dozen of them — enough for every real gate, and short enough
/// that a read of an ordinary thing does not become an essay about it. The
/// answer says how many did not fit and which call returns them, so the bound
/// costs a reader information rather than access.
pub const HELD_CONTEXT: Capped = Capped { budget: 2_000 };

/// **What one hop of a `recall` walk carries.**
///
/// Unlike [`HELD_CONTEXT`], this is what the caller explicitly asked for by
/// naming `follow` — but a hop with no bound at all is exactly the overload a
/// walk exists to prevent, so it is bounded too.
///
/// **Measured against a real one, not guessed.** The first cut of this budget
/// (3,000) was sized against a bare connected object — no facts, nothing
/// itself reaches — at a couple of hundred characters each. That is the wrong
/// object to measure: asking for a thing and what points at it in the same
/// call, the case this exists for, asks for `facts` too, and a real guest at
/// a real party — a small handful of short claims — runs to roughly 1,500
/// characters, not a couple of hundred. At the old budget an ordinary
/// three-guest party already lost its third guest, which is the overload
/// this exists to prevent misfiring on the everyday case it exists to serve.
/// This is sized for a few dozen of THAT shape — a real friend group, not a
/// bare handle — while still well short of [`BOOT_ANSWER`]'s render ceiling,
/// so one hop cannot become the whole answer. The answer says how many did
/// not fit and that recalling the handle again, or narrowing the walk,
/// reaches the rest. Applied at every hop, not only the root's: a walked
/// object's own `connected` is capped the same way its parent's was.
pub const CONNECTED_CONTEXT: Capped = Capped { budget: 20_000 };

/// **The WHOLE boot answer, under ONE ceiling — not its prose alone, and not
/// a constant per field or per part.** Rule 138's own bar is a payload the
/// client cannot read, which is a claim about the ANSWER, never about one
/// field inside it — so bounding only the orientation essay, a bot's
/// charter and its rules' own `details` (the parts that grow with what
/// somebody wrote) is not enough: a rule's OWN structural fields (address,
/// dates, provenance, standing, status, fields, refs) grow with how many
/// rules there ARE, and on a real 25-rule identity that structure alone —
/// with every rule's `details` already excluded — ran to 8,319 characters,
/// beside a 5,305-character session block and a 1,566-character snapshot.
/// None of that is prose, and none of it was counted before this budget
/// existed.
///
/// **So this is spent in two passes, not one selection.** First, the FLOOR:
/// the whole answer as it would serialize with every rule's `details`
/// already gone — bot metadata, charter (always served whole; see below),
/// the essay's own CORE for a named boot (the same treatment, see below),
/// every rule's structural fields, session, snapshot, skills. That floor is
/// subtracted from this budget, and what is LEFT is a second, narrower
/// [`Capped`] built at that remaining size, which ranks the rules' `details`
/// — and, for an anonymous boot only, the whole essay — against it; see
/// `rank_rule_details` and `essay_for_boot` in `jojobot-mcp`'s `orient`
/// module.
///
/// **`charter` is never ranked at all — it does not need to be.** It is the
/// identity text the caller explicitly asked to read by naming this bot,
/// and the one thing on this surface that is "what an identity is FOR";
/// cutting it silently would be worse than shipping it. So its whole text
/// rides in the FLOOR alongside the structural fields nothing ever cuts,
/// which is what guarantees it is always served whole without a special
/// case anywhere ranking it could get wrong. **The essay's own CORE gets the
/// identical treatment for a named boot** — a short, fixed block teaching
/// the vocabulary a session needs before it can do anything else, so a
/// named boot never ships an essay with no vocabulary in it at all.
/// **Each rule's `details`** ranks next, newest first, on the same
/// reasoning [`SESSION_CHRONOLOGY`] already uses: the newest reasoning is
/// what a session is most likely to need read in full, and an older one
/// waits behind an ordinary `recall` of the bot. [`Capped::head`] is what
/// ranks them — it keeps a contiguous prefix and always takes the first
/// (newest) one whatever it costs, because a rules-heavy identity returning
/// no reasoning at all is worse than one oversized entry.
///
/// **A named boot's essay stops there — the REMAINDER is not a ranking
/// candidate for one at all**, on any charter or rule weight: it is a rule
/// ("a named boot gets the core"), not an arithmetic outcome, because
/// resting it on arithmetic is exactly what let the ceiling go unenforced —
/// a rules-free identity's one and only ranked candidate used to be the
/// remainder itself, and [`Capped::head`]'s always-take-the-first guarantee
/// shipped it whole however far past the budget it went. **An anonymous
/// boot gets the whole essay, core and remainder joined, as the one
/// candidate ranked against this budget with [`Capped::head_or_none`]** —
/// the one caller allowed to be declined entirely, because there is no
/// identity's own content this budget has to protect instead. It is also
/// the one candidate that is not bot-specific — the same text on every
/// anonymous boot — and it is what "teach me this surface" is for.
///
/// **The budget itself**: measured against a real client rather than
/// estimated — 30,000 characters render inline; roughly 50,000 does not,
/// which was the failure the operator reported. This is set with margin
/// below the render boundary, comfortably above [`SESSION_CHRONOLOGY`]
/// because it spends across the whole answer rather than one collection,
/// and well past [`HELD_CONTEXT`]'s unasked-for aside.
pub const BOOT_ANSWER: Capped = Capped {
    budget: ANSWER_CEILING,
};

/// **The most characters any one answer is meant to carry.** The operator ruled
/// one ceiling for every answer, and the boot's was the first: measured against
/// a real client, about 30,000 characters render inline and roughly 50,000 do
/// not, so this sits with margin below the render boundary.
///
/// **A list fills against it in its own order and says what it left out.** The
/// ceiling is never applied by cutting a finished answer, which would lose the
/// order the list was ranked in: each verb that returns a collection spends the
/// characters left once the rest of its answer is counted, through
/// [`Capped::beside`].
pub const ANSWER_CEILING: usize = 28_000;

impl Capped {
    /// **The budget a collection has once the rest of its answer is counted.**
    /// `rest` is the characters everything else in the answer takes. The result
    /// saturates at nothing, and [`Capped::head`] still serves the first item
    /// whole, so a collection is never emptied by a heavy envelope.
    pub fn beside(rest: usize) -> Capped {
        Capped {
            budget: ANSWER_CEILING.saturating_sub(rest),
        }
    }
}

/// **How many marked rules a boot carries for a bot that has no `rule_seats`
/// of its own** — the default of the backpack's other axis, counted in things
/// rather than characters. A bot's own number is the key `rule_seats` on the
/// bot, written by a different identity and read the way a room's capacity is
/// (see [`crate::log::claims::State::limit`]); this is what a bot with no key, or
/// a value that is not a whole number above zero, gets.
///
/// Which records fill the seats is not this constant's question and not
/// anybody's algorithm — a record earns a seat by being marked to carry
/// (`fields.starred == "true"`). **5 is the smallest number that comfortably
/// demonstrates the mechanism, not a considered ceiling**: measured against
/// the heaviest real identity's shape in the store when it was chosen, the
/// served answer cleared [`BOOT_ANSWER`] with room to spare, and the count was
/// ruled not load-bearing. A bot whose floor is larger carries a larger
/// `rule_seats`, and a write that would take a boot over [`BOOT_ANSWER`] is
/// refused where it is written.
pub const CARRIED_RULES: usize = 5;

/// **How many unseated rules a boot lists, one line each** — a hard cap in
/// things, the same kind as [`CARRIED_RULES`] (rule 306). The listing is what a
/// boot cannot cut, so it is bounded by a count and not by a ranking: past it
/// the rest are counted by what they are for and the call that loads them is
/// named. A bot holding sixty rules costs the boot a few group counts beyond
/// this many lines, never sixty lines.
pub const UNSEATED_LISTED: usize = 20;

/// **How many bots a boot names, one handle each** — a hard cap in things, the
/// same kind as [`UNSEATED_LISTED`] (rule 306). The roster is the one part of a
/// named boot's floor that grows with the number of bots, so it is bounded by a
/// count and not by a ranking: past it the rest are counted and the calls that
/// list them all are named. The caller's own bot always has a place in it.
pub const BOTS_LISTED: usize = 20;

/// **How many purpose groups a boot counts the left-out rules under** — a hard
/// cap in things, beside [`UNSEATED_LISTED`] and for the same reason. A rule's
/// `purpose` is whatever its writer typed, so grouping by it uncapped lets a
/// bot with a distinct purpose per rule cost a boot a line per rule after all.
/// The largest groups are named, and what the cap leaves out is counted as one
/// figure, so the counts still add up to the rules left out.
pub const UNSEATED_GROUPS: usize = 10;

/// **One line of the unseated-rule listing** — a whole `subject` or the rule's
/// words when short, else an address-reading note. Short, because twenty ride
/// every boot of a bot whose floor can already sit near the ceiling.
pub const UNSEATED_LINE: Fitted = Fitted {
    name: "unseated-line",
    budget: 80,
    ellipsis: Ellipsis::WithinBudget,
    flatten: true,
    strip_unprintable: false,
    when_empty: None,
};

#[cfg(test)]
mod tests {
    use super::*;

    /// Only the fenced-block neighbour strips, and only it falls back.
    #[test]
    fn stripping_and_the_empty_fallback_belong_to_the_strategy() {
        assert_eq!(
            FOCUS_LINE.render("a `fence` and a \u{7}bell"),
            "a fence and a bell"
        );
        assert_eq!(FOCUS_LINE.render("   "), FRESH_FOCUS);
    }

    /// **The body digest's golden**, kept here because this strategy is the one
    /// whose output is never stored — it is computed per response, so it has no
    /// call site to pin it at.
    #[test]
    fn the_body_digest_golden() {
        assert_eq!(
            BODY_DIGEST.render("the shipment landed"),
            "the shipment landed"
        );
        assert_eq!(
            BODY_DIGEST.render("the shipment landed\n\nand the crates are stacked"),
            "the shipment landed and the crates are stacked",
            "a multi-line body reads as one line of preview"
        );
        assert_eq!(
            BODY_DIGEST.render(&"counted the crates. ".repeat(20)),
            format!("{}counted the crates.…", "counted the crates. ".repeat(5)),
            "…and a long one is cut inside the budget"
        );
        assert!(BODY_DIGEST.render(&"x".repeat(500)).chars().count() <= BODY_DIGEST.budget);
        assert_eq!(
            BODY_DIGEST.render("   "),
            "",
            "an empty body previews as nothing"
        );
    }

    /// A budget of zero is no strategy declared here, and a public type with
    /// public fields must still not panic on one.
    #[test]
    fn a_zero_budget_cuts_rather_than_underflowing() {
        let nothing = Fitted {
            budget: 0,
            ..BODY_DIGEST
        };
        assert_eq!(nothing.render("anything at all"), "…");
    }

    /// An outcome record keeps the writer's own spacing — it is one line
    /// already, and collapsing it would be an edit nobody asked for.
    #[test]
    fn an_outcome_record_is_not_reflowed() {
        assert_eq!(
            OUTCOME_NOTES.render("filed  under   shipments"),
            "filed  under   shipments"
        );
    }
}

/// **The bound on a collection an answer carries.**
#[cfg(test)]
mod a_collection_fitted_to_one_response {
    use super::*;

    /// Nine-character items, so what the budget buys is countable.
    const ITEM: usize = 9;

    fn items(count: usize) -> Vec<String> {
        let all: Vec<String> = (0..count).map(|n| format!("item-{n:04}")).collect();
        assert!(all.iter().all(|i| i.chars().count() == ITEM));
        all
    }

    fn tail(budget: usize, all: &[String]) -> Kept<'_, String> {
        Capped { budget }.tail(all, |i| i.chars().count())
    }

    /// **The newest items, in the collection's own order, and the rest counted.**
    #[test]
    fn the_tail_is_what_fits_and_the_rest_is_counted() {
        let all = items(10);
        let kept = tail(25, &all);
        assert_eq!(kept.kept(), ["item-0008", "item-0009"]);
        assert_eq!(kept.omitted(), 8);
        assert!(kept.elided());
    }

    /// A collection inside its budget arrives whole, and says nothing was left
    /// out — the positive the elision depends on.
    ///
    /// **Sized to exactly the budget**, because that is the boundary: a bound
    /// that dropped the last item that fits would cost a reader a record for
    /// nothing, and a budget with room to spare in it tests neither answer.
    #[test]
    fn a_collection_that_fills_its_budget_exactly_is_whole_and_not_elided() {
        let all = items(3);
        let kept = tail(3 * ITEM, &all);
        assert_eq!(kept.kept().len(), 3);
        assert_eq!(kept.omitted(), 0);
        assert!(!kept.elided());

        // …and one character less is one item less, so the assertion above is
        // the boundary rather than a budget nowhere near it.
        assert_eq!(tail(3 * ITEM - 1, &all).kept().len(), 2);
    }

    /// **One item larger than the whole budget is still served.** These are
    /// records somebody wrote: half of one says something its writer did not,
    /// and an answer carrying none of a record is not an answer.
    #[test]
    fn an_item_over_the_budget_comes_back_whole_and_alone() {
        let all = vec!["short".to_string(), "w".repeat(500)];
        let kept = tail(100, &all);
        assert_eq!(kept.kept().len(), 1);
        assert_eq!(kept.kept()[0].chars().count(), 500);
        assert_eq!(kept.omitted(), 1);
    }

    /// Nothing to serve is not an elision.
    #[test]
    fn an_empty_collection_leaves_nothing_out() {
        let all: Vec<String> = Vec::new();
        let kept = tail(100, &all);
        assert!(kept.kept().is_empty());
        assert_eq!(kept.omitted(), 0);
        assert!(!kept.elided());
    }
}

#[cfg(test)]
mod prose_forgives_what_was_measured {
    use super::*;

    /// **`head_or_none` may keep nothing — the property `head` is not allowed
    /// to have.** A first candidate that alone exceeds the budget is declined
    /// rather than served regardless: paired with the case below, where a
    /// candidate that fits is still kept, so the negative here is not just a
    /// budget of zero.
    #[test]
    fn head_or_none_declines_a_first_candidate_that_alone_exceeds_budget() {
        let kept = (Capped { budget: 10 }).head_or_none(&[20], |n| *n);
        assert!(
            kept.kept().is_empty(),
            "a lone oversized candidate must not be served: {:?}",
            kept.kept()
        );
        assert_eq!(kept.omitted(), 1);
    }

    /// The positive `head_or_none_declines_a_first_candidate_that_alone_exceeds_budget`
    /// depends on: a candidate that fits is still kept, the same as `head`.
    #[test]
    fn head_or_none_still_keeps_a_prefix_that_fits() {
        let kept = (Capped { budget: 10 }).head_or_none(&[4, 4, 4], |n| *n);
        assert_eq!(
            kept.kept(),
            &[4, 4],
            "the third does not fit after the first two"
        );
        assert_eq!(kept.omitted(), 1);
    }

    /// **One ceiling, and the boot's is the same number.** The literal is pinned
    /// once, because the operator ruled it and nothing outside this process
    /// declares it; the boot's budget is read through the constant so the two
    /// cannot drift.
    #[test]
    fn one_ceiling_serves_every_answer_and_the_boot_is_the_same_number() {
        assert_eq!(ANSWER_CEILING, 28_000);
        assert_eq!(BOOT_ANSWER.budget, ANSWER_CEILING);
    }

    /// **A collection spends what the rest of its answer leaves.** The envelope
    /// is counted first, a collection that would pass the ceiling is cut at a
    /// whole item, and an envelope heavier than the ceiling still leaves the
    /// first item standing rather than an empty collection.
    #[test]
    fn a_collection_fills_the_room_left_beside_the_rest_of_its_answer() {
        let items = [10_000usize, 10_000, 10_000];
        let kept = Capped::beside(2_000).head(&items, |n| *n);
        assert_eq!(kept.kept().len(), 2, "20,000 of the 26,000 left");
        assert_eq!(kept.omitted(), 1);

        let kept = Capped::beside(ANSWER_CEILING + 5).head(&items, |n| *n);
        assert_eq!(kept.kept().len(), 1, "the first item is served whole");
        assert_eq!(kept.omitted(), 2);
    }
}
