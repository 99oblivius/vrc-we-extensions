//! Reminds the user to drink every half hour, with a button to stop.

use vrc_we_sdk::prelude::*;

vrc_we_sdk::export!(Tasks<Reminder>);

#[derive(Default)]
struct Reminder {
    /// Dropping it ends it.
    reminding: Option<Task<()>>,
}

impl App for Reminder {
    fn manifest() -> Manifest {
        Manifest {
            name: "reminder".into(),
            author: "you".into(),
            version: "1.0.0".into(),
            notifies: true,
            ..Manifest::default()
        }
    }

    async fn start(cx: Cx<Self>) {
        let reminding = cx.spawn(async |cx| loop {
            cx.sleep(Duration::from_secs(30 * 60)).await;
            cx.notify(
                Notification::new("Time to drink")
                    .seconds(10)
                    .button("stop", "Stop reminding me"),
            );
        });
        cx.with(|app| app.reminding = Some(reminding));
    }

    fn event(&mut self, _: &Cx<Self>, event: Event) {
        // A notification's buttons have an empty page.
        if let Event::Ui { page, .. } = event {
            if page.is_empty() {
                self.reminding = None;
            }
        }
    }
}
