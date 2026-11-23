//! **A field that names a view the software ships is filed and served by the
//! view's handle.** The real binary serves the journaled store, so a write goes
//! through the claims State. A shipped view has no row and no badge; the State
//! files it by its handle, as it files a claim's home and an edge to it. The
//! first case captures a reference-typed field naming a shipped view, recalls
//! the thing and follows the field to the view. The second restarts the binary
//! over the log and recalls the thing again.

use std::process::Stdio;

use jojobot_adapters::testing::{Scratch, free_port, wait_for_serving_line};
use jojobot_exercise::surface::Surface;
use serde_json::{Value, json};

struct Served {
    child: tokio::process::Child,
    surface: Surface,
    sid: String,
}

async fn serve(scratch: &Scratch, store_port: u16) -> Served {
    let http_port = free_port();
    let binary = jojobot_exercise::room::server_binary().expect("the built jojobot binary");
    let mut child = tokio::process::Command::new(binary)
        .env("STATE_DIRECTORY", &scratch.0)
        .env("JOJOBOT_STORE_PORT", store_port.to_string())
        .env("JOJOBOT_BIND", format!("127.0.0.1:{http_port}"))
        .env("JOJOBOT_ALLOW_NO_AUTH", "1")
        .env_remove("JOJOBOT_ISSUER")
        .env("RUST_LOG", "info")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("the binary runs");
    let _serving = wait_for_serving_line(
        &mut child,
        jojobot_exercise::room::READY_TIMEOUT,
        "serving http://",
    )
    .await
    .unwrap_or_else(|failure| panic!("the binary {failure}"));
    let surface = Surface::connect(&format!("http://127.0.0.1:{http_port}/mcp"))
        .await
        .expect("connecting to the binary");
    let started = surface
        .must(
            "start_here",
            json!({"bot": "assistant", "brief": true, "resume": "new"}),
        )
        .await
        .expect("the shipped assistant boots");
    let sid = started["session"]["sid"]
        .as_str()
        .unwrap_or_else(|| panic!("the boot hands back a session: {started}"))
        .to_string();
    Served {
        child,
        surface,
        sid,
    }
}

impl Served {
    async fn recalled(&self) -> Value {
        self.surface
            .must(
                "recall",
                json!({"subject": "person:homer", "sid": self.sid}),
            )
            .await
            .expect("the person is recalled")
    }

    /// The thing with the field followed to what it names, read from the State.
    async fn followed(&self) -> Value {
        self.surface
            .must(
                "recall",
                json!({"subject": "person:homer", "follow": {"relation": "looks_at"},
                       "sid": self.sid}),
            )
            .await
            .expect("the person is recalled with its field followed")
    }

    async fn stop(mut self) {
        self.surface.finish().await;
        self.child.start_kill().expect("the binary stops");
        self.child.wait().await.expect("the binary is reaped");
    }
}

/// The person, the type that makes `looks_at` a reference, and the capture that
/// names a shipped view.
async fn name_a_shipped_view(served: &Served) {
    let sid = &served.sid;
    served
        .surface
        .must(
            "add_entity",
            json!({"kind": "person", "handle": "homer", "name": "Homer",
                   "source": "user-named", "sid": sid}),
        )
        .await
        .expect("the person is added");
    served
        .surface
        .must(
            "declare_type",
            json!({"name": "viewer", "fields": [{"key": "looks_at", "holds": "reference"}],
                   "sid": sid}),
        )
        .await
        .expect("the type is declared");
    served
        .surface
        .must(
            "capture",
            json!({"subject": "person:homer", "content": "looks at the colleagues view",
                   "provenance": "testimony", "sets": {"looks_at": "view:colleagues"},
                   "sid": sid}),
        )
        .await
        .expect("the link to a shipped view is captured");
}

#[tokio::test]
async fn a_link_to_a_shipped_view_is_filed_and_served_by_its_handle() {
    let scratch = Scratch::new("binary-link-to-a-shipped-view");
    let served = serve(&scratch, free_port()).await;
    name_a_shipped_view(&served).await;

    let recalled = served.recalled().await;
    let followed = served.followed().await;
    served.stop().await;

    assert_eq!(
        recalled["objects"][0]["fields"]["looks_at"], "view:colleagues",
        "the served value: {recalled}"
    );
    let reached = followed["objects"][0]["connected"]
        .as_array()
        .is_some_and(|connected| {
            connected
                .iter()
                .any(|thing| thing["id"] == "view:colleagues")
        });
    assert!(
        reached,
        "the field reaches the view by its handle: {followed}"
    );
}

/// **A link to a shipped view is served as the view's handle after a restart**,
/// the State rebuilt from the log the first run left.
#[tokio::test]
async fn a_link_to_a_shipped_view_is_served_by_its_handle_after_a_restart() {
    let scratch = Scratch::new("binary-link-to-a-shipped-view-restart");
    let store_port = free_port();
    let first = serve(&scratch, store_port).await;
    name_a_shipped_view(&first).await;
    first.stop().await;

    let second = serve(&scratch, store_port).await;
    let recalled = second.recalled().await;
    second.stop().await;
    assert_eq!(
        recalled["objects"][0]["fields"]["looks_at"], "view:colleagues",
        "the served value after the restart: {recalled}"
    );
}
