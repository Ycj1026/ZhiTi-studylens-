//! StudyLens 能力集成：
//! 1. 共享题库：从 Gitee `Uelm/studylens-shared` 拉取 catalog 与分片，转换为知题题目写入本地 SQLite；
//! 2. 账号：复用 StudyLens 的加密账号库 `Uelm/studylens-auth/app-auth/users.enc`（AES-256-GCM）；
//! 3. 云同步：登录后把知题侧配置/共享题库订阅清单写入 `app-auth/kv/zhiti-<用户名>.json`。
//!
//! 说明：Gitee 的内容接口在境内可直连，是 StudyLens 手机端的主通道；
//! 账号库与共享仓库均为 StudyLens 自己的仓库，沿用其内置只读令牌。

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use reqwest::blocking::Client;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, State};

use crate::db::{self, AppState};

const GITEE_TOKEN: &str = "fc2998e57799ddceaf1cd2fc5534b0d4";
const SHARED_REPO: &str = "Uelm/studylens-shared";
const AUTH_REPO: &str = "Uelm/studylens-auth";
const BRANCH: &str = "main";
const CATALOG_PATH: &str = "bank_chunks/catalog.json";
const USERS_PATH: &str = "app-auth/users.enc";
/// StudyLens AuthGen 账号库口令（只用于解出账号列表与写入同步数据）。
const AUTH_PASS: &str = "StudyLens-AuthDist-2026#v1";

const SETTING_ACCOUNT: &str = "studylens_account";
const SETTING_SUBJECTS: &str = "studylens_shared_subjects";
const MAP_TABLE: &str = "studylens_shared_map";

const PROGRESS_EVENT: &str = "studylens-progress";

fn error(message: impl std::fmt::Display) -> String {
    message.to_string()
}

const PATH_SEGMENTS: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

fn seg(value: &str) -> String {
    utf8_percent_encode(value, PATH_SEGMENTS).to_string()
}

pub(crate) fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub(crate) fn now_iso() -> String {
    let seconds = now_epoch();
    let days = seconds.div_euclid(86_400);
    let rem = seconds.rem_euclid(86_400);
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // Howard Hinnant 的 civil_from_days 算法：把 Unix 天数换成公历年月日
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mth = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if mth <= 2 { y + 1 } else { y };
    format!("{year:04}-{mth:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

fn http() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(40))
        .connect_timeout(Duration::from_secs(15))
        .user_agent("ZhiTi-Desktop StudyLens/1.0")
        .build()
        .map_err(|e| format!("初始化网络客户端失败：{e}"))
}

fn gitee_url(repo: &str, path: &str) -> String {
    let encoded = path.split('/').map(seg).collect::<Vec<_>>().join("/");
    format!(
        "https://gitee.com/api/v5/repos/{repo}/contents/{encoded}?access_token={GITEE_TOKEN}&ref={BRANCH}"
    )
}

fn brief(text: &str) -> String {
    let trimmed = text.replace(['\n', '\r'], " ");
    if trimmed.chars().count() <= 160 {
        trimmed
    } else {
        trimmed.chars().take(160).collect::<String>() + "…"
    }
}

/// 读取 Gitee 仓库文件：返回 (文本, sha)；文件不存在（Gitee 返回 []）时返回 None。
fn gitee_get(client: &Client, repo: &str, path: &str) -> Result<Option<(String, String)>, String> {
    let resp = client
        .get(gitee_url(repo, path))
        .send()
        .map_err(|e| format!("无法连接 Gitee：{e}"))?;
    let status = resp.status();
    let text = resp.text().map_err(error)?;
    if !status.is_success() {
        return Err(format!("Gitee 返回 HTTP {status}：{}", brief(&text)));
    }
    let body: Value =
        serde_json::from_str(&text).map_err(|_| "Gitee 响应不是合法 JSON".to_string())?;
    if body.is_array() {
        return Ok(None);
    }
    if !body.is_object() {
        return Err("Gitee 响应结构异常".to_string());
    }
    let encoding = body.get("encoding").and_then(Value::as_str).unwrap_or("");
    let content = body.get("content").and_then(Value::as_str).unwrap_or("");
    let sha = body
        .get("sha")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if encoding == "none" || content.trim().is_empty() {
        // 超过 10MB 的大文件 Gitee API 不返回内容，退到 download_url
        if let Some(url) = body.get("download_url").and_then(Value::as_str) {
            if !url.is_empty() {
                let r2 = client
                    .get(url)
                    .send()
                    .map_err(|e| format!("下载文件失败：{e}"))?;
                if !r2.status().is_success() {
                    return Err(format!("下载文件返回 HTTP {}", r2.status()));
                }
                return Ok(Some((r2.text().map_err(error)?, sha)));
            }
        }
        return Err(format!("{path} 内容为空或超过 Gitee 接口限制"));
    }
    let cleaned: String = content.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = B64
        .decode(cleaned)
        .map_err(|e| format!("解码 {path} 失败：{e}"))?;
    let decoded = String::from_utf8(bytes).map_err(|e| format!("{path} 不是 UTF-8 文本：{e}"))?;
    Ok(Some((decoded, sha)))
}

fn gitee_put(
    client: &Client,
    repo: &str,
    path: &str,
    text: &str,
    message: &str,
) -> Result<(), String> {
    let existing = gitee_get(client, repo, path)
        .ok()
        .flatten()
        .map(|(_, sha)| sha);
    let mut body = json!({
        "message": message,
        "content": B64.encode(text.as_bytes()),
        "branch": BRANCH,
    });
    if let Some(sha) = existing {
        body["sha"] = json!(sha);
        let resp = client
            .put(gitee_url(repo, path))
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .map_err(|e| format!("写入 Gitee 失败：{e}"))?;
        if !resp.status().is_success() {
            let status = resp.status();
            return Err(format!(
                "写入 Gitee 返回 HTTP {status}：{}",
                brief(&resp.text().unwrap_or_default())
            ));
        }
    } else {
        let resp = client
            .post(gitee_url(repo, path))
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .map_err(|e| format!("写入 Gitee 失败：{e}"))?;
        if !resp.status().is_success() {
            let status = resp.status();
            return Err(format!(
                "写入 Gitee 返回 HTTP {status}：{}",
                brief(&resp.text().unwrap_or_default())
            ));
        }
    }
    Ok(())
}

fn emit_progress(app: &AppHandle, stage: &str, current: usize, total: usize, message: &str) {
    let _ = app.emit(
        PROGRESS_EVENT,
        json!({
            "stage": stage,
            "current": current,
            "total": total,
            "message": message,
        }),
    );
}

// ---------------------------------------------------------------------------
// 共享题库
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct SharedImportResult {
    pub paper_id: i64,
    pub imported: i64,
    pub updated: i64,
    pub skipped: i64,
    pub total: i64,
}

/// 拉取共享题库目录（catalog.json），原样返回给前端筛选年段/科目。
#[tauri::command(async)]
pub fn studylens_catalog() -> Result<Value, String> {
    let client = http()?;
    let (text, _) = gitee_get(&client, SHARED_REPO, CATALOG_PATH)?
        .ok_or_else(|| "共享题库目录不存在".to_string())?;
    let catalog: Value =
        serde_json::from_str(&text).map_err(|e| format!("共享题库目录格式异常：{e}"))?;
    if catalog.get("chunks").and_then(Value::as_array).is_none() {
        return Err("共享题库目录缺少 chunks".to_string());
    }
    Ok(catalog)
}

#[derive(Debug)]
struct SharedQuestion {
    key: String,
    text: String,
    answer: String,
    analysis: String,
    difficulty: i64,
    question_type: String,
    knowledge: Vec<String>,
    content: String,
}

fn content_doc(text: &str) -> String {
    let paragraphs: Vec<Value> = text
        .replace("\r\n", "\n")
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| json!({"type": "paragraph", "content": [{"type": "text", "text": line}]}))
        .collect();
    json!({"type": "doc", "content": paragraphs}).to_string()
}

fn map_type(ma_tp: Option<i64>, _has_options: bool) -> &'static str {
    match ma_tp {
        Some(1) => "单选题",
        Some(2) => "填空题",
        Some(3) => "解答题",
        Some(4) => "判断题",
        _ => "其他",
    }
}

/// StudyLens 题库条目（T1/T2/T6/T7/Ma/MaTp/o/As/Ana/ID）→ 知题题目字段。
fn convert_item(item: &Value) -> Option<SharedQuestion> {
    let stem = item.get("Ma").and_then(Value::as_str).unwrap_or("").trim();
    if stem.is_empty() {
        return None;
    }
    let options: Vec<String> = item
        .get("o")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let answer = item
        .get("As")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let analysis = item
        .get("Ana")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let knowledge: Vec<String> = item
        .get("T6")
        .and_then(Value::as_array)
        .map(|list| {
            let mut out = Vec::new();
            for value in list {
                let name = value.as_str().unwrap_or("").trim();
                if !name.is_empty() && !out.iter().any(|existing| existing == name) {
                    out.push(name.to_string());
                }
            }
            out
        })
        .unwrap_or_default();
    let ma_tp = item.get("MaTp").and_then(Value::as_i64);
    let difficulty = item
        .get("T7")
        .and_then(Value::as_i64)
        .filter(|level| (1..=4).contains(level))
        .unwrap_or(1);

    let mut lines = vec![stem.to_string()];
    lines.extend(options.iter().cloned());
    let text = lines.join("\n");

    // 内容指纹用于去重/增量更新（题库里 ID 可能跨分片重复，不能只靠 ID）
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    let key: String = hasher
        .finalize()
        .iter()
        .take(12)
        .map(|byte| format!("{byte:02x}"))
        .collect();

    Some(SharedQuestion {
        key,
        content: content_doc(&text),
        question_type: map_type(ma_tp, !options.is_empty()).to_string(),
        text,
        answer,
        analysis,
        difficulty,
        knowledge,
    })
}

pub(crate) fn get_setting(conn: &Connection, key: &str) -> Option<Value> {
    conn.query_row(
        "SELECT value FROM settings WHERE key = ?1",
        params![key],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
    .and_then(|text| serde_json::from_str(&text).ok())
}

pub(crate) fn put_setting(conn: &Connection, key: &str, value: &Value) -> Result<(), String> {
    let text = serde_json::to_string(value).map_err(error)?;
    conn.execute(
        "INSERT INTO settings(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, text],
    )
    .map_err(error)?;
    Ok(())
}

fn ensure_map_table(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS {MAP_TABLE} (
            subject_key TEXT NOT NULL,
            external_key TEXT NOT NULL,
            question_id INTEGER NOT NULL,
            PRIMARY KEY (subject_key, external_key)
        );"
    ))
    .map_err(error)
}

fn subject_key(grade: &str, subject: &str) -> String {
    format!("{grade}|{subject}")
}

/// 下载并导入某个年段+科目的全部共享题库分片。
/// 重复调用即「增量同步」：按题目内容指纹更新已有题目，不重复插入。
#[tauri::command(async)]
pub fn studylens_import_shared(
    app: AppHandle,
    state: State<'_, AppState>,
    grade: String,
    subject: String,
) -> Result<SharedImportResult, String> {
    crate::rbac::require_permission(&app, &state, "content:import")?;
    let grade = grade.trim().to_string();
    let subject = subject.trim().to_string();
    if grade.is_empty() || subject.is_empty() {
        return Err("缺少年段或科目".to_string());
    }
    let client = http()?;
    emit_progress(&app, "catalog", 0, 1, "读取共享题库目录…");
    let (catalog_text, _) = gitee_get(&client, SHARED_REPO, CATALOG_PATH)?
        .ok_or_else(|| "共享题库目录不存在".to_string())?;
    let catalog: Value =
        serde_json::from_str(&catalog_text).map_err(|e| format!("共享题库目录格式异常：{e}"))?;
    let chunks: Vec<String> = catalog
        .get("chunks")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter(|chunk| {
                    chunk.get("grade").and_then(Value::as_str) == Some(grade.as_str())
                        && chunk.get("subject").and_then(Value::as_str) == Some(subject.as_str())
                })
                .filter_map(|chunk| chunk.get("path").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if chunks.is_empty() {
        return Err(format!("共享题库里没有 {grade} · {subject} 的分片"));
    }

    let total_chunks = chunks.len();
    let mut questions: Vec<SharedQuestion> = Vec::new();
    let mut skipped: i64 = 0;
    let mut seen_keys = std::collections::HashSet::new();
    for (index, path) in chunks.iter().enumerate() {
        emit_progress(
            &app,
            "download",
            index,
            total_chunks,
            &format!("下载 {subject} 分片 {}/{total_chunks}", index + 1),
        );
        let full = format!("bank_chunks/{path}");
        let (text, _) =
            gitee_get(&client, SHARED_REPO, &full)?.ok_or_else(|| format!("分片不存在：{path}"))?;
        let data: Value =
            serde_json::from_str(&text).map_err(|e| format!("分片 {path} 解析失败：{e}"))?;
        let items = data
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for item in &items {
            match convert_item(item) {
                Some(question) => {
                    if seen_keys.insert(question.key.clone()) {
                        questions.push(question);
                    }
                }
                None => skipped += 1,
            }
        }
    }
    let total = questions.len() as i64;
    emit_progress(&app, "import", 0, questions.len(), "写入知题题库…");

    let key = subject_key(&grade, &subject);
    let mut guard = db::lock_mut(&state)?;
    let conn = db::connection_mut(&mut guard)?;
    ensure_map_table(conn)?;
    let tx = conn.transaction().map_err(error)?;

    let mut meta = get_setting(&tx, SETTING_SUBJECTS)
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let mut paper_id = meta
        .get(&key)
        .and_then(|entry| entry.get("paper_id"))
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let paper_exists: bool = if paper_id > 0 {
        tx.query_row(
            "SELECT 1 FROM papers WHERE id = ?1",
            params![paper_id],
            |_| Ok(true),
        )
        .optional()
        .map_err(error)?
        .unwrap_or(false)
    } else {
        false
    };
    if !paper_exists {
        tx.execute(
            "INSERT INTO papers(title, year, subject, grade, created_at, page_count, source_name, source_type)
             VALUES (?1, 0, ?2, ?3, ?4, 0, ?5, 'pdf')",
            params![
                format!("StudyLens 共享题库 · {grade} · {subject}"),
                subject,
                grade,
                now_iso(),
                "StudyLens 共享题库"
            ],
        )
        .map_err(error)?;
        paper_id = tx.last_insert_rowid();
    }

    let mut order: i64 = tx
        .query_row(
            "SELECT COALESCE(MAX(\"order\"), 0) FROM questions WHERE paper_id = ?1",
            params![paper_id],
            |row| row.get(0),
        )
        .map_err(error)?;

    let mut imported = 0i64;
    let mut updated = 0i64;
    for (index, question) in questions.iter().enumerate() {
        if index % 200 == 0 {
            emit_progress(
                &app,
                "import",
                index,
                questions.len(),
                &format!("写入题目 {}/{}", index + 1, questions.len()),
            );
        }
        let knowledge = serde_json::to_string(&question.knowledge).map_err(error)?;
        let existing: Option<i64> = tx
            .query_row(
                &format!(
                    "SELECT m.question_id FROM {MAP_TABLE} m
                     JOIN questions q ON q.id = m.question_id
                     WHERE m.subject_key = ?1 AND m.external_key = ?2"
                ),
                params![key, question.key],
                |row| row.get(0),
            )
            .optional()
            .map_err(error)?;
        if let Some(question_id) = existing {
            tx.execute(
                "UPDATE questions SET text = ?1, answer = ?2, difficulty = ?3, question_type = ?4,
                 knowledge = ?5, analysis = ?6, content = ?7, has_content = 1 WHERE id = ?8",
                params![
                    question.text,
                    question.answer,
                    question.difficulty,
                    question.question_type,
                    knowledge,
                    question.analysis,
                    question.content,
                    question_id
                ],
            )
            .map_err(error)?;
            updated += 1;
        } else {
            order += 1;
            tx.execute(
                "INSERT INTO questions(paper_id, regions, text, answer, answer_blocks, difficulty,
                 question_type, created_at, \"order\", knowledge, analysis, content, has_content,
                 image_key, answer_image_key)
                 VALUES (?1, '[]', ?2, ?3, NULL, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 1, NULL, NULL)",
                params![
                    paper_id,
                    question.text,
                    question.answer,
                    question.difficulty,
                    question.question_type,
                    now_iso(),
                    order,
                    knowledge,
                    question.analysis,
                    question.content
                ],
            )
            .map_err(error)?;
            let question_id = tx.last_insert_rowid();
            tx.execute(
                &format!(
                    "INSERT INTO {MAP_TABLE}(subject_key, external_key, question_id)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(subject_key, external_key) DO UPDATE SET question_id = excluded.question_id"
                ),
                params![key, question.key, question_id],
            )
            .map_err(error)?;
            imported += 1;
        }
    }

    meta.insert(
        key.clone(),
        json!({
            "grade": grade,
            "subject": subject,
            "paper_id": paper_id,
            "count": total,
            "imported": imported,
            "updated": updated,
            "updated_at": now_iso(),
        }),
    );
    put_setting(&tx, SETTING_SUBJECTS, &Value::Object(meta))?;
    tx.commit().map_err(error)?;
    drop(guard);

    emit_progress(&app, "done", questions.len(), questions.len(), "导入完成");
    Ok(SharedImportResult {
        paper_id,
        imported,
        updated,
        skipped,
        total,
    })
}

/// 移除某个年段+科目的共享题库导入（连同题目与映射）。
#[tauri::command(async)]
pub fn studylens_remove_shared(
    app: AppHandle,
    state: State<'_, AppState>,
    grade: String,
    subject: String,
) -> Result<(), String> {
    crate::rbac::require_permission(&app, &state, "content:delete")?;
    let key = subject_key(grade.trim(), subject.trim());
    let mut guard = db::lock_mut(&state)?;
    let conn = db::connection_mut(&mut guard)?;
    ensure_map_table(conn)?;
    let tx = conn.transaction().map_err(error)?;
    let mut meta = get_setting(&tx, SETTING_SUBJECTS)
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let entry = meta.remove(&key);
    if let Some(entry) = entry {
        if let Some(paper_id) = entry.get("paper_id").and_then(Value::as_i64) {
            // questions.paper_id 外键 ON DELETE CASCADE
            tx.execute("DELETE FROM papers WHERE id = ?1", params![paper_id])
                .map_err(error)?;
        }
        tx.execute(
            &format!("DELETE FROM {MAP_TABLE} WHERE subject_key = ?1"),
            params![key],
        )
        .map_err(error)?;
        put_setting(&tx, SETTING_SUBJECTS, &Value::Object(meta))?;
    }
    tx.commit().map_err(error)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// StudyLens 账号（复用 users.enc）
// ---------------------------------------------------------------------------

fn decrypt_users(text: &str) -> Result<Vec<Value>, String> {
    let envelope: Value = serde_json::from_str(text).map_err(|e| format!("账号库格式异常：{e}"))?;
    let iv = envelope
        .get("iv")
        .and_then(Value::as_str)
        .ok_or_else(|| "账号库缺少 iv".to_string())?;
    let ct = envelope
        .get("ct")
        .and_then(Value::as_str)
        .ok_or_else(|| "账号库缺少密文".to_string())?;
    let iv_bytes = B64.decode(iv).map_err(|e| format!("iv 解码失败：{e}"))?;
    let ct_bytes = B64.decode(ct).map_err(|e| format!("密文解码失败：{e}"))?;
    let key = Sha256::digest(AUTH_PASS.as_bytes());
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| format!("密钥初始化失败：{e}"))?;
    if iv_bytes.len() != 12 {
        return Err("账号库 iv 长度异常".to_string());
    }
    let plain = cipher
        .decrypt(Nonce::from_slice(&iv_bytes), ct_bytes.as_slice())
        .map_err(|_| "账号库解密失败".to_string())?;
    let rows: Value = serde_json::from_slice(&plain).map_err(|e| format!("账号库内容异常：{e}"))?;
    Ok(rows.as_array().cloned().unwrap_or_default())
}

fn password_hash(password: &str) -> String {
    let digest = Sha256::digest(format!("sl-auth:{password}").as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(Debug, Serialize)]
pub struct LoginResult {
    pub username: String,
    /// 规范化角色：USER / TEACHER / ADMIN / SUPER_ADMIN
    pub role: String,
    pub permissions: Option<Vec<String>>,
    pub effective_permissions: Vec<String>,
    pub accessible_pages: Vec<String>,
    pub workspace: String,
    pub session_expires_at: i64,
}

/// 读取账号库（返回密文与 sha，供写入时做乐观锁）。
fn fetch_users(client: &Client) -> Result<(String, String, Vec<Value>), String> {
    let (text, sha) = gitee_get(client, AUTH_REPO, USERS_PATH)?
        .ok_or_else(|| "StudyLens 账号库暂不可用".to_string())?;
    let rows = decrypt_users(&text)?;
    Ok((text, sha, rows))
}

/// 使用 AES-256-GCM 重新加密账号库并原子写回（携带原 sha 防止并发覆盖）。
fn write_users(client: &Client, sha: &str, rows: &[Value], message: &str) -> Result<(), String> {
    let key = Sha256::digest(AUTH_PASS.as_bytes());
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| format!("密钥初始化失败：{e}"))?;
    let uuid_bytes = uuid::Uuid::new_v4().into_bytes();
    let mut nonce_bytes = [0u8; 12];
    nonce_bytes.copy_from_slice(&uuid_bytes[..12]);
    let plain = serde_json::to_vec(rows).map_err(error)?;
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), plain.as_slice())
        .map_err(|_| "账号库加密失败".to_string())?;
    let envelope = json!({
        "v": 2,
        "alg": "AES-256-GCM",
        "iv": B64.encode(nonce_bytes),
        "ct": B64.encode(ct),
    });
    let resp = client
        .put(gitee_url(AUTH_REPO, USERS_PATH))
        .header("Content-Type", "application/json")
        .body(
            json!({
                "message": message,
                "content": B64.encode(envelope.to_string().as_bytes()),
                "sha": sha,
                "branch": BRANCH,
            })
            .to_string(),
        )
        .send()
        .map_err(|e| format!("写入账号库失败：{e}"))?;
    if !resp.status().is_success() {
        let status = resp.status();
        return Err(format!(
            "写入账号库返回 HTTP {status}：{}",
            brief(&resp.text().unwrap_or_default())
        ));
    }
    Ok(())
}

/// 在线权威校验：敏感操作必须回查账号库，确认账号仍活跃、tokenVersion 未变且具备权限。
fn require_online_permission(
    conn: &Connection,
    client: &Client,
    codes: &[&str],
) -> Result<(Vec<Value>, String, usize), String> {
    let snapshot = crate::rbac::active_snapshot(conn)?;
    let (_, _, rows) = fetch_users(client)?;
    let Some(pos) = rows
        .iter()
        .position(|row| row.get("username").and_then(Value::as_str) == Some(snapshot.username.as_str()))
    else {
        return Err("账号已从 StudyLens 账号库移除，登录已失效".to_string());
    };
    let account = &rows[pos];
    if account.get("status").and_then(Value::as_str).unwrap_or("active") != "active" {
        return Err("账号已停用，无法执行该操作".to_string());
    }
    let version = account
        .get("tokenVersion")
        .and_then(Value::as_i64)
        .unwrap_or(1);
    if version != snapshot.token_version {
        return Err("账号权限已变更，请重新登录后重试".to_string());
    }
    let role = crate::rbac::normalize_role(account.get("role").and_then(Value::as_str));
    let explicit = account
        .get("permissions")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>());
    let templates = crate::rbac::load_role_templates(conn);
    let perms = crate::rbac::resolve_effective_permissions(&role, explicit.as_ref(), &templates);
    for code in codes {
        if !crate::rbac::has_permission(&perms, code) {
            return Err(format!("权限不足：在线账号缺少 {code} 权限"));
        }
    }
    Ok((rows, snapshot.username, pos))
}

/// 分权登录：校验账号状态、失败锁定、密码哈希，然后签发可撤销会话与权限快照。
#[tauri::command(async)]
pub fn studylens_login(
    app: AppHandle,
    state: State<'_, AppState>,
    username: String,
    password: String,
) -> Result<LoginResult, String> {
    db::ensure_ready(&app, &state)?;
    let username = username.trim().to_string();
    if username.is_empty() || password.is_empty() {
        return Err("请输入用户名和密码".to_string());
    }
    {
        let guard = db::lock_mut(&state)?;
        let conn = db::connection_ref(&guard)?;
        crate::rbac::check_login_lock(conn, &username)?;
    }
    let client = http()?;
    let (_, _, rows) = fetch_users(&client)?;
    let expected = password_hash(&password);
    let Some(account) = rows.iter().find(|row| {
        row.get("username").and_then(Value::as_str) == Some(username.as_str())
            && row.get("pwhash").and_then(Value::as_str) == Some(expected.as_str())
    }) else {
        let guard = db::lock_mut(&state)?;
        let conn = db::connection_ref(&guard)?;
        crate::rbac::record_login_failure(conn, &username)?;
        return Err("StudyLens 用户名或密码错误".to_string());
    };
    let status = account.get("status").and_then(Value::as_str).unwrap_or("active");
    if status != "active" {
        return Err("该账号当前不可用，请联系管理员".to_string());
    }
    let role = crate::rbac::normalize_role(account.get("role").and_then(Value::as_str));
    let permissions = account
        .get("permissions")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>());
    let token_version = account.get("tokenVersion").and_then(Value::as_i64).unwrap_or(1);

    let guard = db::lock_mut(&state)?;
    let conn = db::connection_ref(&guard)?;
    let templates = crate::rbac::load_role_templates(conn);
    let effective = crate::rbac::resolve_effective_permissions(&role, permissions.as_ref(), &templates);
    let workspace = crate::rbac::workspace_for(&effective).to_string();
    crate::rbac::revoke_snapshot(conn)?;
    crate::rbac::clear_login_failure(conn, &username)?;
    let snapshot = crate::rbac::create_session(conn, &username, &role, permissions.clone(), token_version)?;
    put_setting(
        conn,
        SETTING_ACCOUNT,
        &json!({"username": username, "role": role, "logged_in_at": now_iso()}),
    )?;
    db::set_role_binding(conn, &username, &workspace)?;
    Ok(LoginResult {
        username,
        role,
        permissions,
        effective_permissions: crate::rbac::expand_effective_permissions(&effective),
        accessible_pages: crate::rbac::accessible_pages(&effective),
        workspace,
        session_expires_at: snapshot.expires_at,
    })
}

/// 读取当前账号的角色、有效权限与工作台入口。
#[tauri::command(async)]
pub fn role_current(app: AppHandle, state: State<'_, AppState>) -> Result<crate::rbac::AuthState, String> {
    db::ensure_ready(&app, &state)?;
    let guard = db::lock_mut(&state)?;
    let conn = db::connection_ref(&guard)?;
    Ok(crate::rbac::current_auth_state(conn))
}

/// 兼容旧别名的权限状态查询。
#[tauri::command(async)]
pub fn auth_state(app: AppHandle, state: State<'_, AppState>) -> Result<crate::rbac::AuthState, String> {
    role_current(app, state)
}

/// 切换工作台视图。只允许在账号已有权限范围内切换，视图不改变任何权限。
#[tauri::command(async)]
pub fn role_switch(
    app: AppHandle,
    state: State<'_, AppState>,
    target_role: String,
) -> Result<crate::rbac::AuthState, String> {
    db::ensure_ready(&app, &state)?;
    let guard = db::lock_mut(&state)?;
    let conn = db::connection_ref(&guard)?;
    crate::rbac::validate_workspace_switch(conn, &target_role)
}

#[tauri::command(async)]
pub fn studylens_logout(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    db::ensure_ready(&app, &state)?;
    let guard = db::lock_mut(&state)?;
    let conn = db::connection_ref(&guard)?;
    let username = current_account(conn);
    crate::rbac::revoke_snapshot(conn)?;
    conn.execute(
        "DELETE FROM settings WHERE key = ?1",
        params![SETTING_ACCOUNT],
    )
    .map_err(error)?;
    if let Some(username) = username {
        conn.execute(
            "DELETE FROM role_bindings WHERE username = ?1",
            params![username],
        )
        .map_err(error)?;
    }
    Ok(())
}

/// 权限目录与角色模板（供设置页权限矩阵渲染）。
#[tauri::command(async)]
pub fn auth_catalog(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    db::ensure_ready(&app, &state)?;
    let guard = db::lock_mut(&state)?;
    let conn = db::connection_ref(&guard)?;
    Ok(json!({
        "codes": crate::rbac::PERMISSION_CODES,
        "roles": crate::rbac::ROLE_ORDER,
        "protected": crate::rbac::PROTECTED_PRIV_CODES,
        "templates": crate::rbac::load_role_templates(conn),
        "pages": crate::rbac::PAGE_IDS,
    }))
}

#[tauri::command(async)]
pub fn auth_role_templates_get(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    db::ensure_ready(&app, &state)?;
    let guard = db::lock_mut(&state)?;
    let conn = db::connection_ref(&guard)?;
    crate::rbac::require_permission_conn(conn, crate::rbac::PRIV_ROLE_TEMPLATE)?;
    Ok(json!({"templates": crate::rbac::load_role_templates(conn)}))
}

#[tauri::command(async)]
pub fn auth_role_templates_set(
    app: AppHandle,
    state: State<'_, AppState>,
    templates: Value,
) -> Result<Value, String> {
    db::ensure_ready(&app, &state)?;
    {
        let guard = db::lock_mut(&state)?;
        let conn = db::connection_ref(&guard)?;
        crate::rbac::require_permission_conn(conn, crate::rbac::PRIV_ROLE_TEMPLATE)?;
    }
    let client = http()?;
    let next = {
        let guard = db::lock_mut(&state)?;
        let conn = db::connection_ref(&guard)?;
        let (rows, operator, _) =
            require_online_permission(conn, &client, &[crate::rbac::PRIV_ROLE_TEMPLATE])?;
        let validated = crate::rbac::validate_role_templates(&templates)?;
        let holders_before = crate::rbac::holders_from_rows(&rows);
        let holders_after: Vec<crate::rbac::PermissionHolder> = holders_before
            .iter()
            .map(|row| crate::rbac::PermissionHolder {
                username: row.username.clone(),
                role: row.role.clone(),
                permissions: row.permissions.clone(),
                status: row.status.clone(),
            })
            .collect();
        crate::rbac::check_protected_holders(&holders_before, &holders_after, &validated, &operator)?;
        validated
    };
    let guard = db::lock_mut(&state)?;
    let conn = db::connection_ref(&guard)?;
    let serialized = serde_json::to_value(&next).map_err(|e| e.to_string())?;
    put_setting(conn, "rbac_role_templates", &serialized)?;
    Ok(serialized)
}

/// 账号列表（不含密码哈希），需 users:read 权限。
#[tauri::command(async)]
pub fn auth_users_list(app: AppHandle, state: State<'_, AppState>) -> Result<Vec<Value>, String> {
    db::ensure_ready(&app, &state)?;
    let client = http()?;
    let guard = db::lock_mut(&state)?;
    let conn = db::connection_ref(&guard)?;
    let (rows, _, _) = require_online_permission(conn, &client, &["users:read"])?;
    Ok(rows.iter().map(crate::rbac::sanitize_account).collect())
}

/// 全权用户调整账号角色或显式权限码；禁止授予 SUPER_ADMIN，并保护站点级能力最后持有者。
#[tauri::command(async)]
pub fn auth_user_permissions_set(
    app: AppHandle,
    state: State<'_, AppState>,
    username: String,
    role: Option<String>,
    permissions: Option<Vec<String>>,
) -> Result<Value, String> {
    db::ensure_ready(&app, &state)?;
    let username = username.trim().to_string();
    let client = http()?;
    let (mut rows, operator, target_pos) = {
        let guard = db::lock_mut(&state)?;
        let conn = db::connection_ref(&guard)?;
        let codes: &[&str] = if role.is_some() {
            &[crate::rbac::PRIV_GRANT, "users:assign-role"]
        } else {
            &[crate::rbac::PRIV_GRANT]
        };
        require_online_permission(conn, &client, codes)?
    };
    let templates = {
        let guard = db::lock_mut(&state)?;
        let conn = db::connection_ref(&guard)?;
        crate::rbac::load_role_templates(conn)
    };
    let operator_row = rows
        .iter()
        .find(|row| row.get("username").and_then(Value::as_str) == Some(operator.as_str()))
        .ok_or_else(|| "操作者账号不存在".to_string())?;
    let operator_role = crate::rbac::normalize_role(operator_row.get("role").and_then(Value::as_str));
    let operator_explicit = operator_row
        .get("permissions")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>());
    let operator_perms =
        crate::rbac::resolve_effective_permissions(&operator_role, operator_explicit.as_ref(), &templates);

    if let Some(next_role) = role.as_deref() {
        if !crate::rbac::is_valid_role(next_role) {
            return Err(format!("未知角色：{next_role}"));
        }
        if next_role == crate::rbac::ROLE_SUPER_ADMIN {
            return Err("不允许通过接口直接授予超级管理员角色".to_string());
        }
    }
    let normalized = crate::rbac::normalize_permission_tokens(permissions.as_deref());
    if let Some(raw) = permissions.as_ref() {
        let invalid: Vec<&str> = raw
            .iter()
            .map(String::as_str)
            .filter(|token| !crate::rbac::is_valid_permission_token(token))
            .collect();
        if !invalid.is_empty() {
            return Err(format!("存在权限目录外的权限码：{}", invalid.join(", ")));
        }
    }
    for token in &normalized {
        if !crate::rbac::can_grant_permission(token, &operator_perms) {
            return Err(format!("不能授予超出自身权限范围的权限码：{token}"));
        }
    }
    let before = crate::rbac::holders_from_rows(&rows);
    {
        let row = rows[target_pos].as_object_mut().unwrap();
        if let Some(next_role) = role.as_deref() {
            row.insert("role".to_string(), Value::String(next_role.to_string()));
        }
        row.insert(
            "permissions".to_string(),
            permissions
                .as_ref()
                .map(|_| Value::Array(normalized.iter().map(|s| Value::String(s.clone())).collect()))
                .unwrap_or(Value::Null),
        );
        let version = row.get("tokenVersion").and_then(Value::as_i64).unwrap_or(1) + 1;
        row.insert("tokenVersion".to_string(), json!(version));
        row.insert("updatedAt".to_string(), json!(now_iso()));
    }
    let after = crate::rbac::holders_from_rows(&rows);
    crate::rbac::check_protected_holders(&before, &after, &templates, &operator)?;
    let result = crate::rbac::sanitize_account(&rows[target_pos]);
    let (_, sha, _) = fetch_users(&client)?;
    write_users(
        &client,
        &sha,
        &rows,
        &format!("chore(auth): update permissions for {username} by {operator}"),
    )?;

    // 权限变更使目标账号旧会话失效
    {
        let guard = db::lock_mut(&state)?;
        let conn = db::connection_ref(&guard)?;
        conn.execute(
            "UPDATE auth_sessions SET revoked_at = ?1 WHERE username = ?2 AND revoked_at IS NULL",
            params![crate::rbac::epoch_secs(), username],
        )
        .map_err(error)?;
        if crate::rbac::load_snapshot(conn)
            .map(|s| s.username == username)
            .unwrap_or(false)
        {
            crate::rbac::clear_snapshot(conn)?;
        }
    }
    Ok(result)
}

/// 查看本机登录会话。
#[tauri::command(async)]
pub fn auth_sessions_list(app: AppHandle, state: State<'_, AppState>) -> Result<Vec<Value>, String> {
    db::ensure_ready(&app, &state)?;
    let guard = db::lock_mut(&state)?;
    let conn = db::connection_ref(&guard)?;
    crate::rbac::require_permission_conn(conn, crate::rbac::PRIV_ADMIN_CONSOLE)?;
    let mut stmt = conn
        .prepare("SELECT id, username, role, created_at, expires_at, revoked_at FROM auth_sessions ORDER BY created_at DESC")
        .map_err(error)?;
    let rows = stmt
        .query_map([], |row| {
            Ok(json!({
                "id": row.get::<_, String>(0)?,
                "username": row.get::<_, String>(1)?,
                "role": row.get::<_, String>(2)?,
                "created_at": row.get::<_, i64>(3)?,
                "expires_at": row.get::<_, i64>(4)?,
                "revoked_at": row.get::<_, Option<i64>>(5)?,
            }))
        })
        .map_err(error)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(error)?;
    Ok(rows)
}

/// 撤销一个本机会话；撤掉当前会话会同步退出登录。
#[tauri::command(async)]
pub fn auth_session_revoke(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
) -> Result<(), String> {
    db::ensure_ready(&app, &state)?;
    let guard = db::lock_mut(&state)?;
    let conn = db::connection_ref(&guard)?;
    crate::rbac::require_permission_conn(conn, crate::rbac::PRIV_ADMIN_CONSOLE)?;
    conn.execute(
        "UPDATE auth_sessions SET revoked_at = ?1 WHERE id = ?2",
        params![crate::rbac::epoch_secs(), session_id],
    )
    .map_err(error)?;
    if crate::rbac::load_snapshot(conn)
        .map(|s| s.session_id == session_id)
        .unwrap_or(false)
    {
        crate::rbac::clear_snapshot(conn)?;
    }
    Ok(())
}

fn current_account(conn: &Connection) -> Option<String> {
    get_setting(conn, SETTING_ACCOUNT).and_then(|value| {
        value
            .get("username")
            .and_then(Value::as_str)
            .map(str::to_string)
    })
}

fn cloud_path(username: &str) -> String {
    format!("app-auth/kv/zhiti-{username}.json")
}

/// 上传知题侧同步数据（共享题库订阅清单等）到 StudyLens 账号云端。
#[tauri::command(async)]
pub fn studylens_cloud_push(
    app: AppHandle,
    state: State<'_, AppState>,
    data: Value,
) -> Result<Value, String> {
    let username = crate::rbac::require_permission(&app, &state, "sync:write")?.username;
    let client = http()?;
    let updated_at = now_iso();
    let envelope = json!({
        "version": 1,
        "app": "zhiti",
        "updated_at": updated_at,
        "data": data,
    });
    let text = serde_json::to_string(&envelope).map_err(error)?;
    gitee_put(
        &client,
        AUTH_REPO,
        &cloud_path(&username),
        &text,
        &format!("chore: sync zhiti profile ({username})"),
    )?;
    Ok(json!({"updated_at": updated_at}))
}

/// 从云端拉取知题侧同步数据；从未上传过返回 None。
#[tauri::command(async)]
pub fn studylens_cloud_pull(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<Value>, String> {
    let username = crate::rbac::require_permission(&app, &state, "sync:read")?.username;
    let client = http()?;
    let found = gitee_get(&client, AUTH_REPO, &cloud_path(&username))?;
    let Some((text, _)) = found else {
        return Ok(None);
    };
    let envelope: Value =
        serde_json::from_str(&text).map_err(|e| format!("云端数据格式异常：{e}"))?;
    Ok(Some(json!({
        "updated_at": envelope.get("updated_at").cloned().unwrap_or(Value::Null),
        "data": envelope.get("data").cloned().unwrap_or(Value::Null),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_shared_item_to_zhiti_question() {
        let item = json!({
            "T1": "高一", "T2": "数学", "T7": 2,
            "T6": ["函数", "单调性", "函数"],
            "Ma": "已知函数 f(x)=x^2，求单调区间",
            "MaTp": 1,
            "o": ["A. (0,+∞)", "B. (-∞,0)"],
            "As": "A",
            "Ana": "配方法",
            "ID": "0001"
        });
        let q = convert_item(&item).expect("should convert");
        assert_eq!(q.question_type, "单选题");
        assert_eq!(q.difficulty, 2);
        assert_eq!(q.knowledge, vec!["函数", "单调性"]);
        assert!(q.text.contains("A. (0,+∞)"));
        assert_eq!(q.answer, "A");
        let content: Value = serde_json::from_str(&q.content).unwrap();
        assert_eq!(content["type"], "doc");
        assert_eq!(content["content"].as_array().unwrap().len(), 3);
        // 同样内容 → 同样指纹，保证增量同步能命中已有题目
        let again = convert_item(&item).unwrap();
        assert_eq!(q.key, again.key);
    }

    #[test]
    fn maps_question_types_and_skips_empty_stem() {
        assert_eq!(map_type(Some(2), false), "填空题");
        assert_eq!(map_type(Some(3), false), "解答题");
        assert_eq!(map_type(Some(4), false), "判断题");
        assert_eq!(map_type(None, false), "其他");
        assert!(convert_item(&json!({"Ma": "   "})).is_none());
    }

    #[test]
    fn decrypts_studylens_users_envelope() {
        // 用固定口令重新加密一份账号库，验证 decrypt_users 的格式兼容性
        let key = Sha256::digest(AUTH_PASS.as_bytes());
        let cipher = Aes256Gcm::new_from_slice(&key).unwrap();
        let iv = [7u8; 12];
        let rows = json!([
            {"username": "alice", "pwhash": password_hash("secret123")},
            {"username": "bob", "pwhash": "deadbeef"}
        ]);
        let ct = cipher
            .encrypt(Nonce::from_slice(&iv), rows.to_string().as_bytes())
            .unwrap();
        let envelope = json!({"iv": B64.encode(iv), "ct": B64.encode(ct)}).to_string();
        let parsed = decrypt_users(&envelope).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0]["username"], "alice");
        assert_eq!(
            parsed[0]["pwhash"].as_str().unwrap(),
            password_hash("secret123")
        );
    }

    #[test]
    #[ignore = "需要联网访问 Gitee，手动运行 cargo test -- --ignored 验证"]
    fn live_fetches_catalog_and_first_chunk() {
        let client = http().unwrap();
        let (text, _) = gitee_get(&client, SHARED_REPO, CATALOG_PATH)
            .unwrap()
            .expect("catalog.json 应存在");
        let catalog: Value = serde_json::from_str(&text).unwrap();
        let chunks = catalog["chunks"].as_array().unwrap();
        assert!(chunks.len() > 50);
        let first = chunks[0]["path"].as_str().unwrap();
        let (chunk_text, _) = gitee_get(&client, SHARED_REPO, &format!("bank_chunks/{first}"))
            .unwrap()
            .expect("分片应存在");
        let chunk: Value = serde_json::from_str(&chunk_text).unwrap();
        let items = chunk["items"].as_array().unwrap();
        let converted = items.iter().filter_map(convert_item).count();
        assert!(converted > 0);
    }

    #[test]
    fn formats_iso_timestamp() {
        let now = now_iso();
        assert_eq!(now.len(), 20);
        assert!(now.ends_with('Z'));
    }
}
