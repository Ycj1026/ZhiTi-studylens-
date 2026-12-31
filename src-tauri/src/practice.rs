//! 刷题与记忆曲线复习：SM-2 简化间隔重复 + 复习日志。
//!
//! 借鉴「闪卡 3.0」的主动回忆思路：
//! - 正反面自测、分步揭开、挖空填空、选择题核对都由前端实现；
//! - 本模块只负责可靠落盘每题的复习计划（到期时间、间隔、简易度、连胜/遗忘次数）
//!   与每次作答记录，供「待复习 / 错题重练 / 今日统计」使用。

use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::db::{self, AppState};

const DEFAULT_EASE: f64 = 2.5;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PracticeCardState {
    pub question_id: i64,
    pub due_at: String,
    pub interval_days: i64,
    pub ease: f64,
    pub repetitions: i64,
    pub lapses: i64,
    pub last_result: String,
    pub last_reviewed_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PracticeSummary {
    pub total_questions: i64,
    pub due_count: i64,
    pub new_count: i64,
    pub today_count: i64,
    pub today_again: i64,
    pub today_hard: i64,
    pub today_good: i64,
    pub mastered_count: i64,
    pub wrong_count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PracticeLogItem {
    pub id: i64,
    pub question_id: i64,
    pub result: String,
    pub mode: String,
    pub user_answer: String,
    pub reviewed_at: String,
}

fn error(message: impl std::fmt::Display) -> String {
    message.to_string()
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn iso_from_secs(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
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

fn today_prefix() -> String {
    iso_from_secs(now_secs())[..10].to_string()
}

fn parse_card(row: &rusqlite::Row<'_>) -> rusqlite::Result<PracticeCardState> {
    Ok(PracticeCardState {
        question_id: row.get(0)?,
        due_at: row.get(1)?,
        interval_days: row.get(2)?,
        ease: row.get(3)?,
        repetitions: row.get(4)?,
        lapses: row.get(5)?,
        last_result: row.get(6)?,
        last_reviewed_at: row.get(7)?,
    })
}

const CARD_COLUMNS: &str =
    "question_id, due_at, interval_days, ease, repetitions, lapses, last_result, last_reviewed_at";

/// 纯函数：按 SM-2 简化规则算出下一次复习计划，便于独立测试。
///
/// - `again`：立即回到待复习队列，降低简易度并累加遗忘次数；
/// - `hard`：给一个较短的间隔（首轮 1 天，之后按当前间隔 ×1.2）；
/// - `good`：1 天 → 3 天 → 上一轮间隔 × (ease + 0.05)。
pub fn schedule(prev: PracticeCardState, result: &str, now: i64) -> PracticeCardState {
    let reviewed_at = iso_from_secs(now);
    let (interval_days, ease, repetitions, lapses) = match result {
        "again" => (0, (prev.ease - 0.20).max(1.30), 0, prev.lapses + 1),
        "hard" => {
            let interval = if prev.repetitions <= 1 {
                1
            } else {
                ((prev.interval_days.max(1) as f64) * 1.2)
                    .round()
                    .max(1.0) as i64
            };
            (
                interval,
                (prev.ease - 0.15).max(1.30),
                prev.repetitions.max(1),
                prev.lapses,
            )
        }
        _ => {
            let reps = prev.repetitions + 1;
            let interval = match reps {
                1 => 1,
                2 => 3,
                _ => ((prev.interval_days.max(1) as f64) * (prev.ease + 0.05))
                    .round()
                    .max(3.0) as i64,
            };
            (interval, (prev.ease + 0.05).min(3.00), reps, prev.lapses)
        }
    };
    PracticeCardState {
        question_id: prev.question_id,
        due_at: iso_from_secs(now + interval_days * 86_400),
        interval_days,
        ease: (ease * 100.0).round() / 100.0,
        repetitions,
        lapses,
        last_result: result.to_string(),
        last_reviewed_at: reviewed_at,
    }
}

/// 读取全部复习计划（题量通常数千道，一次返回即可供前端筛选与排序）。
#[tauri::command(async)]
pub fn practice_all(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<PracticeCardState>, String> {
    crate::rbac::require_permission(&app, &state, "practice:read")?;
    let guard = db::lock_mut(&state)?;
    let conn = db::connection_ref(&guard)?;
    let mut stmt = conn
        .prepare(&format!("SELECT {CARD_COLUMNS} FROM practice_cards"))
        .map_err(error)?;
    let rows = stmt
        .query_map([], parse_card)
        .map_err(error)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(error)?;
    Ok(rows)
}

/// 汇总待复习、错题、掌握与今日刷题统计。
#[tauri::command(async)]
pub fn practice_summary(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<PracticeSummary, String> {
    crate::rbac::require_permission(&app, &state, "practice:read")?;
    let guard = db::lock_mut(&state)?;
    let conn = db::connection_ref(&guard)?;
    let now = iso_from_secs(now_secs());
    let today = today_prefix();
    let query = |sql: &str, params: &[&dyn rusqlite::ToSql]| -> Result<i64, String> {
        conn.query_row(sql, params, |row| row.get(0)).map_err(error)
    };
    let total_questions = query("SELECT COUNT(*) FROM questions", &[])?;
    let practiced = query("SELECT COUNT(*) FROM practice_cards", &[])?;
    Ok(PracticeSummary {
        total_questions,
        new_count: (total_questions - practiced).max(0),
        due_count: query("SELECT COUNT(*) FROM practice_cards WHERE due_at <= ?1", &[&now])?,
        today_count: query(
            "SELECT COUNT(*) FROM practice_logs WHERE substr(reviewed_at, 1, 10) = ?1",
            &[&today],
        )?,
        today_again: query(
            "SELECT COUNT(*) FROM practice_logs WHERE substr(reviewed_at, 1, 10) = ?1 AND result = 'again'",
            &[&today],
        )?,
        today_hard: query(
            "SELECT COUNT(*) FROM practice_logs WHERE substr(reviewed_at, 1, 10) = ?1 AND result = 'hard'",
            &[&today],
        )?,
        today_good: query(
            "SELECT COUNT(*) FROM practice_logs WHERE substr(reviewed_at, 1, 10) = ?1 AND result = 'good'",
            &[&today],
        )?,
        mastered_count: query(
            "SELECT COUNT(*) FROM practice_cards WHERE repetitions >= 3 AND interval_days >= 7",
            &[],
        )?,
        wrong_count: query(
            "SELECT COUNT(*) FROM practice_cards WHERE last_result = 'again'",
            &[],
        )?,
    })
}

/// 提交一次作答，按 SM-2 简化规则安排下次复习时间。
/// result: again（忘记/错误）/ hard（模糊）/ good（记住）。
#[tauri::command(async)]
pub fn practice_review(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    question_id: i64,
    result: String,
    mode: String,
    user_answer: String,
) -> Result<PracticeCardState, String> {
    crate::rbac::require_permission(&app, &state, "practice:write")?;
    if !matches!(result.as_str(), "again" | "hard" | "good") {
        return Err("复习结果必须是 again / hard / good".to_string());
    }
    let mode = if mode.trim().is_empty() {
        "quiz".to_string()
    } else {
        mode
    };
    let now = now_secs();
    let reviewed_at = iso_from_secs(now);

    let mut guard = db::lock_mut(&state)?;
    let conn = db::connection_mut(&mut guard)?;
    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM questions WHERE id = ?1",
            [question_id],
            |row| row.get(0),
        )
        .map_err(error)?;
    if exists == 0 {
        return Err(format!("题目 {question_id} 不存在或已被删除"));
    }

    let mut prev = PracticeCardState {
        question_id,
        due_at: reviewed_at.clone(),
        interval_days: 0,
        ease: DEFAULT_EASE,
        repetitions: 0,
        lapses: 0,
        last_result: String::new(),
        last_reviewed_at: String::new(),
    };
    {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {CARD_COLUMNS} FROM practice_cards WHERE question_id = ?1"
            ))
            .map_err(error)?;
        if let Some(found) = stmt
            .query_row([question_id], parse_card)
            .optional()
            .map_err(error)?
        {
            prev = found;
        }
    }

    let card = schedule(prev, &result, now);

    let tx = conn.transaction().map_err(error)?;
    tx.execute(
        "INSERT INTO practice_cards (question_id, due_at, interval_days, ease, repetitions, lapses, last_result, last_reviewed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(question_id) DO UPDATE SET
             due_at = excluded.due_at,
             interval_days = excluded.interval_days,
             ease = excluded.ease,
             repetitions = excluded.repetitions,
             lapses = excluded.lapses,
             last_result = excluded.last_result,
             last_reviewed_at = excluded.last_reviewed_at",
        rusqlite::params![
            card.question_id,
            card.due_at,
            card.interval_days,
            card.ease,
            card.repetitions,
            card.lapses,
            card.last_result,
            card.last_reviewed_at
        ],
    )
    .map_err(error)?;
    tx.execute(
        "INSERT INTO practice_logs (question_id, result, mode, user_answer, reviewed_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![question_id, result, mode, user_answer, reviewed_at],
    )
    .map_err(error)?;
    tx.commit().map_err(error)?;
    Ok(card)
}

/// 重置单题或全部复习进度（不删除题库中的题目本身）。
#[tauri::command(async)]
pub fn practice_reset(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    question_id: Option<i64>,
) -> Result<(), String> {
    crate::rbac::require_permission(&app, &state, "practice:reset")?;
    let guard = db::lock_mut(&state)?;
    let conn = db::connection_ref(&guard)?;
    match question_id {
        Some(id) => {
            conn.execute(
                "DELETE FROM practice_cards WHERE question_id = ?1",
                rusqlite::params![id],
            )
            .map_err(error)?;
        }
        None => {
            conn.execute("DELETE FROM practice_cards", [])
                .map_err(error)?;
            conn.execute("DELETE FROM practice_logs", []).map_err(error)?;
        }
    }
    Ok(())
}

/// 最近作答记录，供刷题页查看错题与复习轨迹。
#[tauri::command(async)]
pub fn practice_logs(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    limit: Option<i64>,
) -> Result<Vec<PracticeLogItem>, String> {
    crate::rbac::require_permission(&app, &state, "practice:read")?;
    let guard = db::lock_mut(&state)?;
    let conn = db::connection_ref(&guard)?;
    let limit = limit.unwrap_or(50).clamp(1, 200);
    let mut stmt = conn
        .prepare(
            "SELECT id, question_id, result, mode, user_answer, reviewed_at
             FROM practice_logs ORDER BY id DESC LIMIT ?1",
        )
        .map_err(error)?;
    let rows = stmt
        .query_map([limit], |row| {
            Ok(PracticeLogItem {
                id: row.get(0)?,
                question_id: row.get(1)?,
                result: row.get(2)?,
                mode: row.get(3)?,
                user_answer: row.get(4)?,
                reviewed_at: row.get(5)?,
            })
        })
        .map_err(error)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(error)?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use rusqlite::Connection;

    fn blank_card(question_id: i64) -> PracticeCardState {
        PracticeCardState {
            question_id,
            due_at: String::new(),
            interval_days: 0,
            ease: DEFAULT_EASE,
            repetitions: 0,
            lapses: 0,
            last_result: String::new(),
            last_reviewed_at: String::new(),
        }
    }

    fn memory_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        db::ensure_schema(&conn).unwrap();
        conn.execute("INSERT INTO questions(id) VALUES (1)", []).unwrap();
        conn
    }

    #[test]
    fn schedule_follows_sm2_progression() {
        let start = 1_700_000_000;
        let card = schedule(schedule(blank_card(1), "good", start), "good", start);
        assert_eq!(card.interval_days, 3);
        assert_eq!(card.repetitions, 2);
        assert_eq!(card.ease, 2.60);

        let card = schedule(card, "good", start);
        assert_eq!(card.interval_days, 8);
        assert_eq!(card.repetitions, 3);
        assert_eq!(card.due_at, iso_from_secs(start + 8 * 86_400));
    }

    #[test]
    fn schedule_again_returns_to_due_queue_and_tracks_lapses() {
        let start = 1_700_000_000;
        let card = schedule(schedule(blank_card(1), "good", start), "again", start);
        assert_eq!(card.interval_days, 0);
        assert_eq!(card.due_at, iso_from_secs(start));
        assert_eq!(card.lapses, 1);
        assert_eq!(card.repetitions, 0);
        assert_eq!(card.ease, 2.35);
    }

    #[test]
    fn schedule_hard_keeps_short_interval() {
        let start = 1_700_000_000;
        let card = schedule(schedule(blank_card(1), "good", start), "hard", start);
        assert_eq!(card.interval_days, 1);
        assert_eq!(card.ease, 2.40);
    }

    #[test]
    fn formats_utc_iso() {
        assert_eq!(iso_from_secs(0), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn schema_cascades_practice_records_on_question_delete() {
        let conn = memory_db();
        let now = iso_from_secs(now_secs());
        let due = iso_from_secs(now_secs() + 86_400);
        conn.execute(
            "INSERT INTO practice_cards (question_id, due_at, interval_days, ease, repetitions, lapses, last_result, last_reviewed_at)
             VALUES (1, ?1, 1, 2.55, 1, 0, 'good', ?2)",
            rusqlite::params![due, now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO practice_logs (question_id, result, mode, user_answer, reviewed_at) VALUES (1, 'good', 'quiz', '', ?1)",
            rusqlite::params![now],
        )
        .unwrap();
        conn.execute("DELETE FROM questions WHERE id = 1", []).unwrap();
        let cards: i64 = conn
            .query_row("SELECT COUNT(*) FROM practice_cards", [], |r| r.get(0))
            .unwrap();
        let logs: i64 = conn
            .query_row("SELECT COUNT(*) FROM practice_logs", [], |r| r.get(0))
            .unwrap();
        assert_eq!((cards, logs), (0, 0));
    }
}
