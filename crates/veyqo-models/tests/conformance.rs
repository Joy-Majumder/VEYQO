//! Conformance tests shared by every model provider.
//!
//! Each provider must follow the same `ModelProvider` contract:
//! - send the model name, prompt, and system text;
//! - return the reply text, model name, and token usage when reported;
//! - report HTTP failures as `HarnessError::Model`.

use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use veyqo_core::{HarnessError, ProviderConfig};
use veyqo_models::{
    AnthropicProvider, FakeModelProvider, GeminiProvider, ModelProvider, ModelRequest,
    OpenAiProvider, provider_env, resolve_provider,
};

async fn spawn_mock(
    status: &'static str,
    body: &'static str,
) -> (String, oneshot::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let (tx, rx) = oneshot::channel();
    tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 1024];
        let mut header_end = None;
        let mut content_length = 0usize;
        loop {
            let count = socket.read(&mut chunk).await.unwrap_or(0);
            if count == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..count]);
            if header_end.is_none()
                && let Some(pos) = buffer.windows(4).position(|w| w == b"\r\n\r\n")
            {
                header_end = Some(pos + 4);
                let headers = String::from_utf8_lossy(&buffer[..pos]).to_ascii_lowercase();
                for line in headers.lines() {
                    if let Some(value) = line.strip_prefix("content-length:") {
                        content_length = value.trim().parse().unwrap_or(0);
                    }
                }
            }
            if let Some(end) = header_end
                && buffer.len() >= end + content_length
            {
                break;
            }
        }
        let _ = tx.send(String::from_utf8_lossy(&buffer).into_owned());
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = socket.write_all(response.as_bytes()).await;
    });
    (format!("http://{addr}/v1"), rx)
}

fn request() -> ModelRequest {
    ModelRequest {
        model: "conformance-model".to_owned(),
        system: Some("be brief".to_owned()),
        prompt: "say hello".to_owned(),
        temperature: Some(0.1),
        max_tokens: Some(64),
        json_response: false,
    }
}

#[tokio::test]
async fn fake_provider_follows_the_contract() {
    let provider = FakeModelProvider::new("fixed reply");
    assert_eq!(provider.name(), "fake");
    let response = provider.generate(request()).await.expect("response");
    assert_eq!(response.text, "fixed reply");
    assert_eq!(response.model, "conformance-model");
    assert!(response.usage.is_none());
}

#[tokio::test]
async fn every_http_provider_returns_text_model_and_usage() {
    let cases = [
        (
            "openai",
            r#"{"model":"m-openai","choices":[{"message":{"content":"hello openai"}}],"usage":{"prompt_tokens":2,"completion_tokens":3,"total_tokens":5}}"#,
            "hello openai",
            "m-openai",
        ),
        (
            "anthropic",
            r#"{"model":"m-anthropic","content":[{"type":"text","text":"hello anthropic"}],"usage":{"input_tokens":2,"output_tokens":3}}"#,
            "hello anthropic",
            "m-anthropic",
        ),
        (
            "gemini",
            r#"{"modelVersion":"m-gemini","candidates":[{"content":{"parts":[{"text":"hello gemini"}]}}],"usageMetadata":{"promptTokenCount":2,"candidatesTokenCount":3,"totalTokenCount":5}}"#,
            "hello gemini",
            "m-gemini",
        ),
    ];

    for (kind, body, expected_text, expected_model) in cases {
        let (base_url, rx) = spawn_mock("200 OK", body).await;
        let provider: Arc<dyn ModelProvider> = match kind {
            "openai" => Arc::new(
                OpenAiProvider::new(kind, base_url, Some("key".to_owned())).expect("provider"),
            ),
            "anthropic" => {
                Arc::new(AnthropicProvider::new(kind, base_url, "key").expect("provider"))
            }
            _ => Arc::new(GeminiProvider::new(kind, base_url, "key").expect("provider")),
        };
        assert_eq!(provider.name(), kind);
        let response = provider.generate(request()).await.expect("response");
        assert_eq!(response.text, expected_text, "text for {kind}");
        assert_eq!(response.model, expected_model, "model for {kind}");
        let usage = response.usage.unwrap_or_else(|| panic!("usage for {kind}"));
        assert_eq!(usage.prompt_tokens, Some(2), "prompt tokens for {kind}");
        assert_eq!(
            usage.completion_tokens,
            Some(3),
            "completion tokens for {kind}"
        );
        assert_eq!(usage.total_tokens, Some(5), "total tokens for {kind}");

        let raw = rx.await.expect("request captured");
        assert!(raw.contains("POST "), "method for {kind}");
        assert!(
            raw.contains("conformance-model"),
            "model in request for {kind}"
        );
        assert!(raw.contains("say hello"), "prompt in request for {kind}");
        assert!(
            raw.contains("be brief"),
            "system text in request for {kind}"
        );
    }
}

#[tokio::test]
async fn every_http_provider_maps_errors_to_model_errors() {
    for kind in ["openai", "anthropic", "gemini"] {
        let (base_url, _rx) = spawn_mock("401 Unauthorized", r#"{"error":"bad key"}"#).await;
        let provider: Arc<dyn ModelProvider> = match kind {
            "openai" => Arc::new(
                OpenAiProvider::new(kind, base_url, Some("key".to_owned())).expect("provider"),
            ),
            "anthropic" => {
                Arc::new(AnthropicProvider::new(kind, base_url, "key").expect("provider"))
            }
            _ => Arc::new(GeminiProvider::new(kind, base_url, "key").expect("provider")),
        };
        let error = match provider.generate(request()).await {
            Ok(_) => panic!("{kind} should reject HTTP 401"),
            Err(error) => error,
        };
        assert!(
            matches!(error, HarnessError::Model(_)),
            "error kind for {kind}"
        );
        assert!(error.to_string().contains("401"), "status text for {kind}");
    }
}

#[test]
fn builtin_provider_kinds_resolve_with_stable_interface() {
    let providers = std::collections::BTreeMap::new();
    for kind in [
        "fake",
        "openai",
        "openrouter",
        "ollama",
        "anthropic",
        "gemini",
    ] {
        let settings = resolve_provider(kind, None, None, &providers)
            .unwrap_or_else(|error| panic!("{kind}: {error}"));
        assert_eq!(settings.kind, kind);
        assert_eq!(settings.name, kind);
    }
    assert!(resolve_provider("openai-compatible", None, None, &providers).is_err());
    let compatible = resolve_provider(
        "openai-compatible",
        Some("https://example.test/v1"),
        Some("EXAMPLE_API_KEY"),
        &providers,
    )
    .expect("compatible provider");
    assert_eq!(compatible.kind, "openai-compatible");
    assert_eq!(compatible.key_vars, vec!["EXAMPLE_API_KEY".to_owned()]);
    assert!(!compatible.optional);

    let mut custom = std::collections::BTreeMap::new();
    custom.insert(
        "my-api".to_owned(),
        ProviderConfig {
            kind: "anthropic".to_owned(),
            base_url: None,
            api_key_env: Some("MY_API_KEY".to_owned()),
        },
    );
    let settings = resolve_provider("my-api", None, None, &custom).expect("named provider");
    assert_eq!(settings.kind, "anthropic");
    assert_eq!(settings.base_url, "https://api.anthropic.com");
    assert_eq!(settings.key_vars, vec!["MY_API_KEY".to_owned()]);

    let env = provider_env("openai", &providers, None);
    assert_eq!(
        env.key_vars,
        vec![
            "VEYQO_OPENAI_API_KEY".to_owned(),
            "OPENAI_API_KEY".to_owned()
        ]
    );
    assert!(!env.optional);
}
