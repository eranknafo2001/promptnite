//! The agent: the model call that turns a player's prompt into a Lua bot.
//!
//! Two wire formats are supported, which covers most providers:
//!
//!   anthropic  the Claude Messages API
//!   openai     the OpenAI Chat Completions API. Many other providers speak it
//!              too; point `OPENAI_BASE_URL` at them.
//!
//! Both are plain HTTP requests, because a module cannot link a vendor's SDK.
//!
//! Scripts are NOT checked here. `write_script` returns whatever Lua the model
//! wrote and the caller decides whether it is valid.

use std::time::Duration;

use serde_json::{Value, json};
use spacetimedb::{
    TimeDuration,
    http::{HttpClient, Request, Timeout},
};

/// The contract between the game and the model. Keep it in sync with
/// `sim/src/lua.rs` (the `state` table) and `sim/src/rules.rs`.
const SYSTEM_PROMPT: &str = include_str!("agent_prompt.md");

const ANTHROPIC_URL: &str = "https://api.anthropic.com/v1/messages";
const ANTHROPIC_VERSION: &str = "2026-10-21";
/// Room for thinking plus a script; bot scripts themselves are short.
const ANTHROPIC_MAX_TOKENS: u32 = 8_000;
const OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
/// How long one request to the model may take. SpacetimeDB allows up to 180 s,
/// but everyone in the room waits on the slowest agent, and a call holds one
/// of the host's procedure slots for as long as it runs.
pub const MODEL_TIMEOUT: Duration = Duration::from_secs(60);
/// How hard the model thinks before it answers. A bot script is short and
/// simple, and at the default effort a reasoning model can think past
/// `MODEL_TIMEOUT`, which fails the player's prompt.
const ANTHROPIC_EFFORT: &str = "low";
const OPENAI_REASONING_EFFORT: &str = "low";

/// Writing a short bot script is a small task and players are waiting on it,
/// so the defaults are each provider's fast, cheap tier.
const DEFAULT_ANTHROPIC_MODEL: &str = "claude-haiku-5-5";
const DEFAULT_OPENAI_MODEL: &str = "gpt-6-luna";

const DECLINED: &str = "The agent declined to write a bot for that prompt.";
const CUT_OFF: &str = "The agent's script was cut off for being too long.";
const TOO_SLOW: &str = "The agent took too long. Try again.";

/// The module's model settings, see `Env` in lib.rs. Unset is empty.
#[derive(Default)]
pub struct Config {
    pub provider: String,
    pub model: String,
    pub anthropic_api_key: String,
    pub openai_api_key: String,
    pub openai_base_url: String,
}

impl Config {
    /// Whether there is a model to ask at all.
    pub fn has_key(&self) -> bool {
        !self.anthropic_api_key.is_empty() || !self.openai_api_key.is_empty()
    }
}

/// A script the game rejected, and why.
pub struct Rejected<'a> {
    pub script: &'a str,
    pub error: &'a str,
}

#[derive(Clone, Copy)]
enum Provider {
    Anthropic,
    OpenAi,
}

/// Ask the model for a script. An error is a message fit to show the player.
pub fn write_script(
    http: &HttpClient,
    config: &Config,
    prompt: &str,
    rejected: Option<&Rejected>,
) -> Result<String, String> {
    let provider = pick_provider(config)?;
    let turns = conversation(prompt, rejected);
    let text = match provider {
        Provider::Anthropic => ask_anthropic(http, config, &turns)?,
        Provider::OpenAi => ask_openai(http, config, &turns)?,
    };
    let script = extract_lua(&text);
    if script.is_empty() {
        return Err("The agent replied without a script.".into());
    }
    Ok(script.to_string())
}

fn pick_provider(config: &Config) -> Result<Provider, String> {
    match config.provider.to_lowercase().as_str() {
        "anthropic" | "claude" => Ok(Provider::Anthropic),
        "openai" => Ok(Provider::OpenAi),
        // Not chosen: use whichever provider has a key.
        "" if !config.anthropic_api_key.is_empty() => Ok(Provider::Anthropic),
        "" if !config.openai_api_key.is_empty() => Ok(Provider::OpenAi),
        "" => Err("The agent has no model API key.".into()),
        other => Err(format!(
            "The agent is misconfigured: unknown provider \"{other}\"."
        )),
    }
}

/// The conversation so far. Nothing is kept between calls, so a retry replays
/// the rejected script and the game's answer to it.
fn conversation(prompt: &str, rejected: Option<&Rejected>) -> Vec<Value> {
    let turn = |role: &str, content: String| json!({ "role": role, "content": content });
    let mut turns = vec![turn(
        "user",
        format!(
            "Here is how the player wants their bot to behave:\n\n<player_prompt>\n{prompt}\n</player_prompt>"
        ),
    )];
    if let Some(rejected) = rejected {
        turns.push(turn(
            "assistant",
            format!("```lua\n{}\n```", rejected.script),
        ));
        turns.push(turn(
            "user",
            format!(
                "The game rejected that script with this error:\n\n{}\n\nPlease send a corrected, complete script.",
                rejected.error
            ),
        ));
    }
    turns
}

fn ask_anthropic(http: &HttpClient, config: &Config, turns: &[Value]) -> Result<String, String> {
    if config.anthropic_api_key.is_empty() {
        return Err("The agent has no Anthropic API key.".into());
    }
    let model = or_default(&config.model, DEFAULT_ANTHROPIC_MODEL);
    let (status, reply) = post(
        http,
        ANTHROPIC_URL,
        &[
            ("x-api-key", &config.anthropic_api_key),
            ("anthropic-version", ANTHROPIC_VERSION),
        ],
        &json!({
            "model": model,
            "max_tokens": ANTHROPIC_MAX_TOKENS,
            "thinking": { "type": "adaptive" },
            "output_config": { "effort": ANTHROPIC_EFFORT },
            "system": SYSTEM_PROMPT.trim_end(),
            "messages": turns,
        }),
    )?;
    if !(200..300).contains(&status) {
        return Err(api_error(status, &reply));
    }
    match reply["stop_reason"].as_str() {
        Some("refusal") => return Err(DECLINED.into()),
        Some("max_tokens") => return Err(CUT_OFF.into()),
        _ => {}
    }
    // Thinking blocks come first; the script is in the text blocks.
    let text = reply["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "text")
        .filter_map(|block| block["text"].as_str())
        .collect();
    Ok(text)
}

fn ask_openai(http: &HttpClient, config: &Config, turns: &[Value]) -> Result<String, String> {
    if config.openai_api_key.is_empty() {
        return Err("The agent has no OpenAI API key.".into());
    }
    let model = or_default(&config.model, DEFAULT_OPENAI_MODEL);
    let base = or_default(&config.openai_base_url, OPENAI_BASE_URL).trim_end_matches('/');
    let url = format!("{base}/chat/completions");
    let bearer = format!("Bearer {}", config.openai_api_key);

    let mut messages = vec![json!({ "role": "system", "content": SYSTEM_PROMPT.trim_end() })];
    messages.extend_from_slice(turns);
    let mut body = json!({
        "model": model,
        "messages": messages,
        "reasoning_effort": OPENAI_REASONING_EFFORT,
    });
    let ask = |body: &Value| post(http, &url, &[("authorization", &bearer)], body);

    let (mut status, mut reply) = ask(&body)?;
    if status == 400 && reply.to_string().contains("reasoning_effort") {
        // A model or service without that setting turns the request down at
        // once, so asking again without it costs next to nothing.
        body.as_object_mut()
            .expect("the body is an object")
            .remove("reasoning_effort");
        (status, reply) = ask(&body)?;
    }
    if !(200..300).contains(&status) {
        return Err(api_error(status, &reply));
    }
    let choice = &reply["choices"][0];
    match choice["finish_reason"].as_str() {
        Some("length") => return Err(CUT_OFF.into()),
        Some("content_filter") => return Err(DECLINED.into()),
        _ => {}
    }
    if choice["message"]["refusal"].is_string() {
        return Err(DECLINED.into());
    }
    Ok(choice["message"]["content"]
        .as_str()
        .unwrap_or_default()
        .to_string())
}

/// POST a JSON body and read a JSON reply: the status and the parsed body,
/// which is `Null` when the reply was not JSON.
fn post(
    http: &HttpClient,
    url: &str,
    headers: &[(&str, &str)],
    body: &Value,
) -> Result<(u16, Value), String> {
    let mut request = Request::builder()
        .uri(url)
        .method("POST")
        .header("content-type", "application/json")
        .extension(Timeout::from(TimeDuration::from(MODEL_TIMEOUT)));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request
        .body(body.to_string())
        .map_err(|err| format!("The agent is misconfigured: {err}"))?;
    let response = http.send(request).map_err(|err| {
        let err = err.to_string();
        // The host hands us the error as text only.
        if err.contains("timed out") || err.contains("timeout") {
            TOO_SLOW.to_string()
        } else {
            // The text names the address that was asked: not for players.
            log::warn!("could not reach the model API: {err}");
            "Could not reach the model API. Try again.".to_string()
        }
    })?;
    let status = response.status().as_u16();
    let reply = serde_json::from_slice(&response.into_body().into_bytes()).unwrap_or(Value::Null);
    Ok((status, reply))
}

/// Both formats report an error as `{ "error": { "message": ... } }`.
fn api_error(status: u16, reply: &Value) -> String {
    let message = reply["error"]["message"]
        .as_str()
        .unwrap_or("unknown error");
    format!("Model API error ({status}): {message}")
}

fn or_default<'a>(value: &'a str, default: &'a str) -> &'a str {
    if value.is_empty() { default } else { value }
}

/// Pull the script out of a ```lua fenced block, tolerating a bare reply.
fn extract_lua(text: &str) -> &str {
    let Some(open) = text.find("```") else {
        return text.trim();
    };
    let rest = &text[open + 3..];
    let rest = rest.strip_prefix("lua").unwrap_or(rest);
    match rest.find("```") {
        Some(close) => rest[..close].trim(),
        None => rest.trim(),
    }
}
