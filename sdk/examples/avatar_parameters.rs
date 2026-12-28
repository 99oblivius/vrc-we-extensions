//! Reads one avatar parameter and sets another: the ears go down while the
//! avatar sits.

use vrc_we_sdk::prelude::*;

vrc_we_sdk::export!(Tasks<Ears>);

#[derive(Default)]
struct Ears;

impl App for Ears {
    fn manifest() -> Manifest {
        Manifest {
            name: "ears".into(),
            author: "you".into(),
            version: "1.0.0".into(),
            osc_read: vec!["/avatar/parameters/Seated".into()],
            osc_write: vec!["/avatar/parameters/EarsDown".into()],
            ..Manifest::default()
        }
    }

    async fn start(_: Cx<Self>) {}

    fn event(&mut self, cx: &Cx<Self>, event: Event) {
        if let Event::Osc(message) = event {
            if message.parameter() == Some("Seated") {
                let seated = message.args.first().and_then(OscArg::as_bool);
                cx.parameter("EarsDown", seated.unwrap_or_default());
            }
        }
    }
}
