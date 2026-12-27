use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crate::config::AiConfig;

pub const ANTHROPIC_VERSION: &str = "2023-06-01";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CleanupError {
    NoTranscript,
    Endpoint(String),
    Garbage(String),
    /// Reading or writing a note or transcript file failed.
    Io(String),
}

impl fmt::Display for CleanupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoTranscript => write!(f, "no transcript"),
            Self::Endpoint(msg) | Self::Garbage(msg) | Self::Io(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for CleanupError {}

impl From<std::io::Error> for CleanupError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

pub struct CleanupJob {
    rx: Receiver<Result<crate::process::AgentReply, CleanupError>>,
    cancel: Arc<AtomicBool>,
}

impl CleanupJob {
    /// `transcript` is `Source::for_model()`.
    pub fn start(ai: AiConfig, instruction: String, transcript: String) -> Self {
        Self::start_with(ai, instruction, transcript, crate::provider::complete)
    }

    pub fn start_with<F>(ai: AiConfig, instruction: String, transcript: String, complete: F) -> Self
    where
        F: FnOnce(&AiConfig, &str, &str) -> Result<String, CleanupError> + Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        thread::spawn(move || {
            let result = complete(&ai, &instruction, &transcript)
                .and_then(|raw| crate::process::parse_reply(&raw));
            if flag.load(Ordering::SeqCst) {
                return;
            }
            let _ = tx.send(result);
        });
        Self { rx, cancel }
    }

    /// The reply, once: `None` while the worker is still busy.
    pub fn try_reap(&mut self) -> Option<Result<crate::process::AgentReply, CleanupError>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err(CleanupError::Endpoint("cleanup worker dropped".into())))
            }
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

pub fn chat_completions_url(endpoint: &str) -> String {
    format!("{}/chat/completions", endpoint.trim_end_matches('/'))
}

pub fn models_url(endpoint: &str) -> String {
    format!("{}/models", endpoint.trim_end_matches('/'))
}

pub fn no_model_message(endpoint: &str) -> String {
    format!("no model at {endpoint}; run `ollama pull qwen3:8b` or set ai.model")
}

/// First listed model that is not a coder or embedding model.
pub fn pick_model(ids: &[String]) -> Option<String> {
    ids.iter()
        .find(|id| {
            let lower = id.to_ascii_lowercase();
            !lower.contains("coder") && !lower.contains("embed")
        })
        .cloned()
}

pub fn parse_models_response(json: &str) -> Result<Vec<String>, CleanupError> {
    let value: serde_json::Value = serde_json::from_str(json)
        .map_err(|_| CleanupError::Endpoint("models response is not JSON".into()))?;
    let ids: Vec<String> = value
        .pointer("/data")
        .and_then(|d| d.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m.get("id").and_then(|id| id.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if ids.is_empty() {
        return Err(CleanupError::Endpoint("no models listed".into()));
    }
    Ok(ids)
}

/// Longest piece of a remote error body that is relayed to the label, the
/// notification and stderr.
pub const ERROR_DETAIL_MAX: usize = 200;

/// One line, at most `ERROR_DETAIL_MAX` characters, no control characters: an
/// error body is somebody else's text (and may echo the key or be megabytes).
pub fn error_detail(body: &str) -> String {
    let flat = body
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(|c: char| c.is_control(), "");
    if flat.chars().count() <= ERROR_DETAIL_MAX {
        return flat;
    }
    let mut cut: String = flat.chars().take(ERROR_DETAIL_MAX).collect();
    cut.push('\u{2026}');
    cut
}

/// The client for every cleanup request. Redirects are not followed: ureq
/// would re-send `x-api-key` to wherever a 30x points.
fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().redirects(0).build()
}

fn redirect_error(resp: &ureq::Response) -> CleanupError {
    let to = resp
        .header("location")
        .map(crate::provider::endpoint_host)
        .filter(|h| !h.is_empty())
        .map(|h| format!(" to {h}"))
        .unwrap_or_default();
    CleanupError::Endpoint(format!(
        "HTTP {}: the endpoint redirects{to}; not followed",
        resp.status()
    ))
}

pub fn list_models(ai: &AiConfig) -> Result<Vec<String>, CleanupError> {
    let mut req = agent()
        .get(&models_url(&ai.endpoint))
        .timeout(Duration::from_secs(10));
    for (key, value) in request_headers(ai) {
        req = req.set(&key, &value);
    }
    match req.call() {
        Ok(resp) if (300..400).contains(&resp.status()) => Err(redirect_error(&resp)),
        Ok(resp) => {
            let body = resp
                .into_string()
                .map_err(|e| CleanupError::Endpoint(e.to_string()))?;
            parse_models_response(&body)
        }
        Err(ureq::Error::Status(code, _)) => {
            Err(CleanupError::Endpoint(format!("HTTP {code} from models")))
        }
        Err(err) => Err(CleanupError::Endpoint(err.to_string())),
    }
}

/// The configured model, or the first usable one the endpoint lists.
pub fn resolve_model(ai: &AiConfig) -> Result<String, CleanupError> {
    if !ai.model.trim().is_empty() {
        return Ok(ai.model.clone());
    }
    let ids = match list_models(ai) {
        Ok(ids) => ids,
        Err(CleanupError::Endpoint(msg)) if msg == "no models listed" => {
            return Err(CleanupError::Endpoint(no_model_message(&ai.endpoint)));
        }
        Err(err) => return Err(err),
    };
    pick_model(&ids).ok_or_else(|| CleanupError::Endpoint(no_model_message(&ai.endpoint)))
}

pub fn request_headers(ai: &AiConfig) -> Vec<(String, String)> {
    let mut headers = Vec::new();
    match ai.kind() {
        crate::provider::Provider::Anthropic => {
            if !ai.api_key.is_empty() {
                headers.push(("x-api-key".to_string(), ai.api_key.clone()));
            }
            headers.push((
                "anthropic-version".to_string(),
                ANTHROPIC_VERSION.to_string(),
            ));
        }
        kind if kind.bearer() && !ai.api_key.is_empty() => {
            headers.push((
                "Authorization".to_string(),
                format!("Bearer {}", ai.api_key),
            ));
        }
        _ => {}
    }
    headers
}

pub fn chat_request_body(ai: &AiConfig, instruction: &str, transcript: &str) -> String {
    serde_json::json!({
        "model": ai.model,
        "temperature": 0,
        "messages": [
            {"role": "system", "content": instruction},
            {"role": "user", "content": transcript},
        ],
    })
    .to_string()
}

pub fn chat_completions(
    ai: &AiConfig,
    instruction: &str,
    transcript: &str,
) -> Result<String, CleanupError> {
    let model = resolve_model(ai)?;
    let resolved = AiConfig {
        model,
        ..ai.clone()
    };
    let url = chat_completions_url(&resolved.endpoint);
    let headers = request_headers(&resolved);
    let payload = chat_request_body(&resolved, instruction, transcript);
    post_chat(&url, &headers, &payload)
}

fn post_chat(
    url: &str,
    headers: &[(String, String)],
    payload: &str,
) -> Result<String, CleanupError> {
    let mut req = agent()
        .post(url)
        .timeout(Duration::from_secs(120))
        .set("Content-Type", "application/json");
    for (key, value) in headers {
        req = req.set(key, value);
    }
    match req.send_string(payload) {
        Ok(resp) if (300..400).contains(&resp.status()) => Err(redirect_error(&resp)),
        Ok(resp) => {
            let body = resp
                .into_string()
                .map_err(|err| CleanupError::Endpoint(err.to_string()))?;
            parse_chat_response(&body)
        }
        Err(ureq::Error::Status(code, resp)) => {
            // Read a bounded piece only: the body can be megabytes.
            let mut raw = Vec::new();
            let _ = std::io::Read::read_to_end(
                &mut std::io::Read::take(resp.into_reader(), 8 * 1024),
                &mut raw,
            );
            let detail = error_detail(&String::from_utf8_lossy(&raw));
            if detail.is_empty() {
                Err(CleanupError::Endpoint(format!("HTTP {code}")))
            } else {
                Err(CleanupError::Endpoint(format!("HTTP {code}: {detail}")))
            }
        }
        Err(err) => Err(CleanupError::Endpoint(err.to_string())),
    }
}

fn parse_chat_response(json: &str) -> Result<String, CleanupError> {
    let value: serde_json::Value = serde_json::from_str(json)
        .map_err(|_| CleanupError::Garbage("response is not JSON".into()))?;
    let content = value
        .pointer("/choices/0/message/content")
        .and_then(|c| c.as_str())
        .ok_or_else(|| CleanupError::Garbage("missing choices[0].message.content".into()))?;
    if content.trim().is_empty() {
        return Err(CleanupError::Garbage("empty model content".into()));
    }
    Ok(content.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_model_skips_coder_and_embed() {
        let ids = vec![
            "deepseek-coder-v2:16b".to_string(),
            "nomic-embed-text".to_string(),
            "qwen3:30b-a3b-instruct-2507-q4_K_M".to_string(),
            "llama3.2".to_string(),
        ];
        assert_eq!(
            pick_model(&ids).as_deref(),
            Some("qwen3:30b-a3b-instruct-2507-q4_K_M")
        );
    }

    #[test]
    fn pick_model_none_when_nothing_usable() {
        assert_eq!(pick_model(&["deepseek-coder-v2:16b".to_string()]), None);
        assert_eq!(pick_model(&[]), None);
    }

    #[test]
    fn parse_models_response_reads_openai_shape() {
        let json = r#"{"object":"list","data":[{"id":"a","object":"model"},{"id":"b"}]}"#;
        assert_eq!(
            parse_models_response(json).unwrap(),
            vec!["a".to_string(), "b".to_string()]
        );
    }

    #[test]
    fn parse_models_response_rejects_garbage() {
        assert!(matches!(
            parse_models_response("nope"),
            Err(CleanupError::Endpoint(_))
        ));
        assert!(matches!(
            parse_models_response(r#"{"data":[]}"#),
            Err(CleanupError::Endpoint(_))
        ));
    }

    #[test]
    fn resolve_model_uses_explicit_model_without_a_request() {
        let ai = AiConfig {
            model: "mine".into(),
            endpoint: "http://127.0.0.1:1".into(),
            ..AiConfig::default()
        };
        assert_eq!(resolve_model(&ai).unwrap(), "mine");
    }

    #[test]
    fn resolve_model_errors_when_nothing_usable() {
        let ai = AiConfig {
            model: String::new(),
            endpoint: "http://127.0.0.1:1".into(),
            ..AiConfig::default()
        };
        let err = resolve_model(&ai).unwrap_err();
        assert!(matches!(err, CleanupError::Endpoint(_)));
    }

    #[test]
    fn resolve_model_passes_connection_error_through() {
        let ai = AiConfig {
            model: String::new(),
            endpoint: "http://127.0.0.1:1".into(),
            ..AiConfig::default()
        };
        let err = resolve_model(&ai).unwrap_err().to_string();
        assert!(!err.contains("ollama pull"), "{err}");
    }

    #[test]
    fn resolve_model_says_no_model_when_only_coder_models_listed() {
        let json = r#"{"data":[{"id":"deepseek-coder-v2:16b"}]}"#;
        let (endpoint, handle) = spawn_http("HTTP/1.1 200 OK", json);
        let cfg = AiConfig {
            model: String::new(),
            ..ai(&endpoint)
        };
        let err = resolve_model(&cfg).unwrap_err().to_string();
        let _ = handle.join();
        assert!(err.contains("ollama pull"), "{err}");
    }

    #[test]
    fn no_model_message_names_endpoint_and_fix() {
        let msg = no_model_message("http://127.0.0.1:11434/v1");
        assert!(msg.contains("http://127.0.0.1:11434/v1"));
        assert!(msg.contains("ollama pull qwen3:8b"));
        assert!(msg.contains("ai.model"));
    }

    #[test]
    fn chat_request_body_uses_the_resolved_model() {
        let ai = AiConfig {
            model: "picked".into(),
            ..AiConfig::default()
        };
        let body: serde_json::Value =
            serde_json::from_str(&chat_request_body(&ai, crate::DEFAULT_INSTRUCTION, "t")).unwrap();
        assert_eq!(body["model"], "picked");
    }
    use crate::config::DEFAULT_AI_ENDPOINT;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn valid_markdown() -> &'static str {
        "## Summary\n\nBuy milk.\n\n## Ideas\n\nOat milk keeps.\n\n## Actions\n\n- [ ] Buy milk\n"
    }

    fn note_with_transcript(preamble: &str) -> String {
        format!("{preamble}## Transcript\n\n2026-09-15 18:00\n\nI need to buy milk tomorrow\n")
    }

    fn ai(endpoint: &str) -> AiConfig {
        AiConfig {
            endpoint: endpoint.to_string(),
            model: "test-model".to_string(),
            api_key: String::new(),
            auto: false,
            provider: "ollama".to_string(),
            cli: String::new(),
            command: Vec::new(),
            confirmed_remote: false,
        }
    }

    #[test]
    fn chat_url_joins_v1_without_double_slash() {
        assert_eq!(
            chat_completions_url("http://127.0.0.1:11434/v1"),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
        assert_eq!(
            chat_completions_url("http://127.0.0.1:11434/v1/"),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
    }

    #[test]
    fn empty_api_key_omits_authorization() {
        let headers = request_headers(&ai(DEFAULT_AI_ENDPOINT));
        assert!(headers.iter().all(|(k, _)| k != "Authorization"));
    }

    #[test]
    fn api_key_sends_bearer() {
        let mut cfg = ai(DEFAULT_AI_ENDPOINT);
        cfg.api_key = "sk-test".into();
        assert_eq!(
            request_headers(&cfg),
            vec![("Authorization".into(), "Bearer sk-test".into())]
        );
    }

    #[test]
    fn bearer_for_key_presets_and_nothing_for_ollama() {
        let mut a = ai("http://127.0.0.1:11434/v1");
        assert!(request_headers(&a).is_empty());
        a.provider = "openai".into();
        a.api_key = "k".into();
        assert_eq!(
            request_headers(&a),
            vec![("Authorization".to_string(), "Bearer k".to_string())]
        );
        a.provider = "xai".into();
        assert_eq!(request_headers(&a)[0].0, "Authorization");
        a.provider = "anthropic".into();
        let h = request_headers(&a);
        assert!(h.iter().any(|(k, _)| k == "x-api-key"));
        assert!(h.iter().any(|(k, _)| k == "anthropic-version"));
    }

    #[test]
    fn anthropic_preset_headers() {
        let cfg = AiConfig {
            endpoint: crate::config::ANTHROPIC_ENDPOINT.to_string(),
            model: "claude-sonnet-4-5".into(),
            api_key: "sk-ant".into(),
            auto: false,
            provider: "anthropic".into(),
            ..AiConfig::default()
        };
        let headers = request_headers(&cfg);
        assert_eq!(
            headers,
            vec![
                ("x-api-key".into(), "sk-ant".into()),
                ("anthropic-version".into(), ANTHROPIC_VERSION.into()),
            ]
        );
        assert!(!headers.iter().any(|(k, _)| k == "Authorization"));
    }

    #[test]
    fn request_body_sends_the_given_instruction() {
        let v: serde_json::Value = serde_json::from_str(&chat_request_body(
            &ai("http://127.0.0.1:1/v1"),
            "Haiku.",
            "words",
        ))
        .unwrap();
        assert_eq!(v["messages"][0]["content"], "Haiku.");
        assert_eq!(v["messages"][1]["content"], "words");
    }

    #[test]
    fn job_passes_the_instruction_to_the_provider() {
        let body = note_with_transcript("");
        let mut job = CleanupJob::start_with(
            ai(DEFAULT_AI_ENDPOINT),
            "Mine.".into(),
            body,
            |_, instruction, _| {
                assert_eq!(instruction, "Mine.");
                Ok(valid_markdown().to_string())
            },
        );
        let result = loop {
            if let Some(r) = job.try_reap() {
                break r;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert!(result.is_ok());
    }

    #[test]
    fn request_body_is_chat_completions_payload() {
        let body = chat_request_body(
            &ai(DEFAULT_AI_ENDPOINT),
            crate::DEFAULT_INSTRUCTION,
            "buy milk",
        );
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["model"], "test-model");
        assert_eq!(v["temperature"], 0);
        assert_eq!(v["messages"][0]["role"], "system");
        assert_eq!(v["messages"][0]["content"], crate::DEFAULT_INSTRUCTION);
        assert_eq!(v["messages"][1]["role"], "user");
        assert_eq!(v["messages"][1]["content"], "buy milk");
    }

    fn read_http_request(stream: &mut std::net::TcpStream) -> String {
        stream
            .set_read_timeout(Some(Duration::from_millis(50)))
            .ok();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let mut buf = Vec::new();
        let mut tmp = [0u8; 1024];
        loop {
            match stream.read(&mut tmp) {
                Ok(0) => break,
                Ok(n) => buf.extend_from_slice(&tmp[..n]),
                Err(err)
                    if err.kind() == std::io::ErrorKind::WouldBlock
                        || err.kind() == std::io::ErrorKind::TimedOut =>
                {
                    if std::time::Instant::now() >= deadline {
                        break;
                    }
                }
                Err(_) => break,
            }
            if let Some(header_end) = find_double_crlf(&buf) {
                if let Some(len) = content_length(&buf[..header_end]) {
                    if buf.len() >= header_end + len {
                        break;
                    }
                }
            }
        }
        String::from_utf8_lossy(&buf).into_owned()
    }

    fn find_double_crlf(buf: &[u8]) -> Option<usize> {
        buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
    }

    fn content_length(headers: &[u8]) -> Option<usize> {
        let text = String::from_utf8_lossy(headers);
        for line in text.split("\r\n") {
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            if name.eq_ignore_ascii_case("content-length") {
                return value.trim().parse().ok();
            }
        }
        None
    }

    fn spawn_http(status_line: &str, response_body: &str) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let status = status_line.to_string();
        let response_body = response_body.to_string();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let request = read_http_request(&mut stream);
            let resp = format!(
                "{status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response_body}",
                response_body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
            request
        });
        (format!("http://{addr}/v1"), handle)
    }

    /// A 30x is reported, never followed, so the key cannot travel on.
    #[test]
    fn a_redirect_is_not_followed() {
        let elsewhere = TcpListener::bind("127.0.0.1:0").unwrap();
        let target = elsewhere.local_addr().unwrap();
        let (endpoint, handle) = spawn_http(
            &format!(
                "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{target}/v1/chat/completions"
            ),
            "",
        );
        let mut cfg = ai(&endpoint);
        cfg.provider = "anthropic".into();
        cfg.api_key = "sk-secret".into();
        let err = chat_completions(&cfg, crate::DEFAULT_INSTRUCTION, "buy milk")
            .unwrap_err()
            .to_string();
        handle.join().unwrap();
        assert!(err.contains("HTTP 307"), "{err}");
        assert!(err.contains("not followed"), "{err}");
        elsewhere.set_nonblocking(true).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert!(elsewhere.accept().is_err(), "the redirect was followed");
    }

    /// An error body is cut to one short line.
    #[test]
    fn an_error_body_is_relayed_short_and_on_one_line() {
        let body = format!("{{\"error\":\n\"bad key sk-{}\"}}", "x".repeat(5000));
        let (endpoint, handle) = spawn_http("HTTP/1.1 401 Unauthorized", &body);
        let err = chat_completions(&ai(&endpoint), crate::DEFAULT_INSTRUCTION, "t")
            .unwrap_err()
            .to_string();
        handle.join().unwrap();
        assert!(err.starts_with("HTTP 401: {\"error\": \"bad key"), "{err}");
        assert!(!err.contains('\n'));
        assert!(
            err.chars().count() <= ERROR_DETAIL_MAX + 12,
            "{}",
            err.len()
        );
        assert!(err.ends_with('\u{2026}'));
    }

    #[test]
    fn error_detail_flattens_and_strips_control_characters() {
        assert_eq!(error_detail("  a\n\tb\u{1b}[31m  c "), "a b[31m c");
        assert_eq!(error_detail(""), "");
        assert_eq!(
            error_detail(&"é".repeat(300)).chars().count(),
            ERROR_DETAIL_MAX + 1
        );
    }

    #[test]
    fn chat_completions_posts_and_reads_message_content() {
        let markdown = valid_markdown();
        let json = serde_json::json!({
            "choices": [{"message": {"content": markdown}}]
        })
        .to_string();
        let (endpoint, handle) = spawn_http("HTTP/1.1 200 OK", &json);
        let content =
            chat_completions(&ai(&endpoint), crate::DEFAULT_INSTRUCTION, "buy milk").unwrap();
        let request = handle.join().unwrap();
        assert_eq!(content, markdown);
        assert!(request.starts_with("POST /v1/chat/completions"));
        assert!(!request.to_ascii_lowercase().contains("authorization"));
        assert!(request.contains("buy milk"));
    }

    #[test]
    fn resolve_model_asks_endpoint_for_models_when_unset() {
        let json = r#"{"data":[{"id":"deepseek-coder-v2:16b"},{"id":"qwen3:8b"}]}"#;
        let (endpoint, handle) = spawn_http("HTTP/1.1 200 OK", json);
        let cfg = AiConfig {
            model: String::new(),
            ..ai(&endpoint)
        };
        let model = resolve_model(&cfg).unwrap();
        let request = handle.join().unwrap();
        assert_eq!(model, "qwen3:8b");
        assert!(request.starts_with("GET /v1/models"), "{request}");
    }

    #[test]
    fn chat_completions_http_error_is_endpoint_failure() {
        let (endpoint, handle) = spawn_http("HTTP/1.1 503 Service Unavailable", "nope");
        let err =
            chat_completions(&ai(&endpoint), crate::DEFAULT_INSTRUCTION, "buy milk").unwrap_err();
        let _ = handle.join();
        assert!(matches!(err, CleanupError::Endpoint(msg) if msg.contains("503")));
    }

    #[test]
    fn chat_completions_connection_error_is_retryable() {
        let err = chat_completions(
            &ai("http://127.0.0.1:1"),
            crate::DEFAULT_INSTRUCTION,
            "buy milk",
        )
        .unwrap_err();
        assert!(matches!(err, CleanupError::Endpoint(_)));
    }

    #[test]
    fn job_reaps_the_parsed_reply() {
        let mut job = CleanupJob::start_with(
            ai(DEFAULT_AI_ENDPOINT),
            "I.".into(),
            "words".into(),
            |_, _, transcript| {
                assert_eq!(transcript, "words");
                Ok("# T\n\nbody".into())
            },
        );
        let result = loop {
            if let Some(r) = job.try_reap() {
                break r;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert_eq!(
            result.unwrap(),
            crate::AgentReply {
                title: Some("T".into()),
                body: "body".into()
            }
        );
    }
}
