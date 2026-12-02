use crate::support;

use jojobot_domain::actor::Actor;
use jojobot_domain::memory::search::Hit;
use jojobot_query_api::SearchQuestion;
use support::ui_board::seeded_log_board;

async fn searched(words: &str) -> jojobot_query_api::Searched {
    let board = seeded_log_board().await;
    jojobot_mcp::memory::view_run::handle(
        board.reads(),
        board.stack.harness.sessions.clone(),
        board.stack.search.clone(),
    )
    .search(
        &Actor::Operator,
        SearchQuestion {
            words: words.to_string(),
        },
    )
    .await
    .expect("the search is answered")
}

#[tokio::test]
async fn the_handle_answers_a_search_with_the_hit_and_the_loose_matching_note_on_a_thin_answer() {
    let answer = searched("Otto").await;
    assert!(
        answer.hits.iter().any(|hit| matches!(
            hit,
            Hit::Entity { entity, .. }
                if entity.id.as_str() == "bot:otto" && entity.name == "Otto"
        )),
        "the entity named in the words is a hit, under the name the board wrote"
    );
    assert!(
        answer.matching_note.is_some(),
        "a thin answer says the words match loosely"
    );
    assert!(
        answer.index_note.is_none(),
        "a loaded index has no coverage note"
    );
}

/// **A thing seeded through the writes of the log is found by search**: the roster is
/// written after the index opens, so only the follower can have told the index of it.
#[tokio::test]
async fn the_handle_finds_a_thing_the_board_wrote_through_the_log() {
    let answer = searched("Shelbyville").await;
    assert!(
        answer.hits.iter().any(|hit| matches!(
            hit,
            Hit::Entity { entity, .. } if entity.id.as_str() == "place:shelbyville"
        )),
        "the seeded place is a hit: {:?}",
        answer.hits
    );
}
