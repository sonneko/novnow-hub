//! 認可ミドルウェア。
//!
//! Bearer アクセストークンを検証し、無効なら 401 Problem を返す。
//! 設計書 `REF:docs/designs/api.md` §3.2 に準拠（セッション照合はサーバ側で行う）。
//!
//! 検証したセッションはリクエスト拡張（`RequestIdentity`）として挿入し、
//! ルートがハンドル・利用者情報を得られるようにする（判断:
//! `REF:docs/handoff.md` §4 判断 3）。

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;

use crate::app_state::AppState;
use crate::error::ApiError;
use crate::session::Session;

/// ミドルウェアが挿入する、認証済みのセッション。
#[derive(Debug, Clone)]
pub struct RequestIdentity {
    /// 認証済みのセッション。
    pub session: Session,
}

/// 認証を要求するミドルウェア。
pub async fn require_auth(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let headers = request.headers();
    let value = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| ApiError::AuthenticationRequired("認証ヘッダーがありません".into()))?;
    let session_id = value
        .strip_prefix("Bearer ")
        .filter(|t| !t.is_empty())
        .ok_or_else(|| ApiError::AuthenticationRequired("Bearer トークンが無効です".into()))?;
    let session = state
        .sessions
        .verify_access(session_id)
        .ok_or_else(|| ApiError::AuthenticationRequired("セッションが無効です".into()))?;

    // セッション（と紐付いた Identity）をリクエスト拡張へ挿入する。
    let mut request = request;
    request.extensions_mut().insert(RequestIdentity { session });
    Ok(next.run(request).await)
}

/// 認証済み利用者の未読通知件数を `X-Unread-Count` ヘッダとして付与する。
///
/// 契約（`REF:api/openapi.yaml` の `components/headers/X-Unread-Count`）は
/// **2xx 応答 59 件すべて**にこのヘッダを要求し、匿名の応答では付与しないと
/// 定めている。ハンドラごとに足すと漏れが出るため、ルーター全体に 1 回だけ
/// 掛ける（判断 32）。
///
/// - 認証ヘッダが無い・無効な場合は何もしない（匿名扱い。401 にはしない）。
/// - 2xx 以外（エラー応答）には付与しない。
/// - 既にハンドラが設定している場合は上書きする（値は同じ）。
///
/// `RateLimit-*` はここで扱わない。レートリミット機構そのものが未実装で、
/// 値を返すと嘘になるため（判断 32）。
pub async fn unread_count_header(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    // 認証は「任意」。トークンからセッションを引けなければ匿名として通す。
    let user_id = request
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .filter(|t| !t.is_empty())
        .and_then(|t| state.sessions.verify_access(t))
        .and_then(|session| session.identity)
        .map(|identity| identity.id);

    let mut response = next.run(request).await;
    if let Some(user_id) = user_id {
        if response.status().is_success() {
            let unread = state.notifications.unread_count(&user_id);
            if let Ok(value) = axum::http::HeaderValue::from_str(&unread.to_string()) {
                response.headers_mut().insert(
                    axum::http::header::HeaderName::from_static("x-unread-count"),
                    value,
                );
            }
        }
    }
    response
}
