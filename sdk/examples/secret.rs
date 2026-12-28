//! Keeps an API key in the system keyring and sends it with a request. The page
//! asks for it once.

use vrc_we_sdk::prelude::*;

vrc_we_sdk::export!(Tasks<Account>);

const KEY: &str = "api_key";

#[derive(Default)]
struct Account {
    name: Option<String>,
    has_key: bool,
}

impl App for Account {
    fn manifest() -> Manifest {
        Manifest {
            name: "account".into(),
            author: "you".into(),
            version: "1.0.0".into(),
            pages: vec![Page::new("main", "Account")],
            secrets: vec![KEY.into()],
            network: vec![NetGrant::domain("api.example.com", 443)],
            ..Manifest::default()
        }
    }

    async fn start(cx: Cx<Self>) {
        if cx.load_secret(KEY).await.is_some() {
            sign_in(cx).await;
        }
    }

    fn event(&mut self, cx: &Cx<Self>, event: Event) {
        if let Event::Ui {
            event: UiEvent::Text { value, .. },
            ..
        } = event
        {
            cx.store_secret(KEY, value);
            cx.spawn(sign_in).detach();
        }
    }

    fn publish(&self, cx: &Cx<Self>) {
        let state = match (&self.name, self.has_key) {
            (Some(name), _) => format!("Signed in as {name}"),
            (None, true) => "Signing in…".into(),
            (None, false) => "Not signed in".into(),
        };
        // `secret` hides what is typed.
        let key = Input::new("key", "API key", "").secret(true);
        cx.page("main", col![state, key]);
    }
}

async fn sign_in(cx: Cx<Account>) {
    cx.with(|app| app.has_key = true);
    // The client fills the key in.
    let request = HttpRequest::get("https://api.example.com/me")
        .header("Authorization", Header::Secret(KEY.into()));
    match cx.http(request).await {
        Ok(answer) if answer.status == 200 => {
            cx.with(|app| app.name = Some(answer.body.into_text()));
        }
        Ok(answer) => cx.log(format!("the server answered {}", answer.status)),
        Err(error) => cx.log(error),
    }
}
