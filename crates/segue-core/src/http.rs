use std::time::Duration;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    /// A problem to show as is.
    #[error("{0}")]
    Told(String),
    #[error("Couldn't reach {0}. Check your connection and try again.")]
    Offline(String),
    #[error("{0} answered with an error ({1}). Try again in a minute.")]
    Status(String, u16),
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn told<T>(msg: impl Into<String>) -> Result<T> {
    Err(Error::Told(msg.into()))
}

/// The public pages of Spotify, YouTube and Pandora only render song lists for browsers.
const BROWSER: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";
const APP: &str = concat!("Segue/", env!("CARGO_PKG_VERSION"));

#[derive(Clone)]
pub struct Http {
    /// For web pages.
    pub pages: reqwest::Client,
    /// For APIs, naming this app.
    pub api: reqwest::Client,
}

impl Default for Http {
    fn default() -> Self {
        let build = |ua: &str| {
            reqwest::Client::builder()
                .user_agent(ua)
                .timeout(Duration::from_secs(30))
                .connect_timeout(Duration::from_secs(10))
                .build()
                .expect("TLS is available")
        };
        Http {
            pages: build(BROWSER),
            api: build(APP),
        }
    }
}

/// Sends a request, retrying once on a rate limit or a server hiccup.
pub async fn send(who: &str, req: reqwest::RequestBuilder) -> Result<reqwest::Response> {
    let mut again = req.try_clone();
    let mut req = req;
    loop {
        let res = req.send().await.map_err(|_| Error::Offline(who.into()))?;
        let code = res.status().as_u16();
        if (code == 429 || code >= 500) && again.is_some() {
            let wait = ["retry-after", "x-ratelimit-reset-in"]
                .iter()
                .find_map(|h| res.headers().get(*h)?.to_str().ok()?.parse::<u64>().ok())
                .unwrap_or(2);
            tokio::time::sleep(Duration::from_secs(wait.clamp(1, 15))).await;
            req = again.take().unwrap();
            continue;
        }
        return Ok(res);
    }
}

pub async fn text(who: &str, req: reqwest::RequestBuilder) -> Result<String> {
    let res = send(who, req).await?;
    match res.status().as_u16() {
        200..=299 => res.text().await.map_err(|_| Error::Offline(who.into())),
        404 => told(format!("{who} couldn't find that link. It may be private or removed.")),
        code => Err(Error::Status(who.into(), code)),
    }
}

pub async fn json(who: &str, req: reqwest::RequestBuilder) -> Result<serde_json::Value> {
    let body = text(who, req).await?;
    serde_json::from_str(&body).map_err(|_| Error::Told(format!("{who} sent something Segue couldn't read.")))
}

/// The JSON value that starts right after `marker` in a page.
pub fn json_after(html: &str, marker: &str) -> Option<serde_json::Value> {
    let rest = &html[html.find(marker)? + marker.len()..];
    let rest = &rest[rest.find('{')?..];
    serde_json::Deserializer::from_str(rest).into_iter().next()?.ok()
}
