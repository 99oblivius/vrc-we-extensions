//! Waves at the contacts the user controls. A contact with this extension
//! gets a notification.

use vrc_we_sdk::prelude::*;

vrc_we_sdk::export!(Tasks<Wave>);

#[derive(Default)]
struct Wave {
    contacts: Vec<Contact>,
}

impl App for Wave {
    fn manifest() -> Manifest {
        Manifest {
            name: "wave".into(),
            author: "you".into(),
            version: "1.0.0".into(),
            namespace: Some(
                Namespace::new("WAVE").method(
                    Method::new("wave")
                        .returns(Shape::Bool)
                        // Without this, only the user's own scripts may call it.
                        .contacts(),
                ),
            ),
            pages: vec![Page::new("main", "Wave")],
            contacts: true,
            notifies: true,
            ..Manifest::default()
        }
    }

    async fn start(_: Cx<Self>) {}

    fn event(&mut self, cx: &Cx<Self>, event: Event) {
        match event {
            Event::Contacts { list } => self.contacts = list,
            // Calls the same method on each contact's side.
            Event::Ui { .. } => {
                for contact in self.contacts.clone() {
                    let wave = cx.spawn(async move |cx| {
                        let waved = cx.fire(&contact, "wave", Vec::new()).await;
                        if waved != Value::Bool(true) {
                            cx.log(format!("couldn't reach {}", contact.label));
                        }
                    });
                    wave.detach();
                }
            }
            // A contact or a script called it.
            Event::Call { id, from, .. } => {
                let who = from.map_or("Someone".into(), |contact| contact.label);
                cx.notify(format!("{who} waves at you"));
                cx.reply(id, true);
            }
            _ => {}
        }
    }

    fn publish(&self, cx: &Cx<Self>) {
        let wave = Button::new("wave", "Wave").disabled(self.contacts.is_empty());
        cx.page("main", col![wave]);
    }
}
