//! A note the user can load from a file and save to one.

use vrc_we_sdk::prelude::*;

vrc_we_sdk::export!(Tasks<Note>);

#[derive(Default)]
struct Note {
    text: String,
}

impl App for Note {
    fn manifest() -> Manifest {
        Manifest {
            name: "note".into(),
            author: "you".into(),
            version: "1.0.0".into(),
            pages: vec![Page::new("main", "Note")],
            ..Manifest::default()
        }
    }

    async fn start(_: Cx<Self>) {}

    fn event(&mut self, cx: &Cx<Self>, event: Event) {
        match event {
            Event::Ui {
                event: UiEvent::Pressed { id },
                ..
            } => {
                let work = cx.spawn(async move |cx| {
                    let done = match id.as_str() {
                        "open" => open(&cx).await,
                        _ => save(&cx).await,
                    };
                    if let Err(error) = done {
                        cx.log(error);
                    }
                });
                work.detach();
            }
            Event::Ui {
                event: UiEvent::Text { value, .. },
                ..
            } => self.text = value,
            _ => {}
        }
    }

    fn publish(&self, cx: &Cx<Self>) {
        cx.page(
            "main",
            col![
                Input::new("text", "Note", &self.text),
                row![Button::new("open", "Open…"), Button::new("save", "Save…")],
            ],
        );
    }
}

async fn open(cx: &Cx<Note>) -> Result<(), Error> {
    let text_files = FileFilter {
        name: "Text".into(),
        extensions: vec!["txt".into()],
    };
    // It is `None` if the user cancels.
    if let Some(file) = cx.pick_file(Some(text_files)).await? {
        cx.with(|app| app.text = file.data.into_text());
    }
    Ok(())
}

async fn save(cx: &Cx<Note>) -> Result<(), Error> {
    let text = cx.with(|app| app.text.clone());
    cx.save_file("note.txt", text).await
}
