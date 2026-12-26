//! The bounds of what is offered as related: how many of the subject's rare
//! words are asked for, how many things are offered, and which links already
//! join a thing to the subject.

use super::*;

const FAIR: &str = "event:wagstaff-fair";

/// One thing with one claim, under `doc`.
fn holding(doc: &str, id: &str, words: &str) -> DocScan {
    scan(
        doc,
        entity(id, "Alpha"),
        "",
        vec![fact(id, "f1", words, date(2026, 6, 1))],
    )
}

fn offered(scans: Vec<DocScan>) -> Vec<String> {
    let index = index_of(scans);
    index
        .related(&EntityId(FAIR.into()))
        .expect("related answers")
        .into_iter()
        .map(|hit| hit.id.to_string())
        .collect()
}

async fn booted() -> crate::testing::log_harness::LogHarness {
    crate::testing::log_harness::LogHarness::boot(
        &jojobot_domain::memory::owned::Provisions::default(),
        &jojobot_domain::memory::kinds::shipped_declarations(),
    )
    .await
}

/// The subject holds `rarest` words that one other thing also holds, and one
/// word that two others hold. The other things holding the rarest words refer
/// to the subject, so they are joined already and are not offered.
fn ask_with(rarest: usize) -> Vec<String> {
    const WORDS: [&str; 8] = [
        "axolotl",
        "bassoon",
        "crumpet",
        "dirigible",
        "escalope",
        "fjord",
        "gazebo",
        "haddock",
    ];
    let words = &WORDS[..rarest];
    let said = format!("{} zeppelin", words.join(" "));
    let mut scans = vec![scan(
        "fair",
        entity(FAIR, "Wagstaff Fair"),
        "",
        vec![fact(FAIR, "f1", &said, date(2026, 4, 1))],
    )];
    let mut joined = fact("person:alpha", "f1", &words.join(" "), date(2026, 6, 1));
    joined.refs = vec![EntityId(FAIR.into())];
    scans.push(scan(
        "joined",
        entity("person:alpha", "Alpha"),
        "",
        vec![joined],
    ));
    scans.push(holding("beta", "person:beta", "zeppelin"));
    scans.push(holding("gamma", "person:gamma", "zeppelin"));
    offered(scans)
}

/// **The subject's eight rarest words are asked for.** A ninth word, less rare
/// than the other eight, finds nothing. With one rarer word fewer it is asked
/// for and both things that hold it are offered.
#[tokio::test]
async fn a_ninth_rare_word_is_not_asked_for() {
    let _booted = booted().await;

    assert_eq!(ask_with(8), Vec::<String>::new());
    let mut with_seven = ask_with(7);
    with_seven.sort();
    assert_eq!(with_seven, ["person:beta", "person:gamma"]);
}

/// **Three things are offered, each once.** Four things share rare words with
/// the subject, and one of them shares two words in two claims.
#[tokio::test]
async fn three_different_things_are_offered() {
    let _booted = booted().await;
    let said = "axolotl bassoon crumpet dirigible";
    let mut scans = vec![scan(
        "fair",
        entity(FAIR, "Wagstaff Fair"),
        "",
        vec![fact(FAIR, "f1", said, date(2026, 4, 1))],
    )];
    scans.push(scan(
        "doc-alpha",
        entity("person:alpha", "Alpha"),
        "",
        vec![
            fact("person:alpha", "f1", "axolotl", date(2026, 6, 1)),
            fact("person:alpha", "f2", "bassoon", date(2026, 6, 1)),
        ],
    ));
    for (doc, id, word) in [
        ("doc-beta", "person:beta", "crumpet"),
        ("doc-gamma", "person:gamma", "dirigible"),
        ("doc-delta", "person:delta", "axolotl"),
    ] {
        scans.push(holding(doc, id, word));
    }

    let offered = offered(scans);
    let distinct: std::collections::BTreeSet<_> = offered.iter().collect();
    assert_eq!((offered.len(), distinct.len()), (3, 3), "{offered:?}");
}

/// **A link the subject's own claim draws already joins the two**: an edge, a
/// handle mentioned in its words. The same pair with no link is offered.
#[tokio::test]
async fn a_thing_the_subject_links_is_not_offered() {
    let _booted = booted().await;
    let mut wrong = Vec::new();
    for (how, expected) in [("unlinked", 1), ("edge", 0), ("mention", 0)] {
        let other = EntityId("person:alpha".into());
        let mut own = fact(FAIR, "f1", "certificate", date(2026, 4, 1));
        match how {
            "edge" => own.edge = Some(Edge::new(EdgeShape::About, other.clone())),
            "mention" => own.content = "certificate for @person:alpha".into(),
            _ => {}
        }
        let offered = offered(vec![
            scan("fair", entity(FAIR, "Wagstaff Fair"), "", vec![own]),
            holding("doc-alpha", "person:alpha", "certificate"),
        ]);
        if offered.len() != expected {
            wrong.push(format!("{how}: {offered:?}"));
        }
    }
    assert!(wrong.is_empty(), "rows that went wrong: {wrong:?}");
}
