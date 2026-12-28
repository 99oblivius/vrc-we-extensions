//! Lets the user pick a Philips Hue bridge on their network, and logs its
//! name. The client finds the devices and shows the window to pick from.

use vrc_we_sdk::prelude::*;

vrc_we_sdk::export!(Tasks<Hue>);

const SERVICE: &str = "_hue._tcp";

#[derive(Default)]
struct Hue;

impl App for Hue {
    fn manifest() -> Manifest {
        Manifest {
            name: "hue".into(),
            author: "you".into(),
            version: "1.0.0".into(),
            pages: vec![Page::new("main", "Hue")],
            // A device on a home network can't have a certificate that a browser
            // trusts, so accept its own.
            network: vec![NetGrant::connect(NetTo::Device(SERVICE.into()), 443).self_signed()],
            ..Manifest::default()
        }
    }

    async fn start(cx: Cx<Self>) {
        cx.page("main", col![Button::new("pick", "Pick a bridge…")]);
    }

    fn event(&mut self, cx: &Cx<Self>, event: Event) {
        if let Event::Ui { .. } = event {
            let work = cx.spawn(async |cx| {
                if let Err(error) = pick(&cx).await {
                    cx.log(error);
                }
            });
            work.detach();
        }
    }
}

async fn pick(cx: &Cx<Hue>) -> Result<(), Error> {
    let kind = DeviceKind::Network(SERVICE.into());
    // Next time you'll find it in `cx.devices()`.
    let Some(bridge) = cx.pick_device(kind).await else {
        return Ok(());
    };
    let at = cx.locate(&bridge).await?;
    let config = format!("https://{}/api/0/config", at.host);
    let answer = cx.http(HttpRequest::get(config)).await?;
    cx.log(answer.body.into_text());
    Ok(())
}
