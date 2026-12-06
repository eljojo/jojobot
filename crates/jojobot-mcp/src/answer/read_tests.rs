//! A read composes under the ceiling less the status bar's room.

use super::compose::{Answer, Kind, Layer, Page, PageItem, Tier};
use super::{STATUS_BAR_ROOM, compose_read, served_len};
use jojobot_domain::text::ANSWER_CEILING;
use serde_json::{Value, json};

fn page_of(count: usize) -> Layer {
    let items = (0..count)
        .map(|n| PageItem::new(json!({"n": n, "text": "k".repeat(300)})))
        .collect();
    Layer::items(
        "entities",
        Kind::Core,
        Tier::High,
        "list_entities",
        Page {
            items,
            what: "entities",
            offset: 0,
            limit: usize::MAX,
            total: count,
            not_shown: "not_shown",
            by_id: None,
        },
    )
}

#[test]
fn a_read_leaves_the_status_bar_its_room_under_the_ceiling() {
    let answer = Answer::new(json!({"count": 0}), vec![page_of(400)]);
    let served = compose_read(&answer).served;
    let size = served_len(&served);
    assert!(
        size + STATUS_BAR_ROOM <= ANSWER_CEILING,
        "a read served {size} characters, which leaves the bar no room"
    );
    assert!(
        served["entities"]
            .as_array()
            .is_some_and(|kept| !kept.is_empty()),
        "the page served nothing: {served}"
    );
    assert!(
        matches!(served.get("not_shown"), Some(Value::Object(_))),
        "a cut page names the rest: {served}"
    );
}
