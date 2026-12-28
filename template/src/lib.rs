//! A counter to copy and start from.
//!
//! Scripts read `@TEMPLATE.count` and call `@TEMPLATE.add(n)`. The count is
//! kept when the client restarts, and a page shows it.

use vrc_we_sdk::prelude::*;

vrc_we_sdk::export!(Tasks<Template>);

const PAGE: &str = "template";
const COUNT: &str = "count";

#[derive(Default)]
pub struct Template {
    count: f64,
    armed: bool,
}

impl Template {
    fn set_count(&mut self, cx: &Cx<Self>, count: f64) {
        self.count = count;
        cx.store(COUNT, count.to_string());
    }
}

impl App for Template {
    fn manifest() -> Manifest {
        Manifest {
            namespace: Some(
                Namespace::new("TEMPLATE")
                    .field(
                        Field::new("count", Shape::number())
                            .shared()
                            .summary("The total the adds have reached"),
                    )
                    .field(
                        Field::new("armed", Shape::Bool)
                            .writable()
                            .summary("Whether the page's switch is on"),
                    )
                    .method(
                        Method::new("add")
                            .param(Param::new("n", Shape::between(-1000.0, 1000.0)))
                            .returns(Shape::number())
                            .summary("Adds n to the count and gives the new count"),
                    )
                    .signal(Signal::new("reset", "Count reset").payload(Shape::number())),
            ),
            pages: vec![Page::new(PAGE, "Template")],
            actions: vec![Action::call("Add to the count", "add")],
            conditions: vec![Condition::new("Count", "count")],
            // Uncomment if users have to accept terms first.
            // terms: Some(Terms {
            //     label: "My extension terms".into(),
            //     url: "https://example.org/terms".into(),
            //     ..Terms::default()
            // }),
            docs: include_str!("docs.md").into(),
            // The name, version, author, description, homepage and license.
            ..vrc_we_sdk::from_cargo!()
        }
    }

    /// Loads the count. The page and scripts already work while it waits.
    async fn start(cx: Cx<Self>) {
        let saved = cx.load(COUNT).await.unwrap_or_default();
        cx.with(|t| t.count += saved.parse().unwrap_or(0.0));
    }

    /// Handles script writes, script calls and the page.
    fn event(&mut self, cx: &Cx<Self>, event: Event) {
        match event {
            Event::Write {
                field,
                value: Value::Bool(on),
            } if field == "armed" => self.armed = on,
            Event::Call {
                id, method, args, ..
            } if method == "add" => {
                if let Some(Value::Number(n)) = args.first() {
                    self.set_count(cx, self.count + n);
                }
                cx.reply(id, self.count);
            }
            Event::Ui {
                event: UiEvent::Toggled { id, value },
                ..
            } if id == "armed" => self.armed = value,
            Event::Ui {
                event: UiEvent::Pressed { id },
                ..
            } if id == "reset" => {
                cx.signal("reset", self.count);
                self.set_count(cx, 0.0);
            }
            _ => {}
        }
    }

    /// Shows the state. It runs after every event, and only changes are sent.
    fn publish(&self, cx: &Cx<Self>) {
        cx.field("count", self.count);
        cx.field("armed", self.armed);
        let view = col![
            format!("Count: {}", self.count),
            Toggle::new("armed", "Armed", Some(self.armed)),
            Button::new("reset", "Reset"),
        ];
        cx.page(PAGE, view);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adding_replies_with_the_new_count() {
        let mut app = Tasks::<Template>::default();
        let commands = app.handle(Event::Call {
            id: 1,
            method: "add".into(),
            args: vec![5.0.into()],
            from: None,
        });
        assert!(commands.contains(&Command::Reply {
            id: 1,
            value: 5.0.into(),
        }));
    }
}
