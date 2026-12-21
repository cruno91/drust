use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::Result;

const TIMEOUT: Duration = Duration::from_secs(2);

/// Turns pages into HTML using the frontend's render server.
#[derive(Clone)]
pub struct Renderer {
    client: reqwest::Client,
    url: String,
}

#[derive(Deserialize)]
pub(crate) struct Rendered {
    pub head: Vec<String>,
    pub body: String,
}

impl Renderer {
    pub fn new(url: &str) -> Result<Self> {
        let client = reqwest::Client::builder().timeout(TIMEOUT).build()?;
        Ok(Self {
            client,
            url: format!("{url}/render"),
        })
    }

    /// Whether the render server answers at all.
    pub(crate) async fn is_reachable(&self) -> bool {
        self.client.get(&self.url).send().await.is_ok()
    }

    pub(crate) async fn render(&self, page: &Value) -> reqwest::Result<Rendered> {
        self.client
            .post(&self.url)
            .json(page)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
    }
}
