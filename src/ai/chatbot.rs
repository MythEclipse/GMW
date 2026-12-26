use std::time::Duration;

use laravel::ai::{self, Agent, Tools};
use laravel::db;
use laravel::time::ExactDuration;
use serde_json::{Value, json};

use crate::ai::client::{AiClient, TEXT_PROVIDER};
use crate::support::crypto::DataCipher;

pub struct ServerAssistant {
    cipher: DataCipher,
}

impl ServerAssistant {
    pub fn new(cipher: DataCipher) -> Self {
        Self { cipher }
    }
}

#[ai::agent]
impl Agent for ServerAssistant {
    fn instructions(&self) -> String {
        format!(
            "Kamu adalah asisten pengawas server Discord GMW. Jawab singkat, akurat, dan berdasarkan data.\n{}",
            tool_catalog()
        )
    }

    fn tools(&self) -> Tools<Self> {
        ai::tools![get_server_stats, get_top_flagged, search_users, search_messages]
    }
}

pub fn tool_definitions() -> Vec<Value> {
    let tools: Tools<ServerAssistant> = ai::tools![get_server_stats, get_top_flagged, search_users, search_messages];
    tools
        .definitions()
        .into_iter()
        .filter_map(|def| serde_json::to_value(def).ok())
        .map(|def| {
            let function = json!({
                "name": def.get("name"),
                "description": def.get("description"),
                "parameters": def.get("parameters"),
            });
            json!({ "type": "function", "function": function })
        })
        .collect()
}

pub fn tool_catalog() -> String {
    let names: Vec<String> = tool_definitions()
        .into_iter()
        .filter_map(|t| {
            let name = t.pointer("/function/name")?.as_str()?;
            let desc = t.pointer("/function/description")?.as_str()?;
            Some(format!("- {name} → {desc}"))
        })
        .collect();
    format!(
        "TOOLS YANG TERSEDIA (panggil saat user tanya soal data server):\n{}",
        names.join("\n")
    )
}

/// Ambil statistik ringkas server/guild: total pesan, user aktif, jumlah pesan deleted dan clean.
#[ai::tool]
async fn get_server_stats(_agent: &ServerAssistant, guild_id: Option<String>) -> laravel::Result<Value> {
    let _ = guild_id;
    let row = db::query!(
        "SELECT COUNT(*)::int AS total_messages,
                COUNT(DISTINCT user_id)::int AS active_users
         FROM messages WHERE deleted_at IS NULL AND ai_status <> 'skipped'"
    )
    .select_one()
    .await
    .ok()
    .flatten();

    Ok(match row {
        Some(r) => json!({
            "total_messages": r.try_get::<i32>("total_messages").unwrap_or(0),
            "active_users": r.try_get::<i32>("active_users").unwrap_or(0),
        }),
        None => json!({ "error": "failed to query stats" }),
    })
}

/// Ambil pesan yang di-flag AI beserta alasan dan status keputusan.
#[ai::tool]
async fn get_top_flagged(agent: &ServerAssistant, limit: Option<i64>) -> laravel::Result<Value> {
    let limit = limit.unwrap_or(5).clamp(1, 20);
    let rows = db::query!(
        "SELECT m.id, m.username, v.status, v.reason
         FROM verdicts v
         JOIN messages m ON m.id = v.message_id
         WHERE v.status = 'deleted'
           AND m.ai_status <> 'skipped'
         ORDER BY v.created_at DESC
         LIMIT {limit}"
    )
    .select()
    .await
    .unwrap_or_default();

    let items: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            json!({
                "id": r.try_get::<String>("id").unwrap_or_default(),
                "username": r.try_get::<String>("username").unwrap_or_default(),
                "status": r.try_get::<String>("status").unwrap_or_default(),
                "reason": agent.cipher.decrypt_opt(r.try_get("reason").ok().flatten()),
            })
        })
        .collect();
    Ok(json!({ "flagged": items }))
}

/// Cari akun anggota berdasarkan username yang tersimpan pada pesan server.
#[ai::tool]
async fn search_users(
    agent: &ServerAssistant,
    #[validate(min_length = 1)] query: String,
    limit: Option<i64>,
) -> laravel::Result<Value> {
    let _ = agent;
    let pattern = format!("%{}%", query.trim());
    let limit = limit.unwrap_or(5).clamp(1, 20);
    let rows = db::query!(
        "SELECT user_id, MAX(username) AS username, COUNT(*)::int AS message_count
         FROM messages
         WHERE username ILIKE {pattern} AND deleted_at IS NULL AND ai_status <> 'skipped'
         GROUP BY user_id
         ORDER BY message_count DESC
         LIMIT {limit}"
    )
    .select()
    .await
    .unwrap_or_default();

    let items: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            json!({
                "user_id": r.try_get::<String>("user_id").unwrap_or_default(),
                "username": r.try_get::<String>("username").unwrap_or_default(),
                "message_count": r.try_get::<i32>("message_count").unwrap_or(0),
            })
        })
        .collect();
    Ok(json!({ "users": items }))
}

/// Cari pesan berdasarkan kata kunci di isi pesan.
#[ai::tool]
async fn search_messages(
    agent: &ServerAssistant,
    #[validate(min_length = 1)] query: String,
    limit: Option<i64>,
) -> laravel::Result<Value> {
    let cipher = &agent.cipher;
    let q = query.trim();
    let pattern = if cipher.is_enabled() {
        "%".to_string()
    } else {
        format!("%{q}%")
    };
    let limit = limit.unwrap_or(5).clamp(1, 20);
    let is_encrypted = cipher.is_enabled();
    let fetch_limit = if is_encrypted { 500 } else { limit };
    let rows = db::query!(
        "SELECT id, username, COALESCE(edited_content, content) AS content, created_at
         FROM messages
         WHERE deleted_at IS NULL AND ai_status <> 'skipped'
           AND ({is_encrypted} OR COALESCE(edited_content, content) ILIKE {pattern})
         ORDER BY created_at DESC
         LIMIT {fetch_limit}"
    )
    .select()
    .await
    .unwrap_or_default();

    let needle = q.to_lowercase();
    let items: Vec<Value> = rows
        .into_iter()
        .filter_map(|r| {
            let content = cipher.decrypt(&r.try_get::<String>("content").unwrap_or_default());
            if cipher.is_enabled() && !needle.is_empty() && !content.to_lowercase().contains(&needle) {
                return None;
            }
            Some(json!({
                "id": r.try_get::<String>("id").unwrap_or_default(),
                "username": r.try_get::<String>("username").unwrap_or_default(),
                "content": content,
                "created_at": r.try_get::<i64>("created_at").unwrap_or(0),
            }))
        })
        .take(limit as usize)
        .collect();
    Ok(json!({ "messages": items }))
}

pub async fn send_message(
    ai: &AiClient,
    cipher: &DataCipher,
    user_id: &str,
    user_message: &str,
) -> laravel::Result<String> {
    if !ai.is_configured() {
        return Ok("AI_LLM_API_KEY belum dikonfigurasi.".to_string());
    }

    let response = ServerAssistant::new(cipher.clone())
        .prompt(user_message)
        .provider(TEXT_PROVIDER)
        .model(ai.text_model())
        .max_steps(5)
        .max_tokens(800)
        .temperature(0.3)
        .timeout(ExactDuration::from(Duration::from_secs(30)))
        .provider_options(ai.provider_options(TEXT_PROVIDER))
        .await?;
    let final_reply = response.output;

    // Never fall back to plaintext: if the turn cannot be encrypted it is not
    // stored at all, and the failure is visible in the log.
    let (enc_user, enc_reply) = match (cipher.encrypt(user_message), cipher.encrypt(&final_reply)) {
        (Ok(u), Ok(r)) => (u, r),
        (Err(err), _) | (_, Err(err)) => {
            tracing::error!(%err, "Chatbot turn could not be encrypted; skipping persistence");
            return Ok(final_reply);
        }
    };
    if let Err(err) = db::query!(
        "INSERT INTO chatbot_messages (user_id, user_message, bot_response)
         VALUES ({user_id}, {enc_user}, {enc_reply})"
    )
    .insert()
    .await
    {
        // The reply already reached the user; losing this write silently means
        // the conversation history quietly stops growing.
        tracing::error!(%user_id, %err, "Failed to persist chatbot message");
    }

    Ok(final_reply)
}
