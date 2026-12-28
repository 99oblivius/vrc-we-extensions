//! Stays connected to a program on this computer and passes on what it says:
//! `on @BRIDGE.said as text { … }`.

use vrc_we_sdk::prelude::*;

vrc_we_sdk::export!(Tasks<Bridge>);

const PORT: u16 = 12345;

#[derive(Default)]
struct Bridge;

impl App for Bridge {
    fn manifest() -> Manifest {
        Manifest {
            name: "bridge".into(),
            author: "you".into(),
            version: "1.0.0".into(),
            namespace: Some(
                Namespace::new("BRIDGE")
                    .signal(Signal::new("said", "Message received").payload(Shape::text(500))),
            ),
            network: vec![NetGrant::loopback(PORT)],
            ..Manifest::default()
        }
    }

    async fn start(cx: Cx<Self>) {
        loop {
            // It ends when the connection does. Then try again.
            if let Err(error) = listen(&cx).await {
                cx.log(error);
            }
            cx.sleep(Duration::from_secs(5)).await;
        }
    }
}

async fn listen(cx: &Cx<Bridge>) -> Result<(), Error> {
    let conn = cx
        .open(Endpoint::ws(format!("ws://127.0.0.1:{PORT}")))
        .await?;
    conn.send("hello");
    loop {
        cx.signal("said", conn.recv().await?.into_text());
    }
}
