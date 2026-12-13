//! One small JSON request to a note app's API. Uses the HTTP and TLS crates Servo already
//! brings in (like plugin downloads), so it adds no new dependencies. Plain `http://` is
//! allowed only to your own computer (Joplin and Anytype listen there).

use std::time::Duration;

use url::Url;

/// Largest answer read back; the apps answer with a short JSON object.
const MAX_ANSWER: usize = 256 * 1024;

/// Send `body` as JSON with `method` and the given headers. Returns the answer's text.
pub fn send_json(
    method: &str,
    url: &str,
    headers: &[(&str, String)],
    body: &serde_json::Value,
) -> Result<String, String> {
    use http_body_util::{BodyExt, Full, Limited};
    use hyper::body::Bytes;
    use hyper_util::client::legacy::Client;
    use hyper_util::rt::TokioExecutor;

    let parsed = Url::parse(url).map_err(|e| format!("bad address {url}: {e}"))?;
    let local = matches!(parsed.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    if parsed.scheme() != "https" && !(parsed.scheme() == "http" && local) {
        return Err(format!("only https:// addresses are allowed: {url}"));
    }
    let body = serde_json::to_vec(body).map_err(|e| e.to_string())?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let connector = hyper_rustls::HttpsConnectorBuilder::new()
            .with_provider_and_webpki_roots(rustls::crypto::aws_lc_rs::default_provider())
            .map_err(|e| e.to_string())?
            .https_or_http()
            .enable_http1()
            .build();
        let client = Client::builder(TokioExecutor::new()).build::<_, Full<Bytes>>(connector);
        let mut request = hyper::Request::builder()
            .method(method)
            .uri(parsed.as_str())
            .header("user-agent", "custom-browser-notes")
            .header("content-type", "application/json");
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        let request = request
            .body(Full::new(Bytes::from(body)))
            .map_err(|e| e.to_string())?;
        let host = parsed.host_str().unwrap_or_default().to_owned();
        let response = tokio::time::timeout(Duration::from_secs(30), client.request(request))
            .await
            .map_err(|_| format!("{host} took longer than 30 seconds"))?
            .map_err(|e| {
                if local {
                    format!(
                        "nothing answered at {host}:{} (is the app open?)",
                        port(&parsed)
                    )
                } else {
                    format!("cannot reach {host}: {e}")
                }
            })?;
        let status = response.status();
        let answer = Limited::new(response.into_body(), MAX_ANSWER);
        let bytes = tokio::time::timeout(Duration::from_secs(30), answer.collect())
            .await
            .map_err(|_| format!("{host} took longer than 30 seconds"))?
            .map_err(|e| format!("cannot read the answer from {host}: {e}"))?
            .to_bytes();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if !status.is_success() {
            return Err(format!("{host} answered {status}: {}", short(&text)));
        }
        Ok(text)
    })
}

fn port(url: &Url) -> u16 {
    url.port_or_known_default().unwrap_or(0)
}

/// The start of an error answer, so a long page does not flood the panel.
fn short(text: &str) -> String {
    let message = serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|v| {
            v.get("message").or_else(|| v.get("error")).map(|m| {
                m.as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| m.to_string())
            })
        })
        .unwrap_or_else(|| text.to_owned());
    message.chars().take(200).collect()
}
