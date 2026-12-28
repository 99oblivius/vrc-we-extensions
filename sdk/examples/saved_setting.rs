//! A slider whose value is kept when the client restarts. Scripts can read and
//! set it as `@VOLUME.level`.

use vrc_we_sdk::prelude::*;

vrc_we_sdk::export!(Tasks<Volume>);

#[derive(Default)]
struct Volume {
    level: f64,
}

impl Volume {
    fn set(&mut self, cx: &Cx<Self>, level: f64) {
        self.level = level;
        cx.store("level", level.to_string());
    }
}

impl App for Volume {
    fn manifest() -> Manifest {
        Manifest {
            name: "volume".into(),
            author: "you".into(),
            version: "1.0.0".into(),
            namespace: Some(
                Namespace::new("VOLUME")
                    .field(Field::new("level", Shape::between(0.0, 1.0)).writable()),
            ),
            pages: vec![Page::new("main", "Volume")],
            ..Manifest::default()
        }
    }

    async fn start(cx: Cx<Self>) {
        let saved = cx.load("level").await;
        if let Some(level) = saved.and_then(|level| level.parse().ok()) {
            cx.with(|app| app.level = level);
        }
    }

    fn event(&mut self, cx: &Cx<Self>, event: Event) {
        match event {
            // The slider moved.
            Event::Ui {
                event: UiEvent::Number { value, .. },
                ..
            } => self.set(cx, value),
            // A script set the field.
            Event::Write { value, .. } => self.set(cx, value.as_f64().unwrap_or_default()),
            _ => {}
        }
    }

    fn publish(&self, cx: &Cx<Self>) {
        cx.field("level", self.level);
        cx.page(
            "main",
            col![Slider::new("level", "Volume", (0.0, 1.0), Some(self.level))],
        );
    }
}
