//! Asks a web API every minute and gives scripts the answer: `@WEATHER.degrees`.

use vrc_we_sdk::prelude::*;

vrc_we_sdk::export!(Tasks<Weather>);

const URL: &str =
    "https://api.open-meteo.com/v1/forecast?latitude=48.9&longitude=2.4&current=temperature_2m";

#[derive(Default)]
struct Weather;

impl App for Weather {
    fn manifest() -> Manifest {
        Manifest {
            name: "weather".into(),
            author: "you".into(),
            version: "1.0.0".into(),
            namespace: Some(
                Namespace::new("WEATHER").field(Field::new("degrees", Shape::number())),
            ),
            network: vec![NetGrant::domain("api.open-meteo.com", 443)],
            ..Manifest::default()
        }
    }

    async fn start(cx: Cx<Self>) {
        loop {
            match degrees(&cx).await {
                Ok(degrees) => cx.field("degrees", degrees),
                Err(error) => cx.log(error),
            }
            cx.sleep(Duration::from_secs(60)).await;
        }
    }
}

async fn degrees(cx: &Cx<Weather>) -> Result<f64, Error> {
    let response = cx.http(HttpRequest::get(URL)).await?;
    if response.status != 200 {
        return Err(format!("the server answered {}", response.status).into());
    }
    // Add `serde_json = "1"` to your dependencies for this.
    let answer: serde_json::Value = serde_json::from_slice(response.body.as_bytes())
        .map_err(|error| Error::from(error.to_string()))?;
    answer["current"]["temperature_2m"]
        .as_f64()
        .ok_or_else(|| "the answer has no temperature".into())
}
