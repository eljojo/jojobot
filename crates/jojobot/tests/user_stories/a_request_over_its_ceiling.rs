//! **jojobot's own bookkeeping stops nobody's write**: the number of a bot request comes with the
//! write that changes it, whatever ceiling the request holds.

use serde_json::json;

use super::dsl::Story;

/// A manager takes a spec back on a request that holds more claims than its ceiling.
#[tokio::test]
async fn a_spec_is_archived_on_a_request_over_its_record_ceiling() {
    let (story, marge) = Story::begin_with_session("bot:marge").await;
    let assistant = story.as_bot("bot:assistant").await;
    let homer = json!({"kind": "bot", "handle": "homer", "name": "Homer",
        "source": "user-named", "sets": {"reports_to": "bot:marge"}});
    marge.call("add_entity", homer).await;
    marge.add("bot-request:alpha", "Homer runs").await;
    let target = json!({"subject": "bot-request:alpha", "content": "for him",
        "sets": {"target_bot": "bot:homer"}});
    marge.call("capture", target).await;
    let spec = json!({"subject": "bot-request:alpha", "content": "run him",
        "sets": {"desired": "running"}});
    let spec = marge.call("capture", spec).await.json();
    let spec = spec["address"].as_str().expect("an address").to_string();
    let ceiling = json!({"subject": "bot-request:alpha", "content": "it stays small",
        "sets": {"record_capacity": "1"}});
    assistant.call("capture", ceiling).await;

    marge.supersede(&spec).await;
    let held = json!({"subject": "bot-request:alpha", "facts": true, "reship": true});
    let held = marge.call("recall", held).await.json();
    let request = &held["objects"][0];
    assert_eq!(request["fields"]["generation"], "3", "{held}");
    assert!(request["fields"]["desired"].is_null(), "{held}");
}
