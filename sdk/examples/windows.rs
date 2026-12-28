//! A page button that asks "Are you sure?" in a modal, then opens a window that
//! counts.

use vrc_we_sdk::prelude::*;

vrc_we_sdk::export!(Tasks<Stopwatch>);

#[derive(Default)]
struct Stopwatch {
    /// Dropping it ends it.
    running: Option<Task<()>>,
}

impl App for Stopwatch {
    fn manifest() -> Manifest {
        Manifest {
            name: "stopwatch".into(),
            author: "you".into(),
            version: "1.0.0".into(),
            pages: vec![Page::new("main", "Stopwatch")],
            ..Manifest::default()
        }
    }

    async fn start(cx: Cx<Self>) {
        cx.page("main", col![Button::new("ask", "Start…")]);
    }

    fn event(&mut self, cx: &Cx<Self>, event: Event) {
        match event {
            Event::Ui {
                event: UiEvent::Pressed { id },
                ..
            } if id == "ask" => cx.modal(
                "sure",
                "Start the stopwatch?",
                col![Button::new("start", "Start")],
            ),
            Event::Ui {
                event: UiEvent::Pressed { id },
                ..
            } if id == "start" => {
                cx.close_modal("sure");
                self.running = Some(cx.spawn(count));
            }
            // The user closed it.
            Event::WindowClosed { .. } => self.running = None,
            _ => {}
        }
    }
}

async fn count(cx: Cx<Stopwatch>) {
    let mut seconds = 0;
    loop {
        // The first call opens the window; the next ones change it.
        cx.window("time", "Stopwatch", format!("{seconds} s"));
        cx.sleep(Duration::from_secs(1)).await;
        seconds += 1;
    }
}
