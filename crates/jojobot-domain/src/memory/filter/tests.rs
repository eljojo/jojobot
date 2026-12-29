use super::*;
use crate::memory::kinds::KindSet;
use crate::memory::types::Field;

#[test]
fn an_order_refuses_a_direction_that_is_neither_word() {
    for (sent, descending) in [
        (None, false),
        (Some("asc"), false),
        (Some("descending"), true),
    ] {
        assert_eq!(Order::asked("name", sent).unwrap().descending, descending);
    }
    assert!(matches!(
        Order::asked("name", Some("sideways")),
        Err(MemoryError::InvalidQuery(_))
    ));
}

/// A bag of fields from pairs.
fn bag(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

/// **Three pieces of work, one for each of three bots**, with the statuses now,
/// next and done. Each is a name and the fields it holds.
fn work() -> Vec<(&'static str, BTreeMap<String, String>)> {
    vec![
        ("gamma", bag(&[("status", "now")])),
        ("delta", bag(&[("status", "next")])),
        ("epsilon", bag(&[("status", "done")])),
    ]
}

/// The names of the work a filter keeps, in the order they came.
fn kept(filter: &Filter) -> Vec<&'static str> {
    work()
        .into_iter()
        .filter(|(_, fields)| filter.holds(fields))
        .map(|(name, _)| name)
        .collect()
}

/// A type declaring one key to hold a value type.
fn declaring(key: &str, holds: ValueType) -> DeclaredType {
    DeclaredType::new("tracked", vec![Field::new(key, holds)])
}

/// **A declaration named like a kind the store declares belongs to that kind**, and
/// the same declaration under a name the store holds no kind for is vocabulary. The
/// kinds are the store's own, so a kind a caller declared is asked of the set given,
/// never of the process.
#[test]
fn a_declaration_is_a_kinds_when_the_store_declares_the_kind_and_vocabulary_when_it_does_not() {
    let declared = [DeclaredType::new(
        "orchard",
        vec![Field::new("cost", ValueType::Number)],
    )];
    let greater = Filter::ordering("cost", Op::Greater, ValueType::Number, "10");
    let holding_it = KindSet::new(vec![(
        "orchard".to_string(),
        crate::memory::types::Origin::Declared,
    )]);
    assert!(
        greater
            .validate(&holding_it, &declared, Some("work"))
            .is_err(),
        "the store's kind owns the declaration, so it licenses nothing on a work"
    );
    assert!(
        greater
            .validate(&KindSet::shipped(), &declared, Some("work"))
            .is_ok(),
        "with no such kind the declaration is vocabulary and licenses the key"
    );
}

/// A type declaring one key to hold a list of text.
fn declaring_a_list(key: &str) -> DeclaredType {
    DeclaredType::new("tracked", vec![Field::listing(key, ValueType::Text)])
}

/// **Any keeps the work that satisfies one of its branches.** Now or next keeps
/// two; the third, done, is the negative, and a single branch keeps only its own.
#[test]
fn any_keeps_what_satisfies_one_branch() {
    let either = Filter::Any(vec![
        Filter::equals("status", "now"),
        Filter::equals("status", "next"),
    ]);
    assert_eq!(kept(&either), ["gamma", "delta"]);
    assert_eq!(kept(&Filter::equals("status", "now")), ["gamma"]);
}

/// **Not keeps what its inner filter refuses.** Not done keeps two, and its
/// positive is the one done thing the inner filter keeps.
#[test]
fn not_keeps_what_the_inner_filter_refuses() {
    let done = Filter::equals("status", "done");
    assert_eq!(kept(&done), ["epsilon"]);
    assert_eq!(kept(&Filter::negated(done)), ["gamma", "delta"]);
}

/// **Not is the complement over the population, and `!=` is not.** A thing with
/// no status is kept by Not(status = done) and refused by status != done, which
/// asks that the key is held. The held things behave alike under both.
#[test]
fn not_includes_what_lacks_the_key_and_not_equals_does_not() {
    let lacking = bag(&[("owner", "gamma")]);
    let held_other = bag(&[("status", "now")]);
    let held_done = bag(&[("status", "done")]);
    let complement = Filter::negated(Filter::equals("status", "done"));
    let differs = Filter::not_equals("status", "done");
    assert!(complement.holds(&lacking));
    assert!(!differs.holds(&lacking));
    assert!(complement.holds(&held_other) && differs.holds(&held_other));
    assert!(!complement.holds(&held_done) && !differs.holds(&held_done));
    assert!(Filter::negated(Filter::is_in("status", &["done", "next"])).holds(&lacking));
}

/// **All wants every branch, and an empty All and an empty Any differ.** Asking
/// nothing holds; an Any with nothing to be satisfied by does not.
#[test]
fn all_wants_every_branch_and_the_empty_lists_differ() {
    let both = Filter::All(vec![
        Filter::exists("status"),
        Filter::negated(Filter::equals("status", "done")),
    ]);
    assert_eq!(kept(&both), ["gamma", "delta"]);
    assert_eq!(
        kept(&Filter::All(Vec::new())).len(),
        3,
        "asking nothing holds"
    );
    assert!(kept(&Filter::Any(Vec::new())).is_empty());
}

/// **Contains finds one whole item of a list and never a piece of one.**
/// `skills.rs` is in `essay.rs, skills.rs`; `skills` is not, though it is a
/// substring of the second item; and `essay.rs` is, so the list is read by item.
#[test]
fn contains_matches_a_whole_item_and_never_a_substring() {
    let touches = bag(&[("touches", "essay.rs, skills.rs")]);
    assert!(Filter::contains("touches", "skills.rs").holds(&touches));
    assert!(Filter::contains("touches", "essay.rs").holds(&touches));
    assert!(!Filter::contains("touches", "skills").holds(&touches));
    assert!(!Filter::contains("touches", "rs").holds(&touches));
    assert!(!Filter::contains("touches", "skills.rs").holds(&bag(&[("other", "skills.rs")])));
}

/// **In holds for a value in the set and for nothing else.**
#[test]
fn in_holds_for_a_value_in_the_set() {
    let in_flight = Filter::is_in("status", &["now", "next"]);
    assert_eq!(kept(&in_flight), ["gamma", "delta"]);
    assert!(kept(&Filter::is_in("status", &[])).is_empty());
}

/// **An ordering is judged on the typed values, never as equality.** A larger
/// number is greater, an equal one is not, an equal one is at least, and a value
/// that is no number is not greater than anything.
#[test]
fn an_ordering_reads_the_values_it_was_licensed_for() {
    let greater = Filter::ordering("cost", Op::Greater, ValueType::Number, "10");
    assert!(greater.holds(&bag(&[("cost", "11")])));
    assert!(
        !greater.holds(&bag(&[("cost", "10")])),
        "equal is not greater"
    );
    assert!(!greater.holds(&bag(&[("cost", "9")])));
    assert!(!greater.holds(&bag(&[("cost", "plenty")])));
    let at_least = Filter::ordering("cost", Op::GreaterOrEqual, ValueType::Number, "10");
    assert!(at_least.holds(&bag(&[("cost", "10")])), "equal is at least");
    assert!(!at_least.holds(&bag(&[("cost", "9")])));
    let at_most = Filter::ordering("cost", Op::LessOrEqual, ValueType::Number, "10");
    assert!(at_most.holds(&bag(&[("cost", "10")])) && at_most.holds(&bag(&[("cost", "9")])));
    assert!(!at_most.holds(&bag(&[("cost", "11")])));
    let after = Filter::ordering("due", Op::Greater, ValueType::Date, "2026-01-01");
    assert!(after.holds(&bag(&[("due", "2026-02-01")])));
    assert!(!after.holds(&bag(&[("due", "2025-12-31")])));
}

/// **A leaf asked of the value under any key holds when some value passes.**
#[test]
fn a_leaf_with_no_key_asks_about_any_value() {
    let anywhere = Filter::anywhere(Test::Equals("now".into()));
    assert!(anywhere.holds(&bag(&[("status", "now"), ("owner", "gamma")])));
    assert!(!anywhere.holds(&bag(&[("status", "next")])));
}

/// **An ordering no declaration licenses is an error that names the declaration
/// that would.** Declared, the same leaf passes; declared as the wrong kind, it
/// is refused again; and equality needs none.
#[test]
fn an_ordering_no_declaration_licenses_is_refused_by_name() {
    let greater = Filter::ordering("cost", Op::Greater, ValueType::Number, "10");
    let refused = greater
        .validate(&KindSet::shipped(), &[], None)
        .expect_err("no type declares cost");
    let said = refused.to_string();
    assert!(
        said.contains("cost") && said.contains("number"),
        "the refusal names the key and the type that would license it: {said}"
    );
    assert!(
        greater
            .validate(
                &KindSet::shipped(),
                &[declaring("cost", ValueType::Number)],
                None
            )
            .is_ok()
    );
    assert!(
        greater
            .validate(
                &KindSet::shipped(),
                &[declaring("cost", ValueType::Text)],
                None
            )
            .is_err(),
        "a key declared text licenses no ordering"
    );
    assert!(
        Filter::equals("cost", "10")
            .validate(&KindSet::shipped(), &[], None)
            .is_ok()
    );
    assert!(
        Filter::is_in("cost", &["10"])
            .validate(&KindSet::shipped(), &[], None)
            .is_ok()
    );
    assert!(
        Filter::exists("cost")
            .validate(&KindSet::shipped(), &[], None)
            .is_ok()
    );
    // The licensing reaches a leaf inside a combination.
    let buried = Filter::negated(Filter::Any(vec![Filter::exists("status"), greater]));
    assert!(buried.validate(&KindSet::shipped(), &[], None).is_err());
}

/// **Contains on a key not declared a list is refused, naming the list
/// declaration that would license it.** Declared a list, it passes; declared a
/// single value of the same type, it does not.
#[test]
fn contains_on_a_key_not_declared_a_list_is_refused_by_name() {
    let contains = Filter::contains("touches", "skills.rs");
    let said = contains
        .validate(&KindSet::shipped(), &[], None)
        .expect_err("no type declares touches")
        .to_string();
    assert!(
        said.contains("touches") && said.contains("list"),
        "the refusal names the key and the list declaration: {said}"
    );
    assert!(
        contains
            .validate(
                &KindSet::shipped(),
                &[declaring("touches", ValueType::Text)],
                None
            )
            .is_err(),
        "a key declared a single text is not a list"
    );
    assert!(
        contains
            .validate(&KindSet::shipped(), &[declaring_a_list("touches")], None)
            .is_ok()
    );
}

/// **A declaration named like a kind belongs to that kind, and a type under any
/// other name is vocabulary.** Vocabulary licenses any kind that carries its
/// key; another kind's declaration licenses nothing; and where the kind and a
/// vocabulary type disagree about one key, the kind's declaration wins.
#[test]
fn a_kind_named_declaration_belongs_to_its_kind() {
    // Which names are kinds is what a booted process knows.
    let greater = Filter::ordering("cost", Op::Greater, ValueType::Number, "10");
    let tracked = [declaring("cost", ValueType::Number)];
    assert!(
        greater
            .validate(&KindSet::shipped(), &tracked, None)
            .is_ok(),
        "any type licenses"
    );
    assert!(
        greater
            .validate(&KindSet::shipped(), &tracked, Some("other"))
            .is_ok(),
        "a type no kind is named for is vocabulary, and licenses any kind"
    );
    let work = |holds| DeclaredType::new("work", vec![Field::new("cost", holds)]);
    assert!(
        greater
            .validate(
                &KindSet::shipped(),
                &[work(ValueType::Number)],
                Some("work")
            )
            .is_ok()
    );
    assert!(
        greater
            .validate(
                &KindSet::shipped(),
                &[work(ValueType::Number)],
                Some("thing")
            )
            .is_err(),
        "work's declaration of cost is work's"
    );
    assert!(
        greater
            .validate(
                &KindSet::shipped(),
                &[work(ValueType::Date), declaring("cost", ValueType::Number)],
                Some("work")
            )
            .is_err(),
        "the kind declared cost a date, and that is its word against a vocabulary number"
    );
    assert!(
        greater
            .validate(
                &KindSet::shipped(),
                &[work(ValueType::Number), declaring("cost", ValueType::Date)],
                Some("work")
            )
            .is_ok(),
        "and a vocabulary date does not undo the kind's number"
    );
}

/// **A comparison against a value that is no value of its type is malformed**, and so is
/// one with no value at all. A word that is no comparison is refused with the words that are.
#[test]
fn a_comparison_in_words_reads_the_value_it_compares_against() {
    let read = |word, wanted| Test::named(Some(word), wanted);
    let after = Test::Order(Op::Greater, Orderable::Date(jiff::civil::date(2026, 1, 1)));
    assert_eq!(read("after", Some(" 2026-01-01 ")).unwrap(), after);
    assert_eq!(read("equals", None).unwrap(), Test::Exists);
    assert_eq!(
        Test::named(None, Some("now")).unwrap(),
        Test::Equals("now".into())
    );
    for (word, wanted, names) in [
        ("after", Some("soon"), "soon"),
        ("less", Some("NaN"), "NaN"),
        ("greater", None, "greater"),
        ("sooner", Some("2026-01-01"), "before"),
    ] {
        let Err(MemoryError::InvalidQuery(refused)) = read(word, wanted) else {
            panic!("'{word}' against {wanted:?} should be refused")
        };
        assert!(refused.contains(names), "{refused}");
    }
}

/// **A leaf that asks nothing is refused**: an empty key, and an ordering that names no
/// key, which no declaration can license. A value asked under any key is fine.
#[test]
fn a_leaf_that_asks_nothing_is_refused() {
    let Filter::Leaf(ordering) = Filter::ordering("cost", Op::Less, ValueType::Number, "10") else {
        panic!("an ordering is a leaf")
    };
    for (filter, asks) in [
        (Filter::exists("  "), false),
        (Filter::anywhere(ordering.test), false),
        (Filter::anywhere(Test::Equals("now".into())), true),
    ] {
        let judged = filter.validate(&KindSet::shipped(), &[], None);
        assert_eq!(judged.is_ok(), asks, "{filter:?}");
    }
}

/// The items an ordering by `key` leaves, by their `name`, and what it said.
fn ordered(
    order: &Order,
    items: &[(&'static str, Option<&str>)],
    declared: &[DeclaredType],
) -> (Vec<&'static str>, Ordered) {
    let items = items.iter();
    let mut items: Vec<_> = items
        .map(|(name, held)| (held.map(str::to_string), *name))
        .collect();
    let said = order.sort(&mut items, &KindSet::shipped(), declared, None);
    (items.into_iter().map(|(_, name)| name).collect(), said)
}

fn by(key: &str, direction: &str) -> Order {
    Order::asked(key, Some(direction)).expect("a direction")
}

/// **A key declared to hold a number orders as one, and the same key undeclared
/// orders as text.** Two comes before ten with the declaration; ten comes before
/// two without it, and the undeclared case says so, once.
#[test]
fn a_declared_number_orders_as_a_number_and_an_undeclared_one_as_text() {
    let items = [("ten", Some("10")), ("two", Some("2")), ("five", Some("5"))];
    let up = by("size", "ascending");
    let (declared_order, note) = ordered(&up, &items, &[declaring("size", ValueType::Number)]);
    assert_eq!(declared_order, ["two", "five", "ten"]);
    assert!(!note.read_as_text_though_it_looks_otherwise);
    let (text_order, note) = ordered(&up, &items, &[]);
    assert_eq!(text_order, ["ten", "two", "five"]);
    assert!(
        note.read_as_text_though_it_looks_otherwise,
        "numbers read as text are the case the answer owes one line about"
    );
    let down = by("size", "descending");
    assert_eq!(
        ordered(&down, &items, &[declaring("size", ValueType::Number)]).0,
        ["ten", "five", "two"]
    );
}

/// **An undeclared key holding only words orders as text with no note**, and so
/// does a key the author declared text although its values look like numbers.
#[test]
fn text_that_looks_like_nothing_else_carries_no_note() {
    let words = [("b", Some("pear")), ("a", Some("apple"))];
    let up = by("fruit", "ascending");
    let (order, note) = ordered(&up, &words, &[]);
    assert_eq!(order, ["a", "b"]);
    assert!(!note.read_as_text_though_it_looks_otherwise);
    let numbers = [("ten", Some("10")), ("two", Some("2"))];
    let (order, note) = ordered(
        &by("size", "ascending"),
        &numbers,
        &[declaring("size", ValueType::Text)],
    );
    assert_eq!(order, ["ten", "two"]);
    assert!(
        !note.read_as_text_though_it_looks_otherwise,
        "a declaration that says text is the author's word"
    );
    // A date-looking value is the other case that earns the note.
    let dates = [
        ("later", Some("2026-10-02")),
        ("sooner", Some("2026-09-30")),
    ];
    let (_, note) = ordered(&by("due", "ascending"), &dates, &[]);
    assert!(note.read_as_text_though_it_looks_otherwise);
}

/// **A declared date orders as a date.**
#[test]
fn a_declared_date_orders_as_a_date() {
    let items = [
        ("later", Some("2026-10-02")),
        ("earlier", Some("2026-09-30")),
    ];
    let up = by("due", "ascending");
    assert_eq!(
        ordered(&up, &items, &[declaring("due", ValueType::Date)]).0,
        ["earlier", "later"]
    );
}

/// **Things that do not hold the key come last in either direction.** So do
/// things whose value is not what the key was declared to hold. The ones that
/// hold it are the positive each direction rests on.
#[test]
fn things_without_the_key_come_last_in_either_direction() {
    let items = [
        ("none", None),
        ("two", Some("2")),
        ("mess", Some("plenty")),
        ("ten", Some("10")),
    ];
    let declared = [declaring("size", ValueType::Number)];
    assert_eq!(
        ordered(&by("size", "ascending"), &items, &declared).0,
        ["two", "ten", "none", "mess"]
    );
    assert_eq!(
        ordered(&by("size", "descending"), &items, &declared).0,
        ["ten", "two", "none", "mess"]
    );
}

/// **Ties keep the order the items came in, in both directions.**
#[test]
fn ties_keep_the_order_they_came_in() {
    let items = [("a", Some("1")), ("b", Some("1")), ("c", Some("0"))];
    let declared = [declaring("size", ValueType::Number)];
    assert_eq!(
        ordered(&by("size", "ascending"), &items, &declared).0,
        ["c", "a", "b"]
    );
    assert_eq!(
        ordered(&by("size", "descending"), &items, &declared).0,
        ["a", "b", "c"]
    );
}

/// **A key two types declare differently orders as text.** No one reading is the
/// declared one, and the numbers read as text earn the note.
#[test]
fn a_key_declared_two_ways_orders_as_text() {
    let items = [("ten", Some("10")), ("two", Some("2"))];
    let declared = [
        declaring("size", ValueType::Number),
        declaring("size", ValueType::Date),
    ];
    let (order, note) = ordered(&by("size", "ascending"), &items, &declared);
    assert_eq!(order, ["ten", "two"]);
    assert!(note.read_as_text_though_it_looks_otherwise);
}

/// **A kind named by the selection governs how its key is read.** The same key
/// is a number under the kind that declares it, and text under another kind: a
/// declaration named like a kind belongs to it. A type under any other name is
/// vocabulary and reads the key as declared for every kind.
#[test]
fn the_kind_a_selection_names_decides_how_a_key_is_ordered() {
    let items = [("ten", Some("10")), ("two", Some("2"))];
    let under = |declared: &[DeclaredType], kind: Option<&str>| {
        let items = items.iter();
        let mut rows: Vec<(Option<String>, &str)> = items
            .map(|(name, held)| (held.map(str::to_string), *name))
            .collect();
        by("size", "ascending").sort(&mut rows, &KindSet::shipped(), declared, kind);
        rows.into_iter().map(|(_, name)| name).collect::<Vec<_>>()
    };
    let work = [DeclaredType::new(
        "work",
        vec![Field::new("size", ValueType::Number)],
    )];
    assert_eq!(under(&work, Some("work")), ["two", "ten"]);
    assert_eq!(under(&work, Some("thing")), ["ten", "two"]);
    let vocabulary = [declaring("size", ValueType::Number)];
    assert_eq!(under(&vocabulary, Some("thing")), ["two", "ten"]);
}

/// **A value is read once, for every question that orders.** A comparison reads
/// the infinities and an ordering of things does not place them; negative zero is
/// zero; a value that is no value of the type reads as nothing.
#[test]
fn a_value_reads_as_one_place_in_the_order() {
    let read = |holds, text| Orderable::read(holds, text);
    assert_eq!(read(ValueType::Number, " 3 "), Some(Orderable::Number(3.0)));
    assert_eq!(read(ValueType::Number, "-0"), read(ValueType::Number, "0"));
    assert_eq!(read(ValueType::Number, "NaN"), None);
    assert_eq!(read(ValueType::Number, "soon"), None);
    assert_eq!(
        read(ValueType::Date, "2026-02-01"),
        Some(Orderable::Date(jiff::civil::date(2026, 2, 1)))
    );
    assert_eq!(read(ValueType::Date, "2026-2-1"), None);
    assert_eq!(
        read(ValueType::Text, "2026-02-01"),
        Some(Orderable::Text("2026-02-01".into()))
    );

    assert!(
        read(ValueType::Number, "inf").is_some(),
        "a bound can be read"
    );
    assert_eq!(
        Orderable::read_to_order(ValueType::Number, "inf"),
        None,
        "a number with no end has no place in an ordering of things"
    );
    assert!(Orderable::read_to_order(ValueType::Number, "1e3").is_some());
}

/// **A test is licensed by the declaration of the thing's own kind.** A `contains` needs
/// a list and an ordering a date or a number; an equality and a `!=` need nothing.
#[test]
fn a_test_is_licensed_by_the_declaration_of_the_kind() {
    let declared = vec![
        DeclaredType::new(
            "ticket",
            vec![
                Field::new("due", ValueType::Date),
                Field::listing("tags", ValueType::Text),
            ],
        ),
        // A kind that declares the key as something else.
        DeclaredType::new("person", vec![Field::new("due", ValueType::Number)]),
    ];
    for (text, kind, licensed) in [
        ("tags contains kitchen", "thing", true),
        ("due <= 2026-02-01", "place", true),
        // A person's own declaration says its due is a number.
        ("due <= 2026-02-01", "person", false),
        // A type under no kind's name licenses a key the kind does not declare.
        ("tags contains kitchen", "person", true),
        ("status != done", "person", true),
        ("status = now", "person", true),
    ] {
        let read =
            expression::testing::parse(text, jiff::civil::date(2026, 2, 1)).expect("it reads");
        let judged = read.validate(&KindSet::shipped(), &declared, Some(kind));
        assert_eq!(judged.is_ok(), licensed, "{text} on a {kind}");
    }
}
