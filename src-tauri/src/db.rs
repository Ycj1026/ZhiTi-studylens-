use std::fs;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use rusqlite::Connection;
use serde_json::Value;
use tauri::AppHandle;

use crate::paths;
use crate::studylens::get_setting;

pub const SCHEMA_VERSION: i64 = 4;

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS papers (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL DEFAULT '',
    year INTEGER NOT NULL DEFAULT 0,
    subject TEXT NOT NULL DEFAULT '',
    grade TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT '',
    page_count INTEGER NOT NULL DEFAULT 0,
    source_name TEXT,
    source_type TEXT NOT NULL DEFAULT 'pdf'
);

CREATE TABLE IF NOT EXISTS questions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    paper_id INTEGER REFERENCES papers(id) ON DELETE CASCADE,
    regions TEXT NOT NULL DEFAULT '[]',
    text TEXT NOT NULL DEFAULT '',
    answer TEXT NOT NULL DEFAULT '',
    answer_blocks TEXT,
    difficulty INTEGER NOT NULL DEFAULT 3,
    question_type TEXT NOT NULL DEFAULT '其他',
    created_at TEXT NOT NULL DEFAULT '',
    "order" INTEGER NOT NULL DEFAULT 0,
    knowledge TEXT NOT NULL DEFAULT '[]',
    analysis TEXT NOT NULL DEFAULT '',
    content TEXT,
    has_content INTEGER NOT NULL DEFAULT 0,
    image_key TEXT,
    answer_image_key TEXT
);

CREATE INDEX IF NOT EXISTS idx_questions_paper ON questions(paper_id);
CREATE INDEX IF NOT EXISTS idx_questions_order ON questions("order");

CREATE TABLE IF NOT EXISTS knowledge (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    parent_id INTEGER,
    subject TEXT NOT NULL DEFAULT ''
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_knowledge_name_subject ON knowledge(name, subject);

CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- 刷题模块的间隔重复计划与作答日志（删除题目时级联清理，不残留孤儿记录）
CREATE TABLE IF NOT EXISTS practice_cards (
    question_id INTEGER PRIMARY KEY REFERENCES questions(id) ON DELETE CASCADE,
    due_at TEXT NOT NULL,
    interval_days INTEGER NOT NULL DEFAULT 0,
    ease REAL NOT NULL DEFAULT 2.5,
    repetitions INTEGER NOT NULL DEFAULT 0,
    lapses INTEGER NOT NULL DEFAULT 0,
    last_result TEXT NOT NULL DEFAULT '',
    last_reviewed_at TEXT NOT NULL DEFAULT ''
);

CREATE INDEX IF NOT EXISTS idx_practice_cards_due ON practice_cards(due_at);
CREATE INDEX IF NOT EXISTS idx_practice_cards_result ON practice_cards(last_result);

CREATE TABLE IF NOT EXISTS practice_logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    question_id INTEGER NOT NULL REFERENCES questions(id) ON DELETE CASCADE,
    result TEXT NOT NULL,
    mode TEXT NOT NULL DEFAULT 'quiz',
    user_answer TEXT NOT NULL DEFAULT '',
    reviewed_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_practice_logs_reviewed ON practice_logs(reviewed_at);

-- v3：学师分离与闪卡 3.0 块级内容（角色来自 StudyLens 账号库 users.enc 的 role 字段）
CREATE TABLE IF NOT EXISTS role_bindings (
    username TEXT PRIMARY KEY,
    role TEXT NOT NULL CHECK(role IN ('student','teacher')),
    bound_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS deck_groups (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    owner TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS memory_plans (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    owner TEXT NOT NULL DEFAULT '',
    mode TEXT NOT NULL CHECK(mode IN ('ebbinghaus','custom','fsrs')),
    steps_json TEXT NOT NULL DEFAULT '[]',
    target_retention REAL NOT NULL DEFAULT 0.90,
    rehard_json TEXT NOT NULL DEFAULT '[1,10,1440]',
    is_builtin INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS decks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    group_id INTEGER REFERENCES deck_groups(id) ON DELETE SET NULL,
    title TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'memory' CHECK(kind IN ('memory','word','exam')),
    cover_color TEXT NOT NULL DEFAULT '',
    owner TEXT NOT NULL DEFAULT '',
    plan_mode TEXT NOT NULL DEFAULT 'ebbinghaus' CHECK(plan_mode IN ('ebbinghaus','custom','fsrs')),
    plan_id INTEGER REFERENCES memory_plans(id) ON DELETE SET NULL,
    daily_new_limit INTEGER NOT NULL DEFAULT 20,
    daily_review_limit INTEGER NOT NULL DEFAULT 0,
    paused INTEGER NOT NULL DEFAULT 0,
    cloze_mode TEXT NOT NULL DEFAULT 'reveal' CHECK(cloze_mode IN ('reveal','fill')),
    settings_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_decks_owner ON decks(owner, deleted_at);

CREATE TABLE IF NOT EXISTS categories (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    deck_id INTEGER NOT NULL REFERENCES decks(id) ON DELETE CASCADE,
    parent_id INTEGER REFERENCES categories(id) ON DELETE SET NULL,
    name TEXT NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_categories_deck_parent_name
    ON categories(deck_id, COALESCE(parent_id, 0), name);

CREATE TABLE IF NOT EXISTS cards (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    deck_id INTEGER NOT NULL REFERENCES decks(id) ON DELETE CASCADE,
    question_id INTEGER REFERENCES questions(id) ON DELETE SET NULL,
    front TEXT NOT NULL DEFAULT '',
    back TEXT NOT NULL DEFAULT '',
    blocks TEXT NOT NULL DEFAULT '[]',
    starred INTEGER NOT NULL DEFAULT 0,
    category_id INTEGER REFERENCES categories(id) ON DELETE SET NULL,
    source TEXT NOT NULL DEFAULT 'local',
    owner TEXT NOT NULL DEFAULT '',
    version INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_cards_deck ON cards(deck_id, deleted_at);
CREATE INDEX IF NOT EXISTS idx_cards_question ON cards(question_id);
CREATE INDEX IF NOT EXISTS idx_cards_starred ON cards(deck_id, starred);

CREATE TABLE IF NOT EXISTS classrooms (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    owner TEXT NOT NULL,
    invite_code TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS classroom_members (
    classroom_id INTEGER NOT NULL REFERENCES classrooms(id) ON DELETE CASCADE,
    username TEXT NOT NULL,
    joined_at TEXT NOT NULL,
    PRIMARY KEY (classroom_id, username)
);

CREATE TABLE IF NOT EXISTS assignments (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    classroom_id INTEGER NOT NULL REFERENCES classrooms(id) ON DELETE CASCADE,
    deck_id INTEGER NOT NULL REFERENCES decks(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    due_at TEXT NOT NULL DEFAULT '',
    created_by TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS assignment_progress (
    assignment_id INTEGER NOT NULL REFERENCES assignments(id) ON DELETE CASCADE,
    username TEXT NOT NULL,
    card_id INTEGER NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
    result TEXT NOT NULL,
    last_reviewed_at TEXT NOT NULL,
    PRIMARY KEY (assignment_id, username, card_id)
);

-- v4：VoiceHub 式登录分权——可撤销会话、账号权限快照与失败锁定
CREATE TABLE IF NOT EXISTS auth_sessions (
    id TEXT PRIMARY KEY,
    username TEXT NOT NULL,
    role TEXT NOT NULL,
    account_json TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    last_active_at INTEGER NOT NULL,
    revoked_at INTEGER
);
CREATE INDEX IF NOT EXISTS idx_auth_sessions_username ON auth_sessions(username);
CREATE INDEX IF NOT EXISTS idx_auth_sessions_expires ON auth_sessions(expires_at);

CREATE TABLE IF NOT EXISTS login_attempts (
    username TEXT PRIMARY KEY,
    failures INTEGER NOT NULL DEFAULT 0,
    locked_until INTEGER,
    last_at INTEGER NOT NULL
);
"#;

#[derive(Default)]
pub struct AppState {
    pub conn: Mutex<Option<Connection>>,
    /// 已有延迟媒体 GC 在排队时为 true，用于合并高频删除触发的清理
    pub gc_pending: std::sync::atomic::AtomicBool,
}

fn error(message: impl std::fmt::Display) -> String {
    message.to_string()
}

pub fn open(dir: &Path) -> Result<Connection, String> {
    fs::create_dir_all(dir).map_err(error)?;
    paths::ensure_layout(dir)?;
    open_file(&dir.join(paths::DB_FILE))
}

pub fn open_file(path: &Path) -> Result<Connection, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(error)?;
    }
    let conn = Connection::open(path).map_err(error)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;",
    )
    .map_err(error)?;
    ensure_schema(&conn)?;
    Ok(conn)
}

/// 幂等追加列：旧库升级时保留已有数据，不重建表。
fn ensure_column(conn: &Connection, table: &str, column: &str, ddl: &str) -> Result<(), String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(error)?;
    let names = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(error)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(error)?;
    if !names.iter().any(|name| name == column) {
        conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {ddl};"))
            .map_err(error)?;
    }
    Ok(())
}

const PRACTICE_UPGRADE_COLUMNS: &[(&str, &str)] = &[
    ("stability", "stability REAL NOT NULL DEFAULT 0"),
    ("difficulty", "difficulty REAL NOT NULL DEFAULT 0"),
    ("retrievability", "retrievability REAL NOT NULL DEFAULT 1"),
    (
        "state",
        "state TEXT NOT NULL DEFAULT 'new' CHECK(state IN ('new','learning','review','relearning','mastered'))",
    ),
    ("scheduled_days", "scheduled_days REAL NOT NULL DEFAULT 0"),
    ("elapsed_days", "elapsed_days INTEGER NOT NULL DEFAULT 0"),
    (
        "plan_mode",
        "plan_mode TEXT NOT NULL DEFAULT 'sm2' CHECK(plan_mode IN ('sm2','ebbinghaus','custom','fsrs'))",
    ),
    ("card_id", "card_id INTEGER REFERENCES cards(id) ON DELETE CASCADE"),
];

const PRACTICE_LOG_UPGRADE_COLUMNS: &[(&str, &str)] = &[
    ("stability_before", "stability_before REAL NOT NULL DEFAULT 0"),
    ("stability_after", "stability_after REAL NOT NULL DEFAULT 0"),
    ("difficulty_after", "difficulty_after REAL NOT NULL DEFAULT 0"),
    ("retrievability", "retrievability REAL NOT NULL DEFAULT 1"),
    ("elapsed_days", "elapsed_days INTEGER NOT NULL DEFAULT 0"),
    ("scheduled_days", "scheduled_days REAL NOT NULL DEFAULT 0"),
];

pub fn ensure_schema(conn: &Connection) -> Result<(), String> {
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(error)?;
    if version < SCHEMA_VERSION {
        conn.execute_batch(SCHEMA_SQL).map_err(error)?;
        for (column, ddl) in PRACTICE_UPGRADE_COLUMNS {
            ensure_column(conn, "practice_cards", column, ddl)?;
        }
        for (column, ddl) in PRACTICE_LOG_UPGRADE_COLUMNS {
            ensure_column(conn, "practice_logs", column, ddl)?;
        }
        conn.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))
            .map_err(error)?;
    }
    Ok(())
}

/// 打开数据库；若尚未迁移则返回可识别的错误，由前端先调用 `storage_migrate`。
pub fn ensure_ready(app: &AppHandle, state: &AppState) -> Result<(), String> {
    let mut guard = state.conn.lock().map_err(error)?;
    if guard.is_some() {
        return Ok(());
    }
    let dir = paths::resolve_dir(app);
    if !dir.join(paths::DB_FILE).is_file() {
        return Err("数据库尚未初始化，请先升级数据格式".to_string());
    }
    *guard = Some(open(&dir)?);
    Ok(())
}

pub fn lock_mut<'a>(state: &'a AppState) -> Result<MutexGuard<'a, Option<Connection>>, String> {
    state.conn.lock().map_err(error)
}

pub fn connection_mut<'a>(
    guard: &'a mut MutexGuard<'_, Option<Connection>>,
) -> Result<&'a mut Connection, String> {
    guard
        .as_mut()
        .ok_or_else(|| "数据库尚未初始化，请先升级数据格式".to_string())
}

pub fn connection_ref<'a>(
    guard: &'a MutexGuard<'_, Option<Connection>>,
) -> Result<&'a Connection, String> {
    guard
        .as_ref()
        .ok_or_else(|| "数据库尚未初始化，请先升级数据格式".to_string())
}

fn current_username(conn: &Connection) -> Option<String> {
    get_setting(conn, "studylens_account")
        .and_then(|value| value.get("username").and_then(Value::as_str).map(str::to_string))
        .or_else(|| crate::rbac::load_snapshot(conn).map(|snapshot| snapshot.username))
}

/// 账号库授予的角色（登录时从 users.enc 的 role 字段写入，缺失按会话角色兼容）。
pub fn account_role(conn: &Connection) -> Option<String> {
    get_setting(conn, "studylens_account")
        .and_then(|value| value.get("role").and_then(Value::as_str).map(str::to_string))
        .or_else(|| crate::rbac::load_snapshot(conn).map(|snapshot| snapshot.role))
}

/// 当前工作台视图：本地角色绑定优先，其次按账号有效权限推导，缺省 student。
pub fn current_role(conn: &Connection) -> String {
    let username = current_username(conn);
    if let Some(username) = username {
        let bound: Option<String> = conn
            .query_row(
                "SELECT role FROM role_bindings WHERE username = ?1",
                [username],
                |row| row.get(0),
            )
            .ok();
        if let Some(role) = bound {
            return role;
        }
    }
    account_role(conn).unwrap_or_else(|| "student".to_string())
}

pub fn set_role_binding(conn: &Connection, username: &str, role: &str) -> Result<(), String> {
    let now = crate::studylens::now_iso();
    conn.execute(
        "INSERT INTO role_bindings (username, role, bound_at, updated_at) VALUES (?1, ?2, ?3, ?3)
         ON CONFLICT(username) DO UPDATE SET role = excluded.role, updated_at = excluded.updated_at",
        rusqlite::params![username, role, now],
    )
    .map_err(error)?;
    // 工作台视图只写入 role_bindings，不覆盖 studylens_account.role（账号库授予的真实角色）
    Ok(())
}

/// 兼容入口：实际鉴权已升级为 RBAC 权限码（内容写入）。
#[allow(dead_code)]
pub fn require_teacher_ready(app: &AppHandle, state: &AppState) -> Result<(), String> {
    crate::rbac::require_permission(app, state, "content:write").map(|_| ())
}

/// 兼容旧调用：按有效权限判定而非工作台视图，前端隐藏入口不构成安全边界。
pub fn require_role(conn: &Connection, expected: &str) -> Result<(), String> {
    let code = match expected {
        "teacher" => "content:write",
        "admin" => "users:read",
        _ => "content:read",
    };
    crate::rbac::require_permission_conn(conn, code).map(|_| ())
}

/// 与前端 `hasContentDoc` 保持一致的“是否有可导出内容”判断。
pub fn content_has_effective_nodes(content: &str) -> bool {
    let Ok(doc) = serde_json::from_str::<Value>(content) else {
        return false;
    };
    let Some(nodes) = doc.get("content").and_then(|value| value.as_array()) else {
        return false;
    };

    nodes.iter().any(
        |node| match node.get("type").and_then(|value| value.as_str()) {
            Some("paragraph") => node
                .get("content")
                .and_then(|value| value.as_array())
                .map(|children| {
                    children.iter().any(|child| {
                        match child.get("type").and_then(|value| value.as_str()) {
                            Some("text") => child
                                .get("text")
                                .and_then(|value| value.as_str())
                                .map(|text| !text.trim().is_empty())
                                .unwrap_or(false),
                            Some("mathInline") => true,
                            _ => false,
                        }
                    })
                })
                .unwrap_or(false),
            Some("mathBlock") => true,
            Some("figure") => node
                .get("attrs")
                .and_then(|attrs| attrs.get("src"))
                .and_then(|value| value.as_str())
                .map(|src| !src.is_empty())
                .unwrap_or(false),
            _ => false,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        ensure_schema(&conn).unwrap();
        conn
    }

    #[test]
    fn creates_schema_once_and_sets_version() {
        let conn = mem();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        ensure_schema(&conn).unwrap();

        let tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('papers','questions','knowledge','settings','meta','practice_cards','practice_logs')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(tables, 7);
    }

    #[test]
    fn upgrades_existing_v1_schema_with_practice_tables() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE papers (id INTEGER PRIMARY KEY AUTOINCREMENT);
             PRAGMA user_version = 1;",
        )
        .unwrap();
        ensure_schema(&conn).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        conn.execute("INSERT INTO questions(id) VALUES (1)", []).unwrap();
        conn.execute(
            "INSERT INTO practice_cards (question_id, due_at) VALUES (1, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
    }

    #[test]
    fn upgrades_v2_schema_to_v3_and_adds_fsrs_columns() {
        let conn = Connection::open_in_memory().unwrap();
        ensure_schema(&conn).unwrap();
        conn.execute("PRAGMA user_version = 2", []).unwrap();
        conn.execute(
            "INSERT INTO questions(id, text) VALUES (1, 'old question')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO practice_cards (question_id, due_at) VALUES (1, '2026-12-31T00:00:00Z')",
            [],
        )
        .unwrap();
        ensure_schema(&conn).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let state: String = conn
            .query_row(
                "SELECT state FROM practice_cards WHERE question_id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(state, "new");
        let text: String = conn
            .query_row("SELECT text FROM questions WHERE id = 1", [], |row| row.get(0))
            .unwrap();
        assert_eq!(text, "old question");
        conn.execute(
            "INSERT INTO decks (title, created_at, updated_at) VALUES ('高数', '2026-12-31', '2026-12-31')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO cards (deck_id, front, created_at, updated_at) VALUES (1, 'F=ma', '2026-12-31', '2026-12-31')",
            [],
        )
        .unwrap();
    }

    #[test]
    fn role_helpers_enforce_rbac_permissions() {
        use crate::rbac::{create_session, ROLE_ADMIN, ROLE_SUPER_ADMIN, ROLE_USER, PRIV_GRANT};

        let conn = mem();
        assert_eq!(current_role(&conn), "student");
        assert!(require_role(&conn, "teacher").is_err());

        create_session(&conn, "ycj", ROLE_ADMIN, None, 1).unwrap();
        assert!(require_role(&conn, "teacher").is_ok());
        assert!(require_role(&conn, "admin").is_ok());
        assert!(crate::rbac::require_permission_conn(&conn, PRIV_GRANT).is_err());

        // 工作台视图切换不授予也不剥夺账号权限
        set_role_binding(&conn, "ycj", "student").unwrap();
        assert_eq!(current_role(&conn), "student");
        assert!(require_role(&conn, "teacher").is_ok());
        set_role_binding(&conn, "ycj", "teacher").unwrap();
        assert_eq!(account_role(&conn).as_deref(), Some("ADMIN"));

        create_session(&conn, "u", ROLE_SUPER_ADMIN, None, 1).unwrap();
        assert!(crate::rbac::require_permission_conn(&conn, PRIV_GRANT).is_ok());

        create_session(&conn, "guest", ROLE_USER, None, 1).unwrap();
        assert!(require_role(&conn, "student").is_ok());
        assert!(require_role(&conn, "teacher").is_err());
    }

    #[test]
    fn cascades_question_delete_with_paper() {
        let conn = mem();
        conn.execute(
            "INSERT INTO papers(id, title, created_at) VALUES (1, 'p', '2026-01-01')",
            [],
        )
        .unwrap();
        conn.execute("INSERT INTO questions(paper_id, text) VALUES (1, 'q')", [])
            .unwrap();
        conn.execute("DELETE FROM papers WHERE id = 1", []).unwrap();
        let left: i64 = conn
            .query_row("SELECT COUNT(*) FROM questions", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn detects_effective_content() {
        let paragraph = r#"{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"题干"}]}]}"#;
        let blank = r#"{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"  "}]}]}"#;
        let math = r#"{"type":"doc","content":[{"type":"mathBlock","attrs":{"latex":"x"}}]}"#;
        let figure =
            r#"{"type":"doc","content":[{"type":"figure","attrs":{"src":"media:abc.jpg"}}]}"#;
        let empty_figure = r#"{"type":"doc","content":[{"type":"figure","attrs":{"src":""}}]}"#;

        assert!(content_has_effective_nodes(paragraph));
        assert!(!content_has_effective_nodes(blank));
        assert!(content_has_effective_nodes(math));
        assert!(content_has_effective_nodes(figure));
        assert!(!content_has_effective_nodes(empty_figure));
        assert!(!content_has_effective_nodes("not json"));
        assert!(!content_has_effective_nodes("{}"));
    }
}
