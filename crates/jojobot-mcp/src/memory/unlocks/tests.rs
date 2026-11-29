use crate::harness::handler;
use crate::memory::capture::CaptureArgs;
use crate::memory::testing::*;

#[tokio::test]
async fn a_write_receipt_offers_no_unlocks() {
    let jojobot = handler();
    ensure(&jojobot, "thing:kettle").await;
    capture_ok(
        &jojobot,
        capture_args("thing:kettle", "keeps the water hot"),
    )
    .await;
    use crate::memory::add_entity::AddEntityArgs;
    use rmcp::handler::server::wrapper::Parameters;
    jojobot
        .add_entity(Parameters(AddEntityArgs {
            parent: Some("thing:kettle".into()),
            ..add_args("rhythm", "rhythm:descale", "Descale")
        }))
        .await
        .unwrap();
    let receipt = capture_ok(
        &jojobot,
        CaptureArgs {
            sets: Some(
                [
                    ("cadence_days".into(), "7".into()),
                    ("advances_from".into(), "check_in_date".into()),
                ]
                .into(),
            ),
            ..capture_args("rhythm:descale", "runs weekly")
        },
    )
    .await;
    assert!(receipt.get("unlocks").is_none(), "{receipt}");
}
