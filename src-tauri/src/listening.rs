//! AI 听力工作台（教师端）：TTS 网关请求代理与平台密钥存取。
//!
//! 前端（src/listening/providers.ts）只负责拼各家报文，真正的网络请求在这里代发：
//! - 绕开 WebView 的 CORS 限制；
//! - 按域名白名单限制可访问的主机，避免被当作任意代理；
//! - 全部命令都要求 `page:listening` 权限（只有教师端角色模板持有）。
//!
//! 平台 API 密钥存在系统凭据管理器（keyring）的独立条目 `listening-tts-keys`，
//! 内容为 `{ "<provider>": "<key>" }` 的 JSON，不进 SQLite。

use std::collections::HashMap;
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use keyring::Entry;
use reqwest::blocking::Client;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, State};

use crate::db::AppState;

const SERVICE: &str = "com.studysi.zhiti";
const ACCOUNT: &str = "listening-tts-keys";
const PERMISSION: &str = "page:listening";

/// 允许代理的固定平台域名；Azure 按 region 动态拼，用后缀匹配。
const ALLOWED_HOSTS: &[&str] = &[
    "api.elevenlabs.io",
    "texttospeech.googleapis.com",
    "api.cartesia.ai",
    "api.sws.speechify.com",
];

#[derive(Debug, Deserialize)]
pub struct ListeningHttpPayload {
    pub url: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub body: Option<String>,
}

fn error(message: impl std::fmt::Display) -> String {
    message.to_string()
}

fn entry() -> Result<Entry, String> {
    Entry::new(SERVICE, ACCOUNT).map_err(|err| format!("无法访问系统凭据管理器：{err}"))
}

fn http_client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(90))
        .connect_timeout(Duration::from_secs(15))
        .user_agent("ZhiTi-Desktop Listening/1.0")
        .build()
        .map_err(|err| format!("初始化网络客户端失败：{err}"))
}

/// 校验目标 URL 并取回主机名：
/// - 固定平台与 Azure 必须走 https；
/// - 本地 GPT-SoVITS 只允许回环地址（http 也可以）。
fn allowed_host(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let host = rest
        .split('/')
        .next()?
        .split('?')
        .next()?
        .split(':')
        .next()?
        .to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    if host == "127.0.0.1" || host == "localhost" || host == "::1" {
        return Some(host);
    }
    if scheme != "https" {
        return None;
    }
    let azure = host.ends_with(".tts.speech.microsoft.com");
    if azure || ALLOWED_HOSTS.contains(&host.as_str()) {
        return Some(host);
    }
    None
}

/// TTS 请求代理：POST 到白名单平台，回 `{ status, contentType, bodyBase64 }`。
#[tauri::command(async)]
pub fn listening_http_request(
    app: AppHandle,
    state: State<'_, AppState>,
    payload: ListeningHttpPayload,
) -> Result<Value, String> {
    crate::rbac::require_permission(&app, &state, PERMISSION)?;
    let host = allowed_host(&payload.url)
        .ok_or_else(|| format!("该地址不在听力工作台允许的平台列表内：{}", payload.url))?;
    let mut headers = HeaderMap::new();
    for (name, value) in &payload.headers {
        let key =
            HeaderName::from_bytes(name.as_bytes()).map_err(|_| format!("非法请求头：{name}"))?;
        let val = HeaderValue::from_str(value).map_err(|_| format!("非法请求头取值：{name}"))?;
        headers.insert(key, val);
    }
    let client = http_client()?;
    let mut request = client.post(payload.url.as_str()).headers(headers);
    if let Some(body) = &payload.body {
        request = request.body(body.clone());
    }
    let response = request
        .send()
        .map_err(|err| format!("请求 {host} 失败：{err}"))?;
    let status = response.status().as_u16();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    let bytes = response
        .bytes()
        .map_err(|err| format!("读取 {host} 响应失败：{err}"))?;
    Ok(json!({
        "status": status,
        "contentType": content_type,
        "bodyBase64": B64.encode(&bytes),
    }))
}

/// 读取已保存的听力平台密钥（`{ provider: key }`）。
#[tauri::command(async)]
pub fn listening_keys_get(app: AppHandle, state: State<'_, AppState>) -> Result<Value, String> {
    crate::rbac::require_permission(&app, &state, PERMISSION)?;
    match entry()?.get_password() {
        Ok(raw) => Ok(serde_json::from_str::<Value>(&raw).unwrap_or_else(|_| json!({}))),
        Err(keyring::Error::NoEntry) => Ok(json!({})),
        Err(err) => Err(format!("读取听力平台密钥失败：{err}")),
    }
}

/// 保存听力平台密钥：只保留非空字符串，全部清空时删除凭据条目。
#[tauri::command(async)]
pub fn listening_keys_set(
    app: AppHandle,
    state: State<'_, AppState>,
    keys: Value,
) -> Result<(), String> {
    crate::rbac::require_permission(&app, &state, PERMISSION)?;
    let object = keys
        .as_object()
        .ok_or_else(|| "密钥格式应为 {\"<provider>\": \"<key>\"}".to_string())?;
    let mut cleaned = serde_json::Map::new();
    for (provider, value) in object {
        if let Some(text) = value.as_str() {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                cleaned.insert(provider.clone(), Value::String(trimmed.to_string()));
            }
        }
    }
    let handle = entry()?;
    if cleaned.is_empty() {
        match handle.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(format!("清空听力平台密钥失败：{err}")),
        }
    } else {
        let text = serde_json::to_string(&Value::Object(cleaned)).map_err(error)?;
        handle
            .set_password(&text)
            .map_err(|err| format!("保存听力平台密钥失败：{err}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_whitelisted_platforms_only() {
        assert!(allowed_host("https://api.elevenlabs.io/v1/text-to-speech/x").is_some());
        assert!(allowed_host("https://texttospeech.googleapis.com/v1/text:synthesize").is_some());
        assert!(
            allowed_host("https://eastasia.tts.speech.microsoft.com/cognitiveservices/v1")
                .is_some()
        );
        assert!(allowed_host("https://api.cartesia.ai/tts/bytes").is_some());
        assert!(allowed_host("https://api.sws.speechify.com/v1/audio/speech").is_some());
        assert!(allowed_host("http://127.0.0.1:9880/tts").is_some());
        assert!(allowed_host("https://example.com/steal").is_none());
        assert!(allowed_host("http://api.elevenlabs.io/v1").is_none());
        assert!(allowed_host("https://evil.tts.speech.microsoft.com.attacker.cn/x").is_none());
    }
}
