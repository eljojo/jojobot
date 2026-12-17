//! Session search scope and ranking.

use super::*;

/// **A bot finds its own run, does not find another bot's, and the second
/// is distinguishable from an index that holds nothing.**
///
/// All three in one read, because an owner filter and an empty index look
/// identical to a caller: a bot searching its own history and getting
/// nothing reads it as "there is no such thing" rather than "that is not
/// yours". A case that only asserts the absence passes on a build that
/// indexes no session at all, which is the failure this one is written
/// against.
#[test]
fn a_bot_finds_its_own_run_and_not_another_bots() {
    let index = index_of(vec![]);
    index
        .runs(&[
            run(
                "s-gamma",
                "bot:gamma",
                "the kiln slice",
                "the damper is hand-cut",
            ),
            run(
                "s-otto",
                "bot:otto",
                "the kiln slice",
                "the damper is hand-cut",
            ),
        ])
        .expect("sessions ingested");

    let asking = |bot: &str| SearchQuery {
        text: Some("damper".into()),
        asked_by: Some(EntityId(bot.into())),
        ..SearchQuery::default()
    };

    let mine = index.search(&asking("bot:gamma")).expect("search ok");
    let owners: Vec<String> = mine
        .iter()
        .filter_map(|h| match h {
            Hit::Session { bot, .. } => Some(bot.to_string()),
            _ => None,
        })
        .collect();

    // The positive, first and in the same read: gamma's own beat comes back.
    assert!(
        owners.contains(&"bot:gamma".to_string()),
        "a bot must find its own run: {mine:?}"
    );
    // And the negative it makes meaningful: otto's does not, in the same
    // answer that just proved the index is not empty.
    assert!(
        !owners.contains(&"bot:otto".to_string()),
        "another bot's run is not this bot's to read: {mine:?}"
    );

    // …and the mirror image, so the filter is scoping rather than hiding
    // one fixture: otto asking finds otto's and not gamma's.
    let theirs = index.search(&asking("bot:otto")).expect("search ok");
    let theirs: Vec<String> = theirs
        .iter()
        .filter_map(|h| match h {
            Hit::Session { bot, .. } => Some(bot.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(
        theirs,
        vec!["bot:otto".to_string()],
        "the same query asked by the other bot returns that bot's run and only it"
    );
}

/// **A session is reachable, and it loses to anything else that matched.**
///
/// Both halves, because each alone is satisfiable by the wrong build. A
/// rank so low the hit never surfaces satisfies "lower priority" and
/// defeats the ruling; a session that outranks a fact buries what a search
/// is usually for. So: a query only the session matches returns it, and a
/// query both match puts the other one first.
#[test]
fn a_session_is_reachable_and_ranks_below_what_it_shares_an_answer_with() {
    let index = index_of(vec![scan(
        "doc-1",
        entity("person:alpha", "Alpha"),
        "the kiln was relined last spring",
        vec![],
    )]);
    index
        .runs(&[run(
            "s-gamma",
            "bot:gamma",
            "the kiln slice",
            // Deliberately a far stronger match on the shared term than the
            // entity is: without the demotion this session outranks it, so
            // the ordering below is the demotion's doing and not the
            // scorer's.
            // Deliberately a far stronger match on the shared term than the
            // prose is, and on a term that pins nothing: without the
            // demotion this session outranks it, so the ordering below is
            // the demotion's doing rather than the scorer's or the pin's.
            "kiln kiln kiln kiln the damper is hand-cut",
        )])
        .expect("sessions ingested");

    let asking = |text: &str| SearchQuery {
        text: Some(text.into()),
        asked_by: Some(EntityId("bot:gamma".into())),
        ..SearchQuery::default()
    };

    // Reachable: nothing else in the corpus says "damper".
    let alone = index.search(&asking("damper")).expect("search ok");
    assert!(
        alone.iter().any(|h| matches!(h, Hit::Session { .. })),
        "a session must be findable when it is what you are looking for: {alone:?}"
    );

    // …and demoted: both match "Alpha", and the entity comes first.
    let shared = index.search(&asking("kiln")).expect("search ok");
    let first_session = shared
        .iter()
        .position(|h| matches!(h, Hit::Session { .. }))
        .expect("the session matched this query too, or the ordering below proves nothing");
    let first_other = shared
        .iter()
        .position(|h| !matches!(h, Hit::Session { .. }))
        .expect("something other than a session matched, or there is nothing to rank against");
    assert!(
        first_other < first_session,
        "a session is context, not an answer, and ranks below what it shares a list with: \
             {shared:?}"
    );
}

/// **A caller with no identity gets no session hit at all** — and the same
/// index answers one that does, so this is the scoping and not an empty
/// index.
#[test]
fn a_caller_with_no_identity_gets_no_session_hit() {
    let index = index_of(vec![]);
    index
        .runs(&[run(
            "s-gamma",
            "bot:gamma",
            "the kiln slice",
            "the damper is hand-cut",
        )])
        .expect("sessions ingested");

    let anonymous = index
        .search(&SearchQuery {
            text: Some("damper".into()),
            ..SearchQuery::default()
        })
        .expect("search ok");
    assert!(
        !anonymous.iter().any(|h| matches!(h, Hit::Session { .. })),
        "a caller with no identity is not everybody: {anonymous:?}"
    );

    let identified = index
        .search(&SearchQuery {
            text: Some("damper".into()),
            asked_by: Some(EntityId("bot:gamma".into())),
            ..SearchQuery::default()
        })
        .expect("search ok");
    assert!(
        identified.iter().any(|h| matches!(h, Hit::Session { .. })),
        "…and the same index does answer a caller that says who it is: {identified:?}"
    );
}

/// **A count cuts a snippet for the hits shown, not for every match.** Five hundred beats of
/// one run match and a page holds ten: the total is the five hundred, and ten snippets are cut.
#[test]
fn a_search_cuts_a_snippet_only_for_the_hits_it_shows() {
    let index = index_of(vec![]);
    let beats: Vec<(String, String)> = (0..500)
        .map(|at| (format!("e{at}"), format!("damper beat {at}")))
        .collect();
    let beats: Vec<_> = beats
        .iter()
        .map(|(id, t)| (id.as_str(), t.as_str()))
        .collect();
    index
        .runs(&[run_of("s-gamma", "bot:gamma", &beats)])
        .expect("sessions ingested");
    passages::CUT.with(|cut| cut.set(0));
    let page = index
        .search_page(&SearchQuery {
            text: Some("damper".into()),
            asked_by: Some(EntityId("bot:gamma".into())),
            limit: 10,
            ..SearchQuery::default()
        })
        .expect("search ok");
    assert_eq!(page.total, 500);
    assert_eq!(page.hits.len(), 10);
    assert_eq!(passages::CUT.with(|cut| cut.get()), 10);
}
