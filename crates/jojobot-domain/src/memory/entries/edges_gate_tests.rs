//! **The testimony gate has no exemption for a section's edges** (rule 606). Any
//! route that reaches a testimony section with `edges` in what it writes, however
//! the verbs above refuse it, is a rewrite like any other key: only the session
//! that wrote the words rewrites them.

use crate::memory::{
    EntityId, Fact, FactId, FactPatch, FactStatus, MemoryError, Provenance, Standing,
    settle_rewrite,
};

/// A testimony section of a document, written by session `a`: the claim the gate reads.
fn a_testimony_section() -> Fact {
    a_testimony_section_with(";;\\n\\n;")
}

/// A testimony section whose edges are `edges`.
fn a_testimony_section_with(edges: &str) -> Fact {
    let document = EntityId("document:homer".into());
    Fact {
        app_stamp: None,
        written_by_another: false,
        sets: ["edges".to_string()].into_iter().collect(),
        reaching: Default::default(),
        field_links: Default::default(),
        id: FactId("f1".into()),
        home: document.clone(),
        subject: document,
        content: "## Opening".into(),
        details: None,
        provenance: Provenance::Testimony,
        standing: Standing::Settled,
        status: FactStatus::Active,
        recorded_at: jiff::civil::date(2026, 10, 21),
        happened_at: None,
        happened_through: None,
        edge: None,
        fields: [("edges".to_string(), edges.to_string())].into(),
        refs: Vec::new(),
        derived_from: None,
        stands_for: Vec::new(),
        inserted_at: None,
        stale_after: None,
        receipt: None,
    }
}

/// **Another session's `edges` on a testimony section is a rewrite, and refused;
/// the section's own session may.** The pair is the same patch from session `a`,
/// which wrote the section, and a patch from `b` that changes nothing in it.
#[test]
fn another_sessions_edges_on_a_testimony_section_are_a_rewrite() {
    let section = a_testimony_section();
    let patch_from = |session: &str| FactPatch {
        fields: [("edges".to_string(), ";;\\n\\n\\u{49};".to_string())].into(),
        session: Some(session.into()),
        ..FactPatch::default()
    };
    let refused = settle_rewrite(
        &section.address(),
        &section,
        patch_from("b"),
        Some("a"),
        &[],
    );
    assert!(
        matches!(refused, Err(MemoryError::TestimonyRewritten { .. })),
        "{refused:?}"
    );
    settle_rewrite(
        &section.address(),
        &section,
        patch_from("a"),
        Some("a"),
        &[],
    )
    .expect("the section's own session rewrites it");
}

/// **The seam between two sections is the engine's to set, and nothing else in
/// the edges is.** Another session's patch that changes only a lead of whitespace
/// moves no word and passes the gate; a lead that holds a character, and a change
/// to the tail, are rewrites like any other key. The first is what a put or a move
/// writes to join a heading to the section before it.
#[test]
fn another_sessions_blank_lead_on_a_testimony_section_is_a_seam_and_passes() {
    let section = a_testimony_section();
    let settled = |edges: &str| {
        settle_rewrite(
            &section.address(),
            &section,
            FactPatch {
                fields: [("edges".to_string(), edges.to_string())].into(),
                session: Some("b".into()),
                ..FactPatch::default()
            },
            Some("a"),
            &[],
        )
    };
    settled("\\n\\n;;\\n\\n;").expect("a lead of line feeds is the seam");
    for rewrite in [
        "\\u{49};;\\n\\n;",
        ";;\\n\\n;\\n",
        "\\s;;\\n\\n;",
        "\\t;;\\n\\n;",
        "\\n;\\r;\\n\\n;",
        ";;\\n;",
    ] {
        assert!(
            matches!(
                settled(rewrite),
                Err(MemoryError::TestimonyRewritten { .. })
            ),
            "{rewrite}: a lead with a character and a changed tail are rewrites"
        );
    }
}

/// **A held lead that holds a character is not a seam to set.** The section
/// already has a letter in its lead, and another session's patch that replaces the
/// lead with line feeds takes that letter away: a rewrite, though the sent lead is
/// blank. The pair is the same patch on a section whose held lead is blank, which
/// passes.
#[test]
fn another_sessions_patch_over_a_lead_that_holds_a_character_is_a_rewrite() {
    let patched = |held: &'static str| {
        let section = a_testimony_section_with(held);
        settle_rewrite(
            &section.address(),
            &section,
            FactPatch {
                fields: [("edges".to_string(), "\\n\\n;;\\n\\n;".to_string())].into(),
                session: Some("b".into()),
                ..FactPatch::default()
            },
            Some("a"),
            &[],
        )
    };
    patched(";;\\n\\n;").expect("a held lead of nothing is the seam");
    assert!(
        matches!(
            patched("\\u{49};;\\n\\n;"),
            Err(MemoryError::TestimonyRewritten { .. })
        ),
        "a held lead with a letter in it is rewritten by a blank one"
    );
}
