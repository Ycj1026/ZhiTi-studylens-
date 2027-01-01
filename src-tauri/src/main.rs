#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod db;
mod listening;
mod mcp;
mod media;
mod migrate;
mod paths;
mod practice;
mod rbac;
mod secrets;
mod source_files;
mod storage_cmd;
mod store;
mod studylens;
mod window;

use tauri::Manager;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(db::AppState::default())
        .manage(mcp::McpState::default())
        .setup(|app| {
            if let Some(main) = app.get_webview_window("main") {
                window::fit_and_show(&main);
            }
            // MCP 服务：失败只记录状态，不影响软件正常启动
            let _ = mcp::start(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            storage_cmd::storage_state,
            storage_cmd::storage_migrate,
            storage_cmd::storage_change_dir,
            storage_cmd::storage_size,
            storage_cmd::storage_open_dir,
            storage_cmd::storage_backup,
            storage_cmd::db_info,
            storage_cmd::export_write_file,
            store::papers_list,
            store::paper_save,
            store::paper_remove,
            store::questions_list,
            store::question_get,
            store::question_save,
            store::question_remove,
            store::questions_clear,
            store::knowledge_list,
            store::knowledge_save,
            store::knowledge_remove,
            store::knowledge_clear,
            store::settings_get,
            store::settings_set,
            store::library_clear,
            media::media_put,
            media::media_get,
            media::media_gc,
            source_files::source_save,
            source_files::source_read,
            source_files::source_remove,
            secrets::secret_ai_key_get,
            secrets::secret_ai_key_set,
            secrets::secret_ai_key_delete,
            mcp::mcp_status,
            mcp::mcp_set_enabled,
            mcp::mcp_set_port,
            mcp::mcp_regenerate_token,
            studylens::studylens_catalog,
            studylens::studylens_import_shared,
            studylens::studylens_remove_shared,
            studylens::studylens_login,
            studylens::studylens_logout,
            studylens::role_current,
            studylens::role_switch,
            studylens::auth_state,
            studylens::auth_catalog,
            studylens::auth_role_templates_get,
            studylens::auth_role_templates_set,
            studylens::auth_users_list,
            studylens::auth_user_permissions_set,
            studylens::auth_sessions_list,
            studylens::auth_session_revoke,
            studylens::studylens_cloud_push,
            studylens::studylens_cloud_pull,
            practice::practice_all,
            practice::practice_summary,
            practice::practice_review,
            practice::practice_reset,
            practice::practice_logs,
            listening::listening_http_request,
            listening::listening_keys_get,
            listening::listening_keys_set
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
