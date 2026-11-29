//! Vocabulary rules for the served corpus.

use crate::served::corpus::assert_description_names;
use crate::*;

#[derive(Clone, Copy)]
enum Scope {
    Text,
    Sentence,
}

struct Replacement<'a> {
    places: &'a [&'a str],
    holds: fn(&str) -> bool,
    why: &'a str,
}

struct Sweep<'a> {
    name: &'a str,
    scope: Scope,
    patterns: &'a [(&'a str, &'a str)],
    applies: fn(&str) -> bool,
    matches: fn(&str, &str) -> bool,
    exceptions: &'a [(&'a str, &'a str)],
    replacement: Option<Replacement<'a>>,
}

impl Sweep<'_> {
    fn check(&self, served: &[(String, String)]) {
        assert!(!served.is_empty(), "{}: no text was gathered", self.name);
        assert!(!self.patterns.is_empty(), "{}: no patterns", self.name);
        let mut problems = Vec::new();
        let mut unused: Vec<_> = self.exceptions.iter().collect();
        let mut taught = std::collections::BTreeSet::new();
        for (place, text) in served {
            let units = match self.scope {
                Scope::Text => vec![text.to_lowercase()],
                Scope::Sentence => sentences(text),
            };
            for unit in units {
                if let Some(replacement) = &self.replacement
                    && (replacement.holds)(&unit)
                {
                    taught.insert(place.as_str());
                }
                if !(self.applies)(&unit) {
                    continue;
                }
                for (marker, why) in self.patterns {
                    if !(self.matches)(&unit, marker) {
                        continue;
                    }
                    if let Some(at) = unused
                        .iter()
                        .position(|(p, m)| *p == place.as_str() && m == marker)
                    {
                        unused.remove(at);
                    }
                    if !self
                        .exceptions
                        .iter()
                        .any(|(p, m)| *p == place.as_str() && m == marker)
                    {
                        problems.push(format!("{place} says {marker:?}: {why}"));
                    }
                }
            }
        }
        for (place, marker) in unused {
            problems.push(format!("unused exception: {place} / {marker}"));
        }
        if let Some(replacement) = &self.replacement {
            for place in replacement.places {
                if !taught.contains(*place) {
                    problems.push(format!("{place}: {}", replacement.why));
                }
            }
        }
        assert!(
            problems.is_empty(),
            "{}:\n{}",
            self.name,
            problems.join("\n")
        );
    }
}

/// Whether this text uses `word` as a word, rather than as a run of letters
/// inside a longer one. The plural counts: a trailing `s` is the same word.
///
/// **A substring match cannot carry a rule about short words.** "row" sits
/// inside "grow", "narrow" and "browser"; "card" sits inside "discard". Every
/// one of those is ordinary English doing its job, so a substring test reports
/// sentences that are correct and the list below stops being usable for exactly
/// the words most likely to leak.
pub(crate) fn mentions(haystack: &str, word: &str) -> bool {
    haystack.match_indices(word).any(|(at, _)| {
        let opens = haystack[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let mut rest = haystack[at + word.len()..].chars();
        let closes = match rest.next() {
            None => true,
            Some('s') => rest.next().is_none_or(|c| !c.is_alphanumeric()),
            Some(c) => !c.is_alphanumeric(),
        };
        opens && closes
    })
}

/// **The boundary rule is what lets the list below carry a short word.**
///
/// Both directions matter and they fail differently: matching inside a longer
/// word reports correct sentences until somebody deletes the entry to get the
/// suite green, and matching nothing at all leaves a guard that passes because
/// it looks at nothing.
#[test]
fn a_word_is_only_found_where_it_is_a_word() {
    assert!(mentions("a fact is one row on the page", "row"));
    assert!(mentions("two rows", "row"), "the plural is the same word");
    assert!(mentions("row", "row"), "the whole text can be the word");
    assert!(mentions("a crm-card id", "card"), "a hyphen ends a word");

    assert!(!mentions("the graph is meant to grow", "row"));
    assert!(!mentions("narrowed to one kind", "row"));
    assert!(!mentions("a browser with no repository", "row"));
    assert!(!mentions("documented elsewhere", "document"));
}

/// **The prose an agent reads describes the system that exists.**
///
/// For an MCP server the prose IS the interface: a session boots, reads this
/// text, and forms its whole world model from it. So text teaching a retired
/// design is not a documentation lapse — it is a wrong interface, and an agent
/// that believes it acts on it. The deploy-boundary review found six of these
/// at once, all describing the pre-migration world, and one of them would have
/// made a bot refuse to open its own inbox.
///
/// An agent must never be taught the store's shape — not its business, and
/// it will be wrong again — and must never be sent to repair something in a
/// system that does not hold it. **That covers the store serving today as well
/// as the one that was retired** (rule 53): a word true only of the product
/// underneath is a word that stops being true when the product is swapped, and
/// an agent taught it has to unlearn a model rather than read a new sentence.
///
/// Six point-fixes would have left the seventh. This is the class.
#[tokio::test]
async fn no_agent_facing_text_teaches_the_store() {
    // Each word, and what an agent wrongly concludes from meeting it.
    const RETIRED: &[(&str, &str)] = &[
        ("card", "a message is a record in a box, not a card"),
        ("kanban", "the board is gone"),
        ("funnel", "there are no columns to move between"),
        ("task board", "mail left the task layer entirely"),
        ("task system", "mail left the task layer entirely"),
        (
            "mailbox label",
            "a box is owned by its bot, not a label on something else",
        ),
        // "document" was here while it meant a file the store kept entities in. A
        // document is now a kind an agent writes and reads (rule 449), so the word
        // is the agent's own.
        (
            "row",
            "a fact is a claim, not a line in whatever table holds it today",
        ),
    ];
    // **The one legitimate use, allowlisted by name and by reason.** The word
    // survives in one place: `crm-card` as an example SOURCE value, which is a
    // label the operator's own records carry rather than a grammar jojobot
    // enforces. `crm` itself teaches no grammar — the task layer
    // decides how it addresses things
    // (`jojobot_domain::memory::validate_crm`). The rule is that no text
    // teaches JOJOBOT'S store; blanking the word here would turn a true
    // sentence false. Each entry must actually be hit — a stale exception
    // fails below, so this cannot quietly become a place to put new ones.
    // The existing source example is read in the schema and as a lifted argument.
    const ALLOWED: &[(&str, &str)] = &[
        ("add_entity's argument schema", "card"),
        ("`add_entity` — argument `/inputSchema.source`", "card"),
    ];

    let served = crate::served::corpus::texts(crate::served::corpus::WITH_SOURCE).await;
    Sweep {
        name: "The served text teaches the store",
        scope: Scope::Text,
        patterns: RETIRED,
        applies: |_| true,
        matches: mentions,
        exceptions: ALLOWED,
        replacement: None,
    }
    .check(&served);
}

/// The sentences of one piece of served text, lowercased.
///
/// **A line break is not a sentence end here.** An argument doc reaches the
/// schema wrapped where its doc comment was wrapped — as the two characters
/// `\n`, since the schema arrives JSON-escaped — so a check that cut at those
/// would read the halves of one claim as two unrelated sentences and see
/// neither whole. Breaks become spaces; only the sentence marks divide.
pub(crate) fn sentences(text: &str) -> Vec<String> {
    text.replace("\\n", " ")
        .replace('\n', " ")
        .split(['.', '!', '?'])
        .map(str::to_lowercase)
        .collect()
}

/// Whether this sentence says `marker` — as a word, or verbatim when the marker
/// is a phrase.
pub(crate) fn says(sentence: &str, marker: &str) -> bool {
    if marker.contains(' ') {
        sentence.contains(marker)
    } else {
        mentions(sentence, marker)
    }
}

/// **What a kind requires is read off the kinds, and the served text has to
/// agree with it.**
///
/// A kind may name keys the things of that kind must keep, and the floor rule
/// refuses a write that would drop one. Whether any shipped kind does that is a
/// fact about the kind table, so this case reads the table rather than a
/// sentence somebody wrote about it: **a claim stating what is true today is a
/// claim nothing re-checks**, and this is the re-check.
///
/// **The failure it exists for is not a missing sentence, it is permission.** A
/// session reading that nothing is held to anything plans writes on that basis
/// and meets the refusal on the first loop it edits.
///
/// **Both halves, in one read.** The absence of the false claim passes
/// identically against a build serving no text at all, so the corpus is
/// asserted first and the required keys are asserted by name. The names are
/// derived from the kinds, so a kind that gains a required key fails this until
/// the refusal for dropping it names it. **A teaching goes where its subject is
/// met**: for a dropped key that is the refusal, which no list in the essay can
/// replace for a kind somebody declares. A sentence about kinds is looked for by
/// its marker words, and a key in the refusal is looked for with the kind's name
/// beside it.
#[tokio::test]
async fn no_agent_facing_text_says_a_kind_holds_a_thing_to_nothing() {
    use jojobot_domain::memory::kinds;

    // **Read off the kinds, never written down here.** Each shipped kind with
    // the keys its things have to keep.
    let holding: Vec<(&str, Vec<String>)> = kinds::SHIPPED
        .iter()
        .map(|token| {
            let required: Vec<String> = kinds::keys_of(token)
                .into_iter()
                .filter(|field| field.required)
                .map(|field| field.key)
                .collect();
            (*token, required)
        })
        .filter(|(_, required)| !required.is_empty())
        .collect();

    let served = crate::served::corpus::texts(crate::served::corpus::WITH_SOURCE).await;
    assert!(
        !served.is_empty(),
        "nothing was gathered, so the sweep below reads no text at all and passes on an empty          corpus"
    );

    // A sentence about kinds that says the floor is empty. The markers are the
    // claim rather than one wording of it: what makes such a sentence wrong is
    // that it tells a caller no kind holds anything.
    const EMPTY_FLOOR: &[&str] = &["names any key", "held to anything", "holds nothing to"];
    let mut claiming: Vec<String> = Vec::new();
    for (what, text) in &served {
        for sentence in sentences(text) {
            if !mentions(&sentence, "kind") {
                continue;
            }
            for marker in EMPTY_FLOOR {
                if says(&sentence, marker) {
                    claiming.push(format!("{what} says {marker:?} of a kind"));
                }
            }
        }
    }
    assert!(
        holding.is_empty() || claiming.is_empty(),
        "the kinds hold things to keys ({holding:?}) and agent-facing text says they hold them          to nothing. A session reads that as permission and plans a write the floor rule          refuses:
  {}",
        claiming.join("
  "),
    );

    // …and the true claim in its place: **the refusal for a write that drops a
    // required key names the kind and the key.** A teaching goes where its subject
    // is met, and for a dropped key that is the refusal; no list in the essay can
    // cover a kind somebody declares. Driven for every key of every shipped kind
    // that holds a thing to any, with a thing that meets its floor and the write
    // that would take one key off it.
    for (token, required) in &holding {
        let fields = kinds::keys_of(token);
        let sample = |field: &jojobot_domain::memory::types::Field| -> String {
            use jojobot_domain::memory::types::ValueType;
            match (&field.holds, &field.points_at) {
                (_, Some(kinds)) => format!("{}:alpha", kinds.first_token()),
                (ValueType::Date, _) => "2026-01-01".to_string(),
                (ValueType::Number, _) => "1".to_string(),
                _ => "alpha".to_string(),
            }
        };
        let before: std::collections::BTreeMap<String, String> = fields
            .iter()
            .filter(|field| field.required)
            .map(|field| (field.key.clone(), sample(field)))
            .collect();
        let declared = [jojobot_domain::memory::types::DeclaredType::new(
            token,
            fields.clone(),
        )];
        for key in required {
            let mut after = before.clone();
            after.remove(key);
            let refusal = jojobot_domain::memory::guard_fit(token, &before, &after, &declared)
                .expect_err(&format!("dropping `{key}` off a {token} is refused"))
                .to_string();
            assert!(
                refusal.contains(&format!("'{token}'")) && refusal.contains(key.as_str()),
                "the refusal for dropping `{key}` off a {token} does not name both: {refusal}"
            );
        }
    }
}

/// **A thing's fields are its WRITES, and the served text says so.**
///
/// The fold is over every write on a thing, the newest write of each key
/// winning, and a write that takes a key off takes it off the thing. A text
/// saying a thing's fields are the fields of every RECORD about it, folded
/// together — the union of its records' keys — describes a different store. An
/// agent reading that concludes that clearing a key on one record leaves the
/// key alive from another, and plans a write on that basis. The shipped contract says which system exists: two records
/// projecting `{chain_wear: 9}` and `{}`, and the thing does not hold the key
/// (`a_cleared_key_is_not_resurrected_by_an_older_record`).
///
/// `no_agent_facing_text_teaches_the_store` cannot reach this one. That guard
/// sweeps for retired WORDS, and every word in the false sentence is current —
/// what is wrong here is the claim.
#[tokio::test]
async fn no_agent_facing_text_folds_the_records() {
    // A sentence that names a thing's records AND one of these is saying the
    // fold is taken over the records.
    const UNION: &[(&str, &str)] = &[
        (
            "folded",
            "the fold is over the writes, not over the records",
        ),
        (
            "together",
            "records do not combine — the newest write of a key is the whole answer for it",
        ),
        (
            "between them",
            "a key one record dropped is not held up by another record that carries it",
        ),
    ];
    // Where the model itself is taught, and where it therefore has to be right:
    // the essay a fresh session reads, the instructions a client is handed on
    // connect, and the contract of the verb that serves the fields.
    const TAUGHT_BY: &[&str] = &[
        "the orientation essay",
        "Instructions sent at connection",
        "`recall` — description",
    ];

    let served = crate::served::corpus::texts(crate::served::corpus::WITH_SOURCE).await;
    Sweep {
        name: "The served text folds records instead of writes",
        scope: Scope::Sentence,
        patterns: UNION,
        applies: |sentence| mentions(sentence, "record"),
        matches: says,
        exceptions: &[],
        replacement: Some(Replacement {
            places: TAUGHT_BY,
            holds: |sentence| {
                (says(sentence, "folded") || says(sentence, "fold"))
                    && says(sentence, "write")
                    && says(sentence, "newest")
            },
            why: "The fold must be over writes, with the newest winning.",
        }),
    }
    .check(&served);
}

/// What a sentence about a handle says when it promises rather than
/// describes, and what an agent does with it.
///
/// **No half of this retires once a rename verb ships.** A handle never
/// becomes permanent — that half of the claim is false on the day the verb
/// lands exactly as it is false today, so a sentence saying "permanent" or
/// "forever" of a handle is still wrong afterwards and stays checked here
/// unconditionally.
const FOREVER: &[(&str, &str)] = &[
    (
        "permanent",
        "a handle is what a thing is called, and nothing holds it still",
    ),
    (
        "permanently",
        "a handle is what a thing is called, and nothing holds it still",
    ),
    (
        "never change",
        "nothing about a handle is guaranteed to outlive the record it names",
    ),
    (
        "cannot change",
        "nothing about a handle is guaranteed to outlive the record it names",
    ),
    (
        "forever",
        "a caller told this writes handles into append-only text that nothing can repair",
    ),
    (
        "in a year",
        "advice to pick a handle that outlasts the year is the promise as an instruction, and \
         a caller acts on an instruction",
    ),
];

/// **What a rename verb's OWN description must not claim.**
///
/// Pairing "rename" with "handle" used to be forbidden outright, because no
/// verb existed and text that ran ahead of the code was the failure this
/// build had already paid for once. **That ban does not survive the verb
/// shipping**: the day a rename is real, "renaming changes the handle" is a
/// true sentence, and forbidding the pairing would forbid describing the
/// capability at all.
///
/// **What replaces it is narrower and does not expire.** A rename mechanism
/// this build actually ships follows a mention and an edge (rule 243) —
/// nothing else: free prose that never used `@kind:slug`, a merge's own
/// redirect, and every system outside jojobot are untouched by it. A
/// description claiming the move is free, automatic in full, or leaves
/// nothing for the caller to do is false regardless of which verb ships,
/// because *some* of what named the old handle is never rewritten — that is
/// the whole reason a rename needed this protection in the first place.
const OVERPROMISED: &[(&str, &str)] = &[
    (
        "at no cost",
        "a rename leaves every copy outside a mention or an edge unrepaired, which is a cost \
         a caller pays",
    ),
    (
        "no cost",
        "a rename leaves every copy outside a mention or an edge unrepaired, which is a cost \
         a caller pays",
    ),
    (
        "automatically update",
        "only a mention and an edge follow a rename; free prose, a merge's redirect, and every \
         system outside jojobot do not",
    ),
    (
        "updates everything",
        "only a mention and an edge follow a rename; free prose, a merge's redirect, and every \
         system outside jojobot do not",
    ),
    (
        "nothing to update",
        "a caller who wrote a handle outside a mention has something to update, and this \
         claims otherwise",
    ),
    (
        "nothing further",
        "the same overclaim as \"nothing to update\", in the words a checklist reads",
    ),
    (
        "no further action",
        "the same overclaim as \"nothing to update\", in the words a checklist reads",
    ),
    (
        "renaming is free",
        "a caller pays for it in the copies a rename cannot repair",
    ),
];

/// **A handle is described, never promised.**
///
/// The operator settled it: a thing is referenced by an opaque id underneath,
/// so the handle can move without breaking a link (rule 205), and that id
/// stays internal — the handle remains the only name a caller sees or sends
/// (rule 209). **Neither half is built.** What ships now is the surface
/// giving up the opposite claim (rule 155): three served texts told a caller
/// a handle is permanent, and one of them was advice rather than description
/// — "choose one that will still be right in a year" tells a caller to act on
/// the promise.
///
/// **The act it produces is the damage.** A caller that reads a handle as
/// safe forever writes it as free prose that never used `@kind:slug` — the
/// one shape a rename genuinely cannot reach, since nothing marks it as a
/// link to follow. A message body, a journal beat and a chronology entry are
/// not that shape any more (rule 260): each resolves a mention the same way
/// a claim's content does, and text written before that was true was
/// migrated once. Each day the promise stands, more of a handle is written
/// as bare prose instead of a mention, which is the copy that stays behind.
///
/// **The reversal is asserted too, and it is not the same shape as the
/// promise.** [`OVERPROMISED`] is what a rename verb's own description must
/// not claim — the promise it replaces once the verb ships, rather than a
/// ban on the verb existing at all. The sweep forbids [`FOREVER`] and
/// [`OVERPROMISED`], and then requires the description that replaces the
/// original promise — a caller who comes away thinking a handle is disposable
/// has been told a third wrong thing.
#[tokio::test]
async fn no_agent_facing_text_promises_a_permanent_handle() {
    // Where a session learns what a handle IS: the essay a fresh one reads,
    // the instructions a client gets on connect, and the argument that asks a
    // caller to choose one.
    const TAUGHT_BY: &[&str] = &[
        "the orientation essay",
        "Instructions sent at connection",
        "add_entity's argument schema",
    ];

    let served = crate::served::corpus::texts(crate::served::corpus::WITH_SOURCE).await;
    let patterns: Vec<_> = FOREVER.iter().chain(OVERPROMISED).copied().collect();
    Sweep {
        name: "The served text overpromises what follows a handle",
        scope: Scope::Sentence,
        patterns: &patterns,
        applies: |sentence| mentions(sentence, "handle"),
        matches: says,
        exceptions: &[],
        replacement: Some(Replacement {
            places: TAUGHT_BY,
            holds: |sentence| mentions(sentence, "handle") && says(sentence, "addressed"),
            why: "A handle is what an entity is addressed by.",
        }),
    }
    .check(&served);
}

/// **The second, independent half: a description of the capability must name
/// a limit on it, rather than merely avoiding [`OVERPROMISED`]'s known lies.**
///
/// [`OVERPROMISED`] forbids specific ways to over-claim — the ones somebody
/// thought to write down. **A phrase list is beaten by a sixth phrasing
/// nobody listed**, the same objection this build already has about a
/// denylist elsewhere. This is the positive form instead: rather than
/// forbidding ways to overclaim, it requires the description to say
/// something true. There is one way to satisfy "name a limit" and many ways
/// to avoid saying one, so this does not expire the way a phrase list does —
/// it stays true as more things start following a rename, because the
/// sentence has to be re-earned each time the set of what follows changes.
///
/// 🚨 **Presence is not correctness, and this checks presence only.** A
/// description could pair "rename" with a sentence naming a limit that is
/// honest-sounding, incomplete, or stale, and this would still pass —
/// nothing here reads a sentence for whether the limit it names is the real
/// one. That is why [`OVERPROMISED`] is not retired in its favour: it
/// catches specific known lies this cannot see past, and this catches
/// silence that a phrase list cannot require against.
///
/// ⚠️ **Scoped to text that actually describes the capability.** Written
/// while nothing did — no served text paired "rename" with "handle" yet,
/// which is the pairing
/// [`no_agent_facing_text_promises_a_permanent_handle`] stopped forbidding —
/// checked once the scope became non-empty rather than skipped outright, so
/// it started asking a real question the day `rename_entity`'s own
/// description shipped without anybody having to remember to come back and
/// re-arm it. It now sweeps that description and its argument schema, and
/// stays armed for whatever served text describes the capability next.
#[tokio::test]
async fn a_description_of_renaming_names_what_does_not_follow_it() {
    let served = crate::served::corpus::texts(crate::served::corpus::WITH_SOURCE).await;
    let unlimited = descriptions_missing_a_named_limit(&served);
    assert!(
        unlimited.is_empty(),
        "this describes renaming a handle and names no limit on what follows it — pair the \
         description with a sentence naming something that does not move: {unlimited:?}",
    );
}

/// **A sentence naming a limit**: something that stays where it was, or a
/// copy no mechanism reaches. Deliberately not the same list as
/// [`OVERPROMISED`] — that list names lies; this one names the true
/// sentence a description needs somewhere in it, and the two are checked
/// independently on purpose.
const NAMES_A_LIMIT: &[&str] = &[
    "does not",
    "is not",
    "are not",
    "elsewhere",
    "already written",
    "outside a mention",
];

/// The sources that describe renaming a handle but name no limit on it —
/// split out so [`a_description_of_renaming_names_what_does_not_follow_it`]
/// can ALSO be pinned against sources written for a test, for the reason
/// [`handle_promise_problem`] was split out: proving the logic against a
/// sentence written for the test is what makes the case mean something
/// beyond "the one real description I already wrote happens to pass."
fn descriptions_missing_a_named_limit(served: &[(String, String)]) -> Vec<&str> {
    let mut describing: Vec<&str> = Vec::new();
    let mut limited: Vec<&str> = Vec::new();
    for (what, text) in served {
        for sentence in sentences(text) {
            if mentions(&sentence, "handle") && says(&sentence, "rename") {
                describing.push(what);
            }
            if NAMES_A_LIMIT.iter().any(|marker| says(&sentence, marker)) {
                limited.push(what);
            }
        }
    }
    describing
        .into_iter()
        .filter(|what| !limited.contains(what))
        .collect()
}

/// 🚨 **A description that pairs "rename" with "handle" and says nothing
/// about a limit is exactly what this is supposed to catch.**
#[test]
fn an_unlimited_rename_description_is_caught() {
    let served = [(
        "a hypothetical rename tool".to_string(),
        "this tool lets you rename the handle an entity answers to.".to_string(),
    )];
    let unlimited = descriptions_missing_a_named_limit(&served);
    assert_eq!(
        unlimited,
        vec!["a hypothetical rename tool"],
        "a description with no named limit was not caught",
    );
}

/// 🚨 **The same description, with a limit named somewhere in it, must read
/// clean** — this is the positive the check exists to require, not merely
/// the negative it exists to catch.
#[test]
fn a_limited_rename_description_reads_clean() {
    let served = [(
        "a hypothetical rename tool".to_string(),
        "this tool lets you rename the handle an entity answers to. text written before the \
         rename, outside a mention, is not rewritten."
            .to_string(),
    )];
    let unlimited = descriptions_missing_a_named_limit(&served);
    assert!(
        unlimited.is_empty(),
        "a description naming a real limit was still flagged: {unlimited:?}",
    );
}

/// **One sentence's verdict, split out so it can be pinned against a sentence
/// written for a test rather than only against whatever the corpus holds
/// today.**
///
/// Written while the corpus held nothing about a rename — no verb existed —
/// so a case that only swept the real corpus would have proven this logic
/// works on an empty question. The two tests below, over sentences written
/// for this file rather than gathered from it, are what actually proved the
/// shape `rename_entity`'s own description needed to pass, and what keep
/// proving it as the description's wording changes.
fn handle_promise_problem(sentence: &str) -> Option<String> {
    if !mentions(sentence, "handle") {
        return None;
    }
    for (marker, why) in FOREVER {
        if says(sentence, marker) {
            return Some(format!("says {marker:?} of a handle — {why}"));
        }
    }
    for (marker, why) in OVERPROMISED {
        if says(sentence, marker) {
            return Some(format!("says {marker:?} — {why}"));
        }
    }
    None
}

/// 🚨 **The capability a rename verb ships is no longer forbidden to
/// describe.** An honest sentence pairing "rename" with "handle" — the
/// pairing the old, retired ban forbade outright — must read clean, or this
/// guard would refuse the very verb it exists to let ship truthfully.
#[test]
fn a_capable_descriptions_pairing_is_not_the_overpromise_it_replaced() {
    for honest in [
        "renaming a thing changes the handle it answers to.",
        "the handle can be renamed; a mention written as @kind:slug keeps finding it.",
        "this verb lets you rename the handle an entity answers to.",
    ] {
        assert_eq!(
            handle_promise_problem(honest),
            None,
            "an honest description of the rename capability was refused: {honest:?}",
        );
    }
}

/// 🚨 **What the honest description above must not slide into.** The verb is
/// real; what it does not do — repair a copy that sits outside a mention or
/// an edge — is exactly what these claim it does, and the claim is false
/// whichever verb ships it.
#[test]
fn an_overpromised_rename_is_still_forbidden() {
    for overpromised in [
        "renaming a handle updates everything at no cost.",
        "renaming the handle automatically updates every reference.",
        "once you rename a handle there is nothing further to do.",
        "a handle's renaming is free and needs no further action from the caller.",
    ] {
        assert!(
            handle_promise_problem(overpromised).is_some(),
            "an over-promised description of the rename capability was not refused: \
             {overpromised:?}",
        );
    }
}

/// **The fields are what a thing HOLDS. The kind is what it IS.**
///
/// A thing's fields and a thing's identity were the same sentence while a
/// schema and a kind were the same idea. They are not: a kind is the schema
/// that is also identity (rule 213), and a declared type is a shape that any
/// number of kinds can answer. **The gigs story is the proof and it is in this
/// repository**: a jukebox carries the key a gig carries, honestly, and only
/// the kind separates the two. If fields were identity that jukebox would be a
/// gig.
///
/// So text telling a caller that the fields are what the thing IS teaches an
/// identity the store does not keep — and a caller who believes it writes a
/// key to change what something is, which is a write that will never do that.
///
/// **Asserted as the claim rather than as a sentence**: a sentence that speaks
/// of fields and calls them what the thing is, in whatever words, and the
/// positive that has to replace it — the fields are what the thing holds.
#[tokio::test]
async fn no_agent_facing_text_makes_the_fields_the_identity() {
    // A sentence that names the fields AND says one of these is saying the
    // fields are the thing.
    const IDENTITY: &[(&str, &str)] = &[
        (
            "what the thing is",
            "a kind is what a thing is; the fields are what it holds",
        ),
        (
            "what a thing is",
            "a kind is what a thing is; the fields are what it holds",
        ),
    ];
    // Where the model is taught, so where it has to be right.
    const TAUGHT_BY: &[&str] = &["`recall` — description"];

    let served = crate::served::corpus::texts(crate::served::corpus::WITH_SOURCE).await;
    Sweep {
        name: "The served text makes fields the identity",
        scope: Scope::Sentence,
        patterns: IDENTITY,
        applies: |sentence| mentions(sentence, "field"),
        matches: says,
        exceptions: &[],
        replacement: Some(Replacement {
            places: TAUGHT_BY,
            // A key can hold a value elsewhere without saying what fields are.
            holds: |sentence| {
                mentions(sentence, "field")
                    && mentions(sentence, "thing")
                    && says(sentence, "holds")
            },
            why: "The fields are what a thing holds.",
        }),
    }
    .check(&served);
}

/// **A shape the code can write is a shape the surface names.**
///
/// A session forms its world model from the served text alone. An edge shape
/// that exists in `EdgeShape::ALL` and appears in no description is a
/// capability nobody can reach on purpose: the session picks the nearest shape
/// it was told about, which for an unrecorded link is `about` — and that
/// launders an admission into a claim (rule 98).
///
/// Driven by `ALL`, so a sixth shape fails here the day it is added rather
/// than the day somebody notices it is missing from the essay.
#[tokio::test]
async fn every_edge_shape_is_named_on_the_surface() {
    // **The needle is the token in its served register, `` `shape` ``, never
    // the bare word.** Three of the five tokens are ordinary English — the
    // essay calls a session "the unit of connection", and `about` and
    // `location` appear in running prose everywhere — so a bare-substring
    // needle passes on text that teaches the caller nothing about edges. The
    // backticked form is how every shape is offered to a caller, and it is
    // what a caller copies.
    let mut unnamed: Vec<String> = Vec::new();
    for shape in EdgeShape::ALL {
        let needle = format!("`{}`", shape.as_token());
        let named = crate::served::corpus::texts(crate::served::corpus::SERVED)
            .await
            .iter()
            .any(|(_, text)| text.to_lowercase().contains(&needle));
        if !named {
            unnamed.push(needle);
        }
    }
    assert!(
        unnamed.is_empty(),
        "these edge shapes are built and invisible — a caller cannot ask for what nothing names, \
         so the shape it reaches for instead says something the record does not: {unnamed:?}"
    );
}

/// **There is one correction route in the served text: archive, and capture
/// the replacement.** Some texts told a caller to rewrite a claim's content to
/// state the negative truth, against the essay and the brief, which say a
/// negation is never the shape a correction takes. No description, essay,
/// skill or refusal says it now, and `update_fact` and `retract` name the
/// archive.
#[test]
fn no_served_text_teaches_a_rewrite_to_state_the_negative_truth() {
    let tools = Jojobot::tool_router().list_all();
    for tool in &tools {
        let description = tool.description.as_deref().unwrap_or_default();
        assert!(
            !description.contains("negative truth"),
            "{}'s description teaches a rewrite to state the negative truth: {description}",
            tool.name
        );
    }
    let essay = crate::orientation::essay::orientation();
    assert!(!essay.contains("negative truth"), "the essay teaches it");
    let refusal = crate::memory::parse::parse_status("negated")
        .expect_err("negated is not a status")
        .message
        .to_string();
    assert!(
        !refusal.contains("negative truth") && refusal.contains("archive"),
        "the refusal of `negated` teaches a rewrite, or leaves out the archive: {refusal}"
    );
    assert_description_names("update_fact", &["archive", "capture the replacement"]);
    assert_description_names("retract", &["archive", "capture"]);
}

/// **Nothing agent-facing tells a caller to declare who it is.**
///
/// `sender` is derived from the `sid`, so no verb takes it as an argument.
/// With the argument gate — see [`crate::arguments`] — a text naming it costs
/// the call rather than only the truth: a caller following the sentence sends
/// a top-level argument `post_message` does not implement, gets `blocked`
/// before dispatch, and the message it meant to leave is never written. The
/// text is what breaks the call, and the refusal contradicting the surface's
/// own words is the caller's only clue.
///
/// **Asserted as absence of the token, not as a list of today's
/// sentences.** The essay and `post_message` have no honest use for the
/// word: the caller does not supply one, so any sentence that reaches for
/// it is describing a parameter that is not there, whatever its wording.
/// `list_sent` is the one verb that still takes a `sender` — somebody
/// else's, to ask after their mail — so it is the one place the token
/// belongs.
#[test]
fn no_agent_facing_text_asks_a_caller_to_declare_a_sender() {
    assert!(
        !crate::orientation::essay::orientation().contains("`sender`"),
        "the essay still asks a caller for a sender it does not supply"
    );
    let tools = Jojobot::tool_router().list_all();
    let post = tools
        .iter()
        .find(|t| t.name == "post_message")
        .expect("post_message is a tool");
    let description = post.description.as_deref().unwrap_or_default();
    assert!(
        !description.contains("`sender`"),
        "post_message still describes a `sender` parameter it does not take: {description}"
    );
}

/// **No served text describes the provenance default as the weakest backing.**
/// A claim nobody confirmed is labelled a hypothesis, and "weakest backing" read
/// cold describes jojobot as a weak place to keep things: a model kept its
/// rulings in a markdown file instead and cited that sentence. The needle is the
/// word, over every text a caller is served, and the corpus is counted first so
/// the case cannot pass over nothing.
#[tokio::test]
async fn no_served_text_calls_the_provenance_default_the_weakest() {
    let texts = crate::served::corpus::texts(crate::served::corpus::SERVED).await;
    assert!(
        texts.len() > 40,
        "the corpus of served texts is too small to be the served surface: {}",
        texts.len()
    );
    for (place, text) in &texts {
        assert!(
            !text.to_lowercase().contains("weakest"),
            "{place} describes the provenance default as the weakest backing"
        );
    }
}

/// **The hypothesis labelling is still taught, and so is where durable things
/// are kept.** The pair for the case above, which passes on an empty corpus of
/// teaching: the instructions say a claim nobody confirmed is labelled a
/// hypothesis until the user confirms it, the essay says the default reads back
/// as one, and the instructions say jojobot is where a fact a later session has
/// to find is kept.
#[test]
fn the_hypothesis_labelling_and_the_place_for_durable_things_are_still_taught() {
    let instructions = crate::instructions();
    assert!(
        instructions.contains("hypothesis") && instructions.contains("confirms"),
        "the instructions do not say what an unconfirmed claim is labelled: {instructions}"
    );
    assert!(
        crate::orientation::essay::orientation().contains("hypothesis"),
        "the essay does not teach the hypothesis labelling"
    );
    assert!(
        instructions.contains("durable"),
        "the instructions do not say jojobot is where durable things are kept"
    );
}

/// **No token reaches a reader.** A description, an argument's description or
/// the essay that still carries `{{lease}}`, `{{offer}}` or `{{code}}` says a
/// number was never put in.
#[tokio::test]
async fn no_served_text_carries_an_unfilled_window_token() {
    for (verb, text) in crate::served::corpus::texts(&[
        crate::served::corpus::Origin::Tool,
        crate::served::corpus::Origin::Argument,
    ])
    .await
    {
        assert!(
            !crate::windows::unfilled(&text),
            "{verb} serves a window token nobody filled: {text}"
        );
    }
    let essay = crate::orientation::essay::orientation();
    assert!(
        !crate::windows::unfilled(&essay),
        "the orientation essay serves a window token nobody filled"
    );
}

/// **No description says the same paragraph twice.** A paragraph that appears
/// twice inside one description, a tool's or an argument's, spends a reader's
/// context to hear it again. Short lines are left out: a heading or a one-word
/// line repeats on purpose.
#[tokio::test]
async fn no_served_description_repeats_a_paragraph() {
    let mut repeated = Vec::new();
    for (verb, text) in crate::served::corpus::texts(&[
        crate::served::corpus::Origin::Tool,
        crate::served::corpus::Origin::Argument,
    ])
    .await
    {
        let mut seen = std::collections::BTreeSet::new();
        for paragraph in text.split("\n\n").map(str::trim) {
            if paragraph.chars().count() < 60 {
                continue;
            }
            if !seen.insert(paragraph.to_string()) {
                repeated.push(format!(
                    "{verb}: {}",
                    paragraph.chars().take(90).collect::<String>()
                ));
            }
        }
    }
    assert!(
        repeated.is_empty(),
        "a description says a paragraph twice:\n{}",
        repeated.join("\n")
    );
}

/// **A KIND holds a thing to its keys and a declared TYPE holds it to nothing,
/// and the essay is where a session learns which.**
///
/// What governs a write is the thing's own KIND. A text saying a declared type
/// blocks a write describes a guard that governs by resemblance: every thing
/// structurally completing any declaration anybody has made becomes subject to
/// it, with nothing offered and nothing switched on. Every session reads this
/// essay at boot and plans against it, so that sentence makes a session expect
/// a refusal that does not come and avoid a write nothing would have stopped.
///
/// **Both halves, or either is worthless**: the mechanism is exercised through
/// the guard every adapter runs, and the essay is read for what it says about
/// it. Prose pinned against no mechanism goes stale, and a mechanism half that
/// only asserted a refusal would pass on a build where a type still governs.
#[test]
fn the_orientation_says_a_kind_holds_a_thing_and_a_type_does_not() {
    use jojobot_domain::memory::guard_fit;
    use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
    use std::collections::BTreeMap;

    let pet = DeclaredType::new("pet", vec![Field::required("species", ValueType::Text)]);
    let fitting: BTreeMap<String, String> = [("species".to_string(), "cat".to_string())]
        .into_iter()
        .collect();
    let refused = guard_fit(
        "pet",
        &fitting,
        &BTreeMap::new(),
        std::slice::from_ref(&pet),
    )
    .expect_err("a kind's key has to survive a write to a thing of that kind");
    assert!(
        refused.to_string().contains("species"),
        "…and the refusal names the key it would lose: {refused}"
    );
    // **The half that says the guard reads the KIND rather than the shape.**
    // The same keys and the same declaration, asked about a thing of another
    // kind: `pet` is a vocabulary this thing answers, and answering is not
    // being held.
    guard_fit(
        "thing",
        &fitting,
        &BTreeMap::new(),
        std::slice::from_ref(&pet),
    )
    .expect("a declaration that is not this thing's kind governs nothing");
    guard_fit("pet", &BTreeMap::new(), &BTreeMap::new(), &[pet])
        .expect("a thing below its kind's floor has nothing to protect, so nothing is refused");

    // Scoped to the paragraph that teaches declaring: "refus" is a word the
    // essay spends elsewhere, on the gates, and a needle over the whole text
    // would find one of those and call it this rule.
    let essay = crate::orientation::essay::orientation();
    let taught = essay
        .lines()
        .find(|line| line.contains("Declare a type"))
        .expect("the essay teaches declaring a type");
    assert!(
        !taught.contains("`must`") || !jojobot_domain::memory::must::SWITCHED_OFF,
        "a type's rule is switched off, and a session told that a `must` refuses a write plans \
         around a refusal that cannot come: {taught}"
    );
    assert!(
        taught.contains("KIND"),
        "…and it has to say what DOES hold a thing to its keys, since a session told only \
         that a type does not will conclude nothing does: {taught}"
    );
    // **A kind can hold a key to one of a named set, and the paragraph says
    // which key and which set.** A project's status holds the shipped five and
    // the words its lists add, and a paragraph that named neither would leave a
    // cold session guessing at the first write it makes on a project. Pinned by the
    // identifiers a caller sends, never by the sentence around them.
    for key in [
        jojobot_domain::memory::kinds::STATUS,
        jojobot_domain::memory::kinds::COLUMNS,
    ] {
        assert!(
            taught.contains(&format!("`{key}`")),
            "the paragraph does not name `{key}`, the key a kind holds to a named set: {taught}"
        );
    }
    for word in jojobot_domain::memory::kinds::WORK_STATUSES {
        assert!(
            taught.contains(word),
            "the paragraph does not name the shipped status '{word}': {taught}"
        );
    }
}
