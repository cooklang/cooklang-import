// This integration test has a process to itself. Other tests set OPENAI_API_KEY.
use cooklang_import::{
    config::ProviderConfig,
    converters::{Converter, OpenAiConverter},
};
use mockito::{Matcher, Server};
use serde_json::json;
use std::env;

#[tokio::test]
async fn env_base_routes_chat_and_keeps_explicit_credentials_paired() {
    let mut server = Server::new_async().await;
    let mock = server
        .mock("POST", "/proxy/v1/chat/completions")
        .match_header("authorization", "Bearer fixture")
        .match_body(Matcher::PartialJson(
            json!({"model":"gpt-6.3-astra","max_tokens":4000}),
        ))
        .with_body(r#"{"choices":[{"message":{"content":"Add @salt"}}]}"#)
        .expect(2)
        .create_async()
        .await;

    env::set_var("OPENAI_API_KEY", "fixture");
    env::set_var("OPENAI_BASE_URL", format!("{}/proxy/v1/", server.url()));
    env::set_var("OPENAI_MODEL", "gpt-6.3-astra");
    let mut config: ProviderConfig = serde_json::from_value(json!({
        "enabled": true, "model":"gpt-6.3-astra", "max_tokens":4000
    }))
    .unwrap();

    for converter in [
        OpenAiConverter::from_env().unwrap(),
        OpenAiConverter::new(&config).unwrap(),
    ] {
        let result = converter.convert("Add salt").await.unwrap();
        assert!(result.content.contains("@salt"));
    }
    mock.assert_async().await;

    config.api_key = Some("separate".into());
    assert!(OpenAiConverter::new(&config).is_err());
    config.base_url = Some(server.url());
    for invalid in [
        "",
        "file:///tmp",
        "https://user@localhost",
        "https://example.com/?q=1",
    ] {
        env::set_var("OPENAI_BASE_URL", invalid);
        assert!(OpenAiConverter::from_env().is_err());
        assert!(OpenAiConverter::new(&config).is_ok());
    }
}
