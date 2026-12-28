//! Moves the player through VRChat's `/input/` addresses: a button that jumps,
//! and a script function that walks (`run @MOVE.walk(1, 2)`).

use vrc_we_sdk::prelude::*;

vrc_we_sdk::export!(Tasks<Move>);

#[derive(Default)]
struct Move;

impl App for Move {
    fn manifest() -> Manifest {
        Manifest {
            name: "move".into(),
            author: "you".into(),
            version: "1.0.0".into(),
            namespace: Some(
                Namespace::new("MOVE").method(
                    Method::new("walk")
                        .param(Param::new("speed", Shape::between(-1.0, 1.0)))
                        .param(Param::new("seconds", Shape::between(0.0, 60.0)))
                        .coroutine()
                        .summary("Walks forward, or back if speed is below 0"),
                ),
            ),
            actions: vec![Action::call("Walk", "walk")],
            pages: vec![Page::new("main", "Move")],
            osc_write: vec!["/input/".into()],
            ..Manifest::default()
        }
    }

    async fn start(cx: Cx<Self>) {
        cx.page("main", col![Button::new("jump", "Jump")]);
    }

    fn event(&mut self, cx: &Cx<Self>, event: Event) {
        match event {
            Event::Ui { .. } => cx.spawn(jump).detach(),
            Event::Call { id, args, .. } => {
                let speed = args[0].as_f64().unwrap_or_default() as f32;
                let seconds = args[1].as_f64().unwrap_or_default();
                cx.answer(id, async move |cx| {
                    let _walking = Walking::start(&cx, speed);
                    cx.sleep(Duration::from_secs_f64(seconds)).await;
                    Value::None
                });
            }
            _ => {}
        }
    }
}

/// A button is pressed with 1 and let go with 0.
async fn jump(cx: Cx<Move>) {
    cx.osc("/input/Jump", 1);
    cx.sleep(Duration::from_millis(100)).await;
    cx.osc("/input/Jump", 0);
}

/// Stops walking when dropped, at the end or when the script stops waiting.
struct Walking(Cx<Move>);

impl Walking {
    fn start(cx: &Cx<Move>, speed: f32) -> Self {
        cx.osc("/input/Vertical", speed);
        Self(cx.clone())
    }
}

impl Drop for Walking {
    fn drop(&mut self) {
        self.0.osc("/input/Vertical", 0.0);
    }
}
