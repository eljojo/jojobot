//! The wrap's account of the roles it released, kept apart from the other cases of
//! the verb so the file holds its size.

use super::*;

/// **The same wrap over a healthy store says the role was released**, and a
/// run that held no role says nothing about roles.
#[tokio::test]
async fn a_wrap_says_it_released_its_role_and_a_run_with_none_says_nothing() {
    let jojobot = handler();
    make_bot(&jojobot, "gamma").await;
    let sid = claiming(&jojobot, "gamma", "dev-dispatch").await;

    let answer = wrapped(&jojobot, sid).await;
    let roles = answer["roles"]
        .as_array()
        .unwrap_or_else(|| panic!("{answer}"));
    assert_eq!(roles.len(), 1, "{answer}");
    assert_eq!(roles[0]["role"], "dev-dispatch", "{answer}");
    assert_eq!(roles[0]["released"], true, "{answer}");

    let none = wrapped(&jojobot, booted(&jojobot, "gamma").await).await;
    assert_eq!(none["session"]["state"], "wrapped", "{none}");
    assert!(none.get("roles").is_none(), "{none}");
}
