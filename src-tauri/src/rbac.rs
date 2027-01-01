//! StudyLens 分权策略与登录会话（参考 VoiceHubDC / laoshuikaixue/VoiceHub 的权限模型）。
//!
//! 核心口径与 VoiceHub 一致：
//! - 角色模板 + 用户显式授权/拒绝：`有效权限 = 角色模板 ∪ 显式授予`，显式拒绝优先；
//! - 封闭权限码目录 `域:动作`，支持 `*` / `域:*` 通配；
//! - 站点级能力 `priv:*` 受最后持有者保护，且不可从操作者本人撤掉；
//! - 授权人只能授出自己已持有（含依赖）的码，防止普通管理员借授权提权；
//! - 登录签发可撤销会话 + tokenVersion，改密或权限变更踢下线；前端隐藏入口不构成安全边界。

use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::AppHandle;

use crate::db::{self, AppState};
use crate::studylens;

pub const ROLE_USER: &str = "USER";
pub const ROLE_TEACHER: &str = "TEACHER";
pub const ROLE_ADMIN: &str = "ADMIN";
pub const ROLE_SUPER_ADMIN: &str = "SUPER_ADMIN";
pub const ROLE_ORDER: &[&str] = &[ROLE_USER, ROLE_TEACHER, ROLE_ADMIN, ROLE_SUPER_ADMIN];

pub const PERMISSION_ALL: &str = "*";
pub const PRIV_ADMIN_CONSOLE: &str = "priv:admin-console";
pub const PRIV_ROLE_TEMPLATE: &str = "priv:role-template";
pub const PRIV_GRANT: &str = "priv:grant";

/// 站点级安全阀：移出最后一个持有者会把账号库锁死在无人可再授权的状态。
pub const PROTECTED_PRIV_CODES: &[&str] = &[PRIV_ADMIN_CONSOLE, PRIV_ROLE_TEMPLATE, PRIV_GRANT];

/// 封闭权限码目录；目录外的令牌在归一化时被丢弃，提交时报错。
pub const PERMISSION_CODES: &[&str] = &[
    PRIV_ADMIN_CONSOLE,
    PRIV_ROLE_TEMPLATE,
    PRIV_GRANT,
    "content:read",
    "content:write",
    "content:delete",
    "content:import",
    "content:export",
    "practice:read",
    "practice:write",
    "practice:reset",
    "cards:read",
    "cards:write",
    "cards:delete",
    "cards:plan",
    "classroom:read",
    "classroom:write",
    "classroom:delete",
    "users:read",
    "users:write",
    "users:assign-role",
    "users:grant",
    "users:reset-password",
    "sync:read",
    "sync:write",
    "sync:manage",
    "system:read",
    "system:write",
    "system:secrets",
    "system:storage",
    "system:mcp",
    "permissions:read",
    "page:library",
    "page:papers",
    "page:listening",
    "page:practice",
    "page:cards",
    "page:classroom",
    "page:users",
    "page:settings",
    "page:permissions",
];

/// 写权限隐含对应读权限，与 VoiceHub `PERMISSION_READ_DEPENDENCIES` 一致。
pub const PERMISSION_READ_DEPENDENCIES: &[(&str, &[&str])] = &[
    (
        "content:read",
        &["content:write", "content:delete", "content:import", "content:export"],
    ),
    ("practice:read", &["practice:write", "practice:reset"]),
    ("cards:read", &["cards:write", "cards:delete", "cards:plan"]),
    ("classroom:read", &["classroom:write", "classroom:delete"]),
    (
        "users:read",
        &[
            "users:write",
            "users:assign-role",
            "users:grant",
            "users:reset-password",
        ],
    ),
    ("sync:read", &["sync:write", "sync:manage"]),
    (
        "system:read",
        &[
            "system:write",
            "system:secrets",
            "system:storage",
            "system:mcp",
        ],
    ),
    ("permissions:read", &[PRIV_ROLE_TEMPLATE, PRIV_GRANT]),
];

pub const PAGE_IDS: &[&str] = &[
    "library",
    "papers",
    "listening",
    "practice",
    "cards",
    "classroom",
    "users",
    "settings",
    "permissions",
];

const USER_TEMPLATE: &[&str] = &[
    "content:read",
    "practice:read",
    "practice:write",
    "practice:reset",
    "cards:read",
    "cards:write",
    "cards:delete",
    "cards:plan",
    "sync:read",
    "page:library",
    "page:practice",
    "page:cards",
];

const TEACHER_EXTRA: &[&str] = &[
    PRIV_ADMIN_CONSOLE,
    "content:write",
    "content:delete",
    "content:import",
    "content:export",
    "classroom:read",
    "classroom:write",
    "classroom:delete",
    "page:papers",
    "page:listening",
    "page:classroom",
];

const ADMIN_EXTRA: &[&str] = &[
    "users:read",
    "users:write",
    "users:assign-role",
    "users:reset-password",
    "sync:write",
    "system:read",
    "system:write",
    "system:storage",
    "system:mcp",
    "permissions:read",
    "page:users",
    "page:settings",
];

/// 默认角色模板；SUPER_ADMIN 使用 `*` 全权，新增权限码自动放行。
pub fn default_role_templates() -> HashMap<String, Vec<String>> {
    let teacher: Vec<String> = USER_TEMPLATE
        .iter()
        .chain(TEACHER_EXTRA.iter())
        .map(|s| (*s).to_string())
        .collect();
    let mut admin = teacher.clone();
    admin.extend(ADMIN_EXTRA.iter().map(|s| (*s).to_string()));

    let mut map = HashMap::new();
    map.insert(
        ROLE_USER.to_string(),
        USER_TEMPLATE.iter().map(|s| (*s).to_string()).collect(),
    );
    map.insert(ROLE_TEACHER.to_string(), teacher);
    map.insert(ROLE_ADMIN.to_string(), admin);
    map.insert(
        ROLE_SUPER_ADMIN.to_string(),
        vec![PERMISSION_ALL.to_string()],
    );
    map
}

fn domain_wildcards() -> HashSet<String> {
    PERMISSION_CODES
        .iter()
        .filter_map(|code| code.split_once(':'))
        .map(|(domain, _)| format!("{domain}:*"))
        .collect()
}

fn body_of(token: &str) -> &str {
    token.strip_prefix('!').unwrap_or(token)
}

pub fn is_valid_permission_token(token: &str) -> bool {
    let body = body_of(token);
    body == PERMISSION_ALL
        || domain_wildcards().contains(body)
        || PERMISSION_CODES.contains(&body)
}

/// 归一化：去重、剔除空值与目录外的码，保留原始顺序。
pub fn normalize_permission_tokens(value: Option<&[String]>) -> Vec<String> {
    let Some(tokens) = value else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for raw in tokens {
        let token = raw.trim();
        if token.is_empty() || !is_valid_permission_token(token) || !seen.insert(token.to_string()) {
            continue;
        }
        result.push(token.to_string());
    }
    result
}

/// 将授权令牌展开为目录中的具体权限码。
pub fn expand_permission_token(token: &str) -> Vec<&'static str> {
    let body = body_of(token);
    if body == PERMISSION_ALL {
        return PERMISSION_CODES.to_vec();
    }
    if let Some(domain) = body.strip_suffix(":*") {
        return PERMISSION_CODES
            .iter()
            .copied()
            .filter(|code| code.starts_with(&format!("{domain}:")))
            .collect();
    }
    PERMISSION_CODES
        .iter()
        .copied()
        .find(|code| *code == body)
        .into_iter()
        .collect()
}

fn matches_token(token: &str, code: &str) -> bool {
    if token == PERMISSION_ALL {
        return true;
    }
    if let Some(domain) = token.strip_suffix(":*") {
        return code.starts_with(&format!("{domain}:"));
    }
    token == code
}

pub fn is_permission_denied(perms: &[String], code: &str) -> bool {
    perms
        .iter()
        .any(|token| token.starts_with('!') && matches_token(body_of(token), code))
}

pub fn has_permission(perms: &[String], code: &str) -> bool {
    if !PERMISSION_CODES.contains(&code) || code.is_empty() {
        return false;
    }
    // 显式拒绝优先于一切授予与通配
    if is_permission_denied(perms, code) {
        return false;
    }
    if perms
        .iter()
        .any(|token| !token.starts_with('!') && matches_token(token, code))
    {
        return true;
    }
    PERMISSION_READ_DEPENDENCIES
        .iter()
        .find(|(target, _)| *target == code)
        .map(|(_, actions)| actions.iter().any(|action| has_permission(perms, action)))
        .unwrap_or(false)
}

pub fn can_access_admin_console(perms: &[String]) -> bool {
    has_permission(perms, PRIV_ADMIN_CONSOLE)
}

pub fn can_grant_permission(token: &str, operator_perms: &[String]) -> bool {
    let body = body_of(token);
    let expanded = expand_permission_token(token);
    if expanded.is_empty() {
        return false;
    }
    if (body == PERMISSION_ALL || body.ends_with(":*"))
        && !operator_perms
            .iter()
            .any(|held| !held.starts_with('!') && matches_token(held, body))
    {
        return false;
    }
    let mut required: HashSet<&'static str> = expanded.into_iter().collect();
    let mut prev_len = 0;
    while prev_len != required.len() {
        prev_len = required.len();
        for (read, actions) in PERMISSION_READ_DEPENDENCIES {
            if actions.iter().any(|code| required.contains(code)) {
                required.insert(read);
            }
        }
    }
    required.iter().all(|code| has_permission(operator_perms, code))
}

/// 兼容旧账号库 `student`/`teacher` 与大写角色键。
pub fn normalize_role(raw: Option<&str>) -> String {
    match raw.map(str::trim).unwrap_or("").to_ascii_uppercase().as_str() {
        "SUPER_ADMIN" | "OWNER" | "ROOT" => ROLE_SUPER_ADMIN.to_string(),
        "ADMIN" | "ADMINISTRATOR" => ROLE_ADMIN.to_string(),
        "TEACHER" => ROLE_TEACHER.to_string(),
        "USER" | "STUDENT" => ROLE_USER.to_string(),
        _ => ROLE_USER.to_string(),
    }
}

pub fn is_valid_role(role: &str) -> bool {
    ROLE_ORDER.contains(&role)
}

/// 有效权限 = 角色模板 ∪ 用户显式授予；显式拒绝在判定时优先。
pub fn resolve_effective_permissions(
    role: &str,
    explicit: Option<&Vec<String>>,
    templates: &HashMap<String, Vec<String>>,
) -> Vec<String> {
    let mut result: Vec<String> = templates
        .get(role)
        .cloned()
        .unwrap_or_else(|| templates.get(ROLE_USER).cloned().unwrap_or_default());
    if let Some(tokens) = explicit {
        for token in normalize_permission_tokens(Some(tokens)) {
            if !result.contains(&token) {
                result.push(token);
            }
        }
    }
    result
}

/// 读取系统设置中的角色模板覆盖；非法键或目录外码直接回落默认模板。
pub fn load_role_templates(conn: &Connection) -> HashMap<String, Vec<String>> {
    let mut templates = default_role_templates();
    let Some(raw) = crate::studylens::get_setting(conn, "rbac_role_templates") else {
        return templates;
    };
    let Some(obj) = raw.as_object() else {
        return templates;
    };
    for (role, value) in obj {
        if !is_valid_role(role) {
            continue;
        }
        let Some(list) = value.as_array() else {
            continue;
        };
        let tokens: Vec<String> = list
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        let normalized = normalize_permission_tokens(Some(&tokens));
        // 超级管理员模板必须保留全权通配；其余角色按目录归一化，
        // 站点级保护码的最后持有者由 check_protected_holders 在变更前兜底。
        if role == ROLE_SUPER_ADMIN && !normalized.iter().any(|t| t == PERMISSION_ALL) {
            continue;
        }
        templates.insert(role.to_string(), normalized);
    }
    templates
}

pub fn validate_role_templates(input: &Value) -> Result<HashMap<String, Vec<String>>, String> {
    let obj = input
        .as_object()
        .ok_or_else(|| "权限模板格式非法".to_string())?;
    let mut result = default_role_templates();
    for (role, value) in obj {
        if !is_valid_role(role) {
            return Err(format!("存在不可配置的角色：{role}"));
        }
        let arr = value
            .as_array()
            .ok_or_else(|| format!("{role} 的模板必须是权限码数组"))?;
        let tokens: Vec<String> = arr
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::trim)
                    .map(str::to_string)
                    .ok_or_else(|| format!("{role} 的模板包含非法权限码"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        for token in &tokens {
            if !is_valid_permission_token(token) {
                return Err(format!("存在权限目录外的权限码：{token}"));
            }
        }
        let normalized = normalize_permission_tokens(Some(&tokens));
        if role == ROLE_SUPER_ADMIN && !normalized.iter().any(|t| t == PERMISSION_ALL) {
            return Err("超级管理员模板必须保留全权通配码 *".to_string());
        }
        result.insert(role.clone(), normalized);
    }
    Ok(result)
}

/// 账号行（来自 users.enc 或登录快照）的权限视图。
#[derive(Debug, Clone)]
pub struct PermissionHolder {
    pub username: String,
    pub role: String,
    pub permissions: Option<Vec<String>>,
    pub status: String,
}

impl PermissionHolder {
    pub fn effective_perms(&self, templates: &HashMap<String, Vec<String>>) -> Vec<String> {
        resolve_effective_permissions(&self.role, self.permissions.as_ref(), templates)
    }

    pub fn can_enter_console(&self, templates: &HashMap<String, Vec<String>>) -> bool {
        self.status == "active" && can_access_admin_console(&self.effective_perms(templates))
    }
}

/// 检查一组账号变更是否会让站点级保护码失去最后一个持有者，
/// 或把 `priv:admin-console` 从操作者本人移出。
pub fn check_protected_holders(
    before: &[PermissionHolder],
    after: &[PermissionHolder],
    templates: &HashMap<String, Vec<String>>,
    operator: &str,
) -> Result<(), String> {
    for code in PROTECTED_PRIV_CODES {
        let holders_before: Vec<&PermissionHolder> = before
            .iter()
            .filter(|row| row.can_enter_console(templates) && has_permission(&row.effective_perms(templates), code))
            .collect();
        let holders_after: Vec<&PermissionHolder> = after
            .iter()
            .filter(|row| row.can_enter_console(templates) && has_permission(&row.effective_perms(templates), code))
            .collect();
        if !holders_before.is_empty() && holders_after.is_empty() {
            return Err(format!("不能移出最后一个持有 {code} 的账号，否则将无人可再授权"));
        }
        if *code == PRIV_ADMIN_CONSOLE {
            let operator_before = holders_before.iter().any(|row| row.username == operator);
            let operator_after = holders_after.iter().any(|row| row.username == operator);
            if operator_before && !operator_after {
                return Err("不能撤销自己的后台控制台权限，避免误操作锁死系统".to_string());
            }
        }
    }
    Ok(())
}

/// 把通配符展开为目录中的具体权限码，供前端权限矩阵与接口展示。
pub fn expand_effective_permissions(perms: &[String]) -> Vec<String> {
    PERMISSION_CODES
        .iter()
        .filter(|code| has_permission(perms, code))
        .map(|code| (*code).to_string())
        .collect()
}

pub fn accessible_pages(perms: &[String]) -> Vec<String> {
    if !can_access_admin_console(perms) {
        return Vec::new();
    }
    PAGE_IDS
        .iter()
        .filter(|page| {
            let code = format!("page:{}", page);
            !is_permission_denied(perms, &code) && has_permission(perms, &code)
        })
        .map(|s| (*s).to_string())
        .collect()
}

pub const SESSION_SETTING: &str = "studylens_auth_session";
pub const SESSION_TTL_SECS: i64 = 7 * 24 * 3600;
pub const MAX_LOGIN_FAILURES: i64 = 5;
pub const LOGIN_LOCK_SECS: i64 = 10 * 60;

pub fn epoch_secs() -> i64 {
    studylens::now_epoch()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthSnapshot {
    pub username: String,
    pub role: String,
    pub permissions: Option<Vec<String>>,
    pub status: String,
    pub token_version: i64,
    pub session_id: String,
    pub issued_at: i64,
    pub expires_at: i64,
}

impl AuthSnapshot {
    pub fn effective_perms(&self, templates: &HashMap<String, Vec<String>>) -> Vec<String> {
        resolve_effective_permissions(&self.role, self.permissions.as_ref(), templates)
    }
}

#[derive(Debug, Serialize)]
pub struct AuthState {
    pub username: String,
    pub role: String,
    pub permissions: Option<Vec<String>>,
    pub effective_permissions: Vec<String>,
    pub accessible_pages: Vec<String>,
    pub workspace: String,
    pub is_logged_in: bool,
    pub session_expires_at: i64,
}

pub fn load_snapshot(conn: &Connection) -> Option<AuthSnapshot> {
    crate::studylens::get_setting(conn, SESSION_SETTING).and_then(|value| serde_json::from_value(value).ok())
}

fn save_snapshot(conn: &Connection, snapshot: &AuthSnapshot) -> Result<(), String> {
    crate::studylens::put_setting(conn, SESSION_SETTING, &serde_json::to_value(snapshot).map_err(|e| e.to_string())?)
}

pub fn clear_snapshot(conn: &Connection) -> Result<(), String> {
    conn.execute("DELETE FROM settings WHERE key = ?1", params![SESSION_SETTING])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// 登录签发可撤销会话，并清理本机过期会话。
pub fn create_session(
    conn: &Connection,
    username: &str,
    role: &str,
    permissions: Option<Vec<String>>,
    token_version: i64,
) -> Result<AuthSnapshot, String> {
    let now = epoch_secs();
    let expires_at = now + SESSION_TTL_SECS;
    let session_id = uuid::Uuid::new_v4().to_string();
    let snapshot = AuthSnapshot {
        username: username.to_string(),
        role: role.to_string(),
        permissions,
        status: "active".to_string(),
        token_version,
        session_id: session_id.clone(),
        issued_at: now,
        expires_at,
    };
    conn.execute(
        "INSERT INTO auth_sessions (id, username, role, account_json, created_at, expires_at, last_active_at, revoked_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?5, NULL)",
        params![
            session_id,
            username,
            role,
            serde_json::to_string(&snapshot).map_err(|e| e.to_string())?,
            now,
            expires_at
        ],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM auth_sessions WHERE expires_at < ?1 OR revoked_at IS NOT NULL",
        params![now],
    )
    .map_err(|e| e.to_string())?;
    save_snapshot(conn, &snapshot)?;
    Ok(snapshot)
}

pub fn revoke_snapshot(conn: &Connection) -> Result<(), String> {
    if let Some(snapshot) = load_snapshot(conn) {
        conn.execute(
            "UPDATE auth_sessions SET revoked_at = ?1 WHERE id = ?2",
            params![epoch_secs(), snapshot.session_id],
        )
        .map_err(|e| e.to_string())?;
    }
    clear_snapshot(conn)
}

/// 校验当前会话有效，返回登录快照。
pub fn active_snapshot(conn: &Connection) -> Result<AuthSnapshot, String> {
    let snapshot = load_snapshot(conn).ok_or_else(|| "请先登录 StudyLens 账号".to_string())?;
    let now = epoch_secs();
    if snapshot.expires_at <= now {
        let _ = revoke_snapshot(conn);
        return Err("登录已过期，请重新登录".to_string());
    }
    let revoked: Option<i64> = conn
        .query_row(
            "SELECT revoked_at FROM auth_sessions WHERE id = ?1",
            params![snapshot.session_id],
            |row| row.get::<_, Option<i64>>(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .flatten();
    match revoked {
        None => Ok(snapshot),
        Some(_) => {
            let _ = clear_snapshot(conn);
            Err("登录会话已失效，请重新登录".to_string())
        }
    }
}

pub fn check_login_lock(conn: &Connection, username: &str) -> Result<(), String> {
    let locked_until: Option<i64> = conn
        .query_row(
            "SELECT locked_until FROM login_attempts WHERE username = ?1",
            params![username],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let now = epoch_secs();
    if let Some(until) = locked_until {
        if until > now {
            return Err(format!(
                "登录失败次数过多，请在 {} 秒后重试",
                until - now
            ));
        }
    }
    Ok(())
}

pub fn record_login_failure(conn: &Connection, username: &str) -> Result<(), String> {
    let now = epoch_secs();
    let (failures, last_at): (i64, i64) = conn
        .query_row(
            "SELECT failures, last_at FROM login_attempts WHERE username = ?1",
            params![username],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .unwrap_or((0, 0));
    // 锁定已过期且长时间无新失败时重置计数，避免历史失败永久累积
    let failures = if failures > 0 && now - last_at >= LOGIN_LOCK_SECS * 2 {
        1
    } else {
        failures + 1
    };
    let locked_until = if failures >= MAX_LOGIN_FAILURES {
        Some(now + LOGIN_LOCK_SECS)
    } else {
        None
    };
    conn.execute(
        "INSERT INTO login_attempts (username, failures, locked_until, last_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(username) DO UPDATE SET failures = excluded.failures, locked_until = excluded.locked_until, last_at = excluded.last_at",
        params![username, failures, locked_until, now],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn clear_login_failure(conn: &Connection, username: &str) -> Result<(), String> {
    conn.execute(
        "DELETE FROM login_attempts WHERE username = ?1",
        params![username],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// 统一命令守卫：会话有效 + 具备指定权限码。
pub fn require_permission_conn(conn: &Connection, code: &str) -> Result<AuthSnapshot, String> {
    let snapshot = active_snapshot(conn)?;
    let templates = load_role_templates(conn);
    let perms = snapshot.effective_perms(&templates);
    if !has_permission(&perms, code) {
        return Err(format!(
            "权限不足：当前账号 {} 缺少 {code} 权限",
            snapshot.role
        ));
    }
    Ok(snapshot)
}

pub fn require_permission(
    app: &AppHandle,
    state: &AppState,
    code: &str,
) -> Result<AuthSnapshot, String> {
    db::ensure_ready(app, state)?;
    let guard = db::lock_mut(state)?;
    let conn = db::connection_ref(&guard)?;
    require_permission_conn(conn, code)
}

/// 当前完整权限状态（供前端渲染与调试）。
pub fn current_auth_state(conn: &Connection) -> AuthState {
    let Ok(snapshot) = active_snapshot(conn) else {
        return AuthState {
            username: String::new(),
            role: ROLE_USER.to_string(),
            permissions: None,
            effective_permissions: Vec::new(),
            accessible_pages: Vec::new(),
            workspace: "student".to_string(),
            is_logged_in: false,
            session_expires_at: 0,
        };
    };
    let templates = load_role_templates(conn);
    let perms = snapshot.effective_perms(&templates);
    let workspace = db::current_role(conn);
    AuthState {
        username: snapshot.username.clone(),
        role: snapshot.role.clone(),
        permissions: snapshot.permissions.clone(),
        effective_permissions: expand_effective_permissions(&perms),
        accessible_pages: accessible_pages(&perms),
        workspace,
        is_logged_in: true,
        session_expires_at: snapshot.expires_at,
    }
}

/// 工作台视图：仅决定 UI 默认入口，不授予任何账号权限。
pub fn workspace_for(perms: &[String]) -> &'static str {
    if can_access_admin_console(perms) {
        "teacher"
    } else {
        "student"
    }
}

pub fn validate_workspace_switch(
    conn: &Connection,
    target: &str,
) -> Result<AuthState, String> {
    let snapshot = active_snapshot(conn)?;
    let templates = load_role_templates(conn);
    let perms = snapshot.effective_perms(&templates);
    match target {
        "student" => {}
        "teacher" => {
            if !can_access_admin_console(&perms) {
                return Err("当前账号未授予教师权限，无法切换至教师工作台".to_string());
            }
        }
        _ => return Err("工作台必须是 student 或 teacher".to_string()),
    }
    db::set_role_binding(conn, &snapshot.username, target)?;
    let mut state = current_auth_state(conn);
    state.workspace = target.to_string();
    Ok(state)
}

/// 用于权限管理的账号列表摘要（不含密码哈希）。
pub fn sanitize_account(row: &Value) -> Value {
    json!({
        "username": row.get("username").and_then(Value::as_str).unwrap_or(""),
        "role": normalize_role(row.get("role").and_then(Value::as_str)),
        "permissions": row.get("permissions").and_then(Value::as_array).cloned().unwrap_or_default(),
        "status": row.get("status").and_then(Value::as_str).unwrap_or("active"),
        "tokenVersion": row.get("tokenVersion").and_then(Value::as_i64).unwrap_or(1),
        "created": row.get("created").and_then(Value::as_str).unwrap_or(""),
        "email": row.get("email").and_then(Value::as_str).unwrap_or(""),
    })
}

pub fn holders_from_rows(rows: &[Value]) -> Vec<PermissionHolder> {
    rows.iter()
        .map(|row| PermissionHolder {
            username: row.get("username").and_then(Value::as_str).unwrap_or("").to_string(),
            role: normalize_role(row.get("role").and_then(Value::as_str)),
            permissions: row
                .get("permissions")
                .and_then(Value::as_array)
                .map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_string).collect()),
            status: row.get("status").and_then(Value::as_str).unwrap_or("active").to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn templates() -> HashMap<String, Vec<String>> {
        default_role_templates()
    }

    #[test]
    fn four_roles_and_super_admin_allows_every_code() {
        let t = templates();
        let user = resolve_effective_permissions(ROLE_USER, None, &t);
        let teacher = resolve_effective_permissions(ROLE_TEACHER, None, &t);
        let admin = resolve_effective_permissions(ROLE_ADMIN, None, &t);
        let super_admin = resolve_effective_permissions(ROLE_SUPER_ADMIN, None, &t);

        assert!(!has_permission(&user, PRIV_ADMIN_CONSOLE));
        assert!(has_permission(&user, "practice:write"));
        assert!(!has_permission(&user, "content:write"));
        assert!(has_permission(&teacher, "content:write"));
        // AI 听力工作台仅教师端模板持有（page:listening）
        assert!(has_permission(&teacher, "page:listening"));
        assert!(!has_permission(&user, "page:listening"));
        assert!(!has_permission(&teacher, "users:read"));
        assert!(has_permission(&admin, "users:read"));
        assert!(!has_permission(&admin, PRIV_GRANT));
        assert!(!has_permission(&admin, PRIV_ROLE_TEMPLATE));
        for code in PERMISSION_CODES {
            assert!(has_permission(&super_admin, code), "super admin missing {code}");
        }
    }

    #[test]
    fn deny_beats_grant_and_wildcard() {
        let perms = vec![
            PERMISSION_ALL.to_string(),
            "!content:write".to_string(),
            "priv:grant".to_string(),
        ];
        assert!(has_permission(&perms, "users:read"));
        assert!(!has_permission(&perms, "content:write"));
        assert!(has_permission(&perms, "content:read")); // 读依赖未被拒绝
        assert!(has_permission(&perms, PRIV_GRANT));
    }

    #[test]
    fn explicit_grants_cannot_escalate_beyond_operator() {
        let admin = resolve_effective_permissions(ROLE_ADMIN, None, &templates());
        let super_perms = resolve_effective_permissions(ROLE_SUPER_ADMIN, None, &templates());
        assert!(!can_grant_permission(PRIV_GRANT, &admin));
        assert!(!can_grant_permission(PERMISSION_ALL, &admin));
        assert!(can_grant_permission("content:write", &admin));
        assert!(!can_grant_permission("content:*", &admin)); // 具体码持有者不能授出通配形态
        assert!(can_grant_permission(PRIV_GRANT, &super_perms));
        assert!(can_grant_permission(PERMISSION_ALL, &super_perms));
    }

    #[test]
    fn protects_last_station_privilege_holder() {
        let t = templates();
        let before = vec![
            PermissionHolder {
                username: "u".into(),
                role: ROLE_SUPER_ADMIN.into(),
                permissions: None,
                status: "active".into(),
            },
            PermissionHolder {
                username: "ycj".into(),
                role: ROLE_ADMIN.into(),
                permissions: None,
                status: "active".into(),
            },
        ];
        let after = vec![PermissionHolder {
            username: "ycj".into(),
            role: ROLE_ADMIN.into(),
            permissions: None,
            status: "active".into(),
        }];
        assert!(check_protected_holders(&before, &after, &t, "ycj").is_err());
        assert!(check_protected_holders(&before, &before, &t, "u").is_ok());

        // 操作者自己不能撤掉自己的后台入口
        let demoted = vec![
            PermissionHolder {
                username: "u".into(),
                role: ROLE_USER.into(),
                permissions: None,
                status: "active".into(),
            },
            PermissionHolder {
                username: "ycj".into(),
                role: ROLE_ADMIN.into(),
                permissions: None,
                status: "active".into(),
            },
        ];
        assert!(check_protected_holders(&before, &demoted, &t, "u").is_err());
    }

    #[test]
    fn rejects_tokens_outside_catalog() {
        assert!(is_valid_permission_token("content:*"));
        assert!(is_valid_permission_token("!users:write"));
        assert!(is_valid_permission_token("*"));
        assert!(!is_valid_permission_token("drop:database"));
        assert_eq!(
            normalize_permission_tokens(Some(&["content:write".into(), "drop:database".into()])),
            vec!["content:write"]
        );
        assert!(validate_role_templates(&json!({"ADMIN": ["drop:database"]})).is_err());
        assert!(validate_role_templates(&json!({"SUPER_ADMIN": ["content:read"]})).is_err());
    }

    #[test]
    fn session_lock_and_permission_guard() {
        let conn = Connection::open_in_memory().unwrap();
        db::ensure_schema(&conn).unwrap();
        assert!(require_permission_conn(&conn, "content:read").is_err());

        create_session(&conn, "u", ROLE_SUPER_ADMIN, None, 1).unwrap();
        assert!(require_permission_conn(&conn, PRIV_GRANT).is_ok());
        assert_eq!(current_auth_state(&conn).effective_permissions.len(), PERMISSION_CODES.len());

        clear_login_failure(&conn, "u").unwrap();
        for _ in 0..MAX_LOGIN_FAILURES {
            record_login_failure(&conn, "u").unwrap();
        }
        assert!(check_login_lock(&conn, "u").is_err());
        clear_login_failure(&conn, "u").unwrap();
        assert!(check_login_lock(&conn, "u").is_ok());

        revoke_snapshot(&conn).unwrap();
        assert!(require_permission_conn(&conn, "content:read").is_err());
    }
}
