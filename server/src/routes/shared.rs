//! ルーター間で共有する小さなヘルパー。
//!
//! `routes/projects.rs`・`routes/collab.rs`・`routes/verify.rs` はそれぞれ
//! 同等のヘルパーを内部に持つが、本モジュールは後続で追加した
//! 読み取り系（contents／reading／setup／releases）の 4 ルーターで共有する
//! ために置く（既存ルーターの重複解消は本タスクの範囲外）。

use crate::app_state::AppState;
use crate::error::ApiError;
use crate::ports::PortError;
use crate::registry::ProjectRecord;

/// projectId を保管単位名（shell_id）へ解決する。未登録なら 404。
///
/// `REF:docs/designs/api.md` の公開読み取りと同じ扱いとし、GitHub の
/// 語彙（リポジトリ名等）は応答に一切含めない。
pub fn resolve_shell(state: &AppState, project_id: &str) -> Result<String, ApiError> {
    state
        .projects
        .get(project_id)
        .map(|r| r.shell_id)
        .ok_or_else(|| ApiError::NotFound(format!("プロジェクトが見つかりません: {project_id}")))
}

/// projectId から登録簿のレコードへ解決する。未登録なら 404。
pub fn resolve_project(state: &AppState, project_id: &str) -> Result<ProjectRecord, ApiError> {
    state
        .projects
        .get(project_id)
        .ok_or_else(|| ApiError::NotFound(format!("プロジェクトが見つかりません: {project_id}")))
}

/// 公開範囲を加味して、閲覧者がそのプロジェクトを見てよいかを判定する。
///
/// 公開（`public`）は誰でも見られる。非公開（`private`）と取り下げ済み
/// （`archived`）は**所有者にだけ**見せ、匿名・非所有者には存在を秘匿して
/// `404` を返す（`REF:docs/handoff.md` §4 判断 29(b)・判断 32）。
///
/// 所有者の判定はハンドルの大小同一視。チャット（`routes/chat.rs`）で
/// 実装したものを読み取り 4 経路（`tree`／`file`／`reading`／`setup`）と
/// 共用するため本モジュールへ移した（重複実装を作らない）。
pub fn ensure_project_visible(
    record: &ProjectRecord,
    reader: Option<&str>,
    project_id: &str,
) -> Result<(), ApiError> {
    if record.visibility == crate::ports::ProjectVisibility::Public {
        return Ok(());
    }
    let is_owner = reader
        .map(|handle| handle.eq_ignore_ascii_case(&record.owner_handle))
        .unwrap_or(false);
    if is_owner {
        return Ok(());
    }
    Err(ApiError::NotFound(format!(
        "プロジェクトが見つかりません: {project_id}"
    )))
}

/// 認証ヘッダがあればその利用者のハンドルを返す（無効・欠落は匿名扱い）。
///
/// 読み取り系は匿名可（契約 `security: []`）のため、`require_auth` を通さずに
/// 「誰が見ているか」だけを知りたい場面で使う。無効なトークンでも 401 にせず
/// 匿名として通す（読めることを壊さない）。
pub fn optional_handle(state: &AppState, headers: &axum::http::HeaderMap) -> Option<String> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .filter(|t| !t.is_empty())?;
    let session = state.sessions.verify_access(token)?;
    session.identity.map(|identity| identity.handle)
}

/// ポートエラーを API エラーへ写像する。
pub fn map_port_error(e: PortError) -> ApiError {
    match e {
        PortError::NotFound => ApiError::NotFound("対象が見つかりません".into()),
        PortError::Conflict => ApiError::Conflict("競合が発生しました".into()),
        PortError::PermissionDenied => ApiError::PermissionDenied("権限が不足しています".into()),
        PortError::RateLimited => ApiError::RateLimited("レートリミットに達しました".into()),
        PortError::Unavailable => ApiError::UpstreamUnavailable("外部基盤が利用できません".into()),
        PortError::InvalidResponse => ApiError::Internal("外部基盤の応答が不正です".into()),
        PortError::Unknown => ApiError::Internal("不明なエラー".into()),
    }
}

/// UNIX 秒を ISO8601（UTC）へ変換。
pub fn iso8601(unix: i64) -> String {
    chrono::DateTime::from_timestamp(unix, 0)
        .map(|dt| dt.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_default()
}

/// UNIX 秒を日付（UTC・`YYYY-MM-DD`）へ変換。
pub fn iso8601_date(unix: i64) -> String {
    chrono::DateTime::from_timestamp(unix, 0)
        .map(|dt| dt.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{register_test_project, test_state};

    #[test]
    fn resolve_shell_returns_shell_id_for_registered_project() {
        let state = test_state();
        register_test_project(&state, "prj_1", "octo/demo");
        assert_eq!(resolve_shell(&state, "prj_1").unwrap(), "octo/demo");
    }

    #[test]
    fn resolve_shell_is_not_found_for_unknown_project() {
        let state = test_state();
        assert!(matches!(
            resolve_shell(&state, "nope"),
            Err(ApiError::NotFound(_))
        ));
    }

    #[test]
    fn iso8601_date_formats_epoch_day() {
        assert_eq!(iso8601_date(1767225600), "2026-01-01");
    }

    #[test]
    fn iso8601_formats_utc_timestamp() {
        assert_eq!(iso8601(1767225600), "2026-01-01T00:00:00Z");
    }
}
