use app::ai::chatbot::{ServerAssistant, tool_catalog, tool_definitions};
use app::ai::client::{AiClient, TEXT_PROVIDER, VISION_PROVIDER};
use app::config::gmw::GmwConfig;
use app::support::crypto::DataCipher;
use laravel::ai::{self, Agent, AnonymousAgent, Reply};
use laravel::testing::prelude::*;
use serde_json::json;

#[laravel::test]
async fn chatbot_agent_runs_tools_through_the_ai_sdk(app: Application) {
    let cfg = (*app.resolve::<GmwConfig>().await).clone();
    let cipher = (*app.resolve::<DataCipher>().await).clone();

    let defs = tool_definitions();
    let names: Vec<&str> = defs
        .iter()
        .filter_map(|def| def.pointer("/function/name").and_then(|v| v.as_str()))
        .collect();
    assert_eq!(
        names,
        vec!["get_server_stats", "get_top_flagged", "search_users", "search_messages"]
    );
    assert!(tool_catalog().contains("get_server_stats"));

    let fake = ai::fake().script::<ServerAssistant>([
        Reply::call("get_server_stats", json!({})),
        Reply::text("Ringkasan siap."),
    ]);

    let response = ServerAssistant::new(cipher)
        .prompt("berapa total pesan?")
        .provider(TEXT_PROVIDER)
        .model(cfg.ai_llm_model.as_str())
        .max_steps(5)
        .max_tokens(800)
        .temperature(0.3)
        .await
        .unwrap();
    assert_eq!(response.output, "Ringkasan siap.");
    fake.assert_tool_called::<ServerAssistant>("get_server_stats");
    fake.assert_prompted::<ServerAssistant>(|prompt| {
        prompt.text() == "berapa total pesan?"
            && prompt.provider == TEXT_PROVIDER
            && prompt.model == cfg.ai_llm_model
            && prompt
                .messages
                .first()
                .is_some_and(|msg| msg.text() == "berapa total pesan?")
    });
    assert!(tool_catalog().contains("get_server_stats"));
}

#[laravel::test]
async fn text_and_vision_prompts_use_the_configured_ai_sdk_providers(app: Application) {
    let cfg = (*app.resolve::<GmwConfig>().await).clone();
    let client = AiClient::from_config(&cfg);
    let fake = ai::fake()
        .reply::<AnonymousAgent<String>>("ok")
        .reply::<AnonymousAgent<String>>("ok");

    let text = client
        .complete_text("system", "user", 128, std::time::Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(text.text, "ok");

    let vision = client
        .complete_vision(
            "system",
            "describe",
            &["data:image/jpeg;base64,/9j/4AAQSkZJRg==".into()],
            std::time::Duration::from_secs(5),
        )
        .await
        .unwrap();
    assert_eq!(vision, "ok");

    let prompts = fake.recorded();
    assert_eq!(prompts.len(), 2);
    assert_eq!(prompts[0].provider, TEXT_PROVIDER);
    assert_eq!(prompts[0].model, cfg.ai_llm_model);
    assert_eq!(prompts[1].provider, VISION_PROVIDER);
    assert_eq!(prompts[1].model, cfg.ai_llm_vision_model);
    assert_eq!(prompts[1].attachments.len(), 1);
}
