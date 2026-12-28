//! An action that picks from a list the extension fills: "Play sound", with a
//! drop-down of sounds.

use vrc_we_sdk::prelude::*;

vrc_we_sdk::export!(Tasks<Sounds>);

/// The key mappings keep, and the label the user sees.
const SOUNDS: [(&str, &str); 3] = [("bell", "Bell"), ("horn", "Horn"), ("purr", "Purr")];

#[derive(Default)]
struct Sounds;

impl App for Sounds {
    fn manifest() -> Manifest {
        Manifest {
            name: "sounds".into(),
            author: "you".into(),
            version: "1.0.0".into(),
            namespace: Some(Namespace::new("SOUNDS").method(
                Method::new("play").param(Param::new("sound", Shape::text(16)).options("sounds")),
            )),
            actions: vec![Action::call("Play sound", "play")],
            ..Manifest::default()
        }
    }

    async fn start(cx: Cx<Self>) {
        // Send the list again whenever it changes.
        let items = SOUNDS.map(|(key, label)| Item {
            key: key.into(),
            label: label.into(),
        });
        cx.options("sounds", items.into());
    }

    fn event(&mut self, cx: &Cx<Self>, event: Event) {
        match event {
            Event::Resolve { id, key, .. } => {
                let known = SOUNDS.iter().any(|(k, _)| *k == key);
                cx.resolved(id, known.then_some(key));
            }
            Event::Call { id, args, .. } => {
                cx.log(format!("playing {}", args[0].as_str().unwrap_or("nothing")));
                cx.reply(id, Value::None);
            }
            _ => {}
        }
    }
}
