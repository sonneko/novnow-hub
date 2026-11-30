//! `X-Unread-Count` の一律付与の検証（T2 バッチ C-4）。
//!
//! 契約（`components/headers/X-Unread-Count`）は 2xx 応答すべてにこのヘッダを
//! 要求し、匿名の応答では付与しないと定めている。ミドルウェア 1 か所で
//! 実装しているため、**無関係な経路にも一律で効く**ことを確認する。
//!
//! `RateLimit-*` は本バッチでは実装しない（判断 32）。付与されないことも固定する。

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use tower::ServiceExt;

use crate::app_state::AppState;
use crate::ports::{Identity, NotificationKind, NotificationPort};
use crate::test_support::{test_router, test_state};

fn login(state: &AppState, handle: &str) -> String {
    state
        .sessions
        .create_with_identity(
            &format!("u-{handle}"),
            Some(Identity {
                id: format!("u-{handle}"),
                handle: handle.to_string(),
                display_name: handle.to_string(),
                avatar_url: None,
            }),
        )
        .session_id
}

async fn send(
    state: &AppState,
    method: Method,
    path: &str,
    token: Option<&str>,
) -> (StatusCode, Option<String>) {
    let mut builder = Request::builder().method(method).uri(path);
    if let Some(t) = token {
        builder = builder.header("authorization", format!("Bearer {t}"));
    }
    let resp = test_router(state.clone())
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let header = resp
        .headers()
        .get("x-unread-count")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    (status, header)
}

#[tokio::test]
async fn header_is_attached_to_unrelated_authenticated_routes() {
    // 通知とは無関係な経路にも一律で付く（ミドルウェアの証拠）。
    let state = test_state();
    let token = login(&state, "octo");
    let targets = [
        "/api/v1/meta",
        "/api/v1/projects",
        "/api/v1/search/projects?q=x",
        "/api/v1/users/me",
    ];
    for path in targets {
        let (status, header) = send(&state, Method::GET, path, Some(&token)).await;
        assert_eq!(status, StatusCode::OK, "path={path}");
        assert_eq!(header.as_deref(), Some("0"), "path={path}");
    }
}

#[tokio::test]
async fn header_reflects_unread_count() {
    let state = test_state();
    let token = login(&state, "octo");
    for _ in 0..3 {
        state
            .notifications
            .emit("u-octo", NotificationKind::Mention, None, None, "題", "本文")
            .await
            .unwrap();
    }
    // 無関係な経路でも最新の未読件数が出る。
    let (status, header) = send(&state, Method::GET, "/api/v1/meta", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(header.as_deref(), Some("3"));

    // 既存の通知一覧と一致する（二重実装になっていない）。
    let (status, header) = send(&state, Method::GET, "/api/v1/notifications", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(header.as_deref(), Some("3"));
}

#[tokio::test]
async fn header_is_not_attached_for_anonymous() {
    let state = test_state();
    for path in ["/api/v1/meta", "/api/v1/projects"] {
        let (status, header) = send(&state, Method::GET, path, None).await;
        assert_eq!(status, StatusCode::OK, "path={path}");
        assert_eq!(header, None, "匿名に付与してはならない path={path}");
    }
}

#[tokio::test]
async fn header_is_not_attached_for_invalid_token() {
    // 無効なトークンは匿名扱い（401 にもしない。読み取りを壊さない）。
    let state = test_state();
    let (status, header) = send(&state, Method::GET, "/api/v1/meta", Some("bogus")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(header, None);
}

#[tokio::test]
async fn header_is_not_attached_to_error_responses() {
    let state = test_state();
    let token = login(&state, "octo");
    // 404（未登録プロジェクト）。
    let (status, header) = send(&state, Method::GET, "/api/v1/projects/nope", Some(&token)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(header, None, "エラー応答には付与しない");
    // 401（認証必須の経路に無認証）。
    let (status, header) = send(&state, Method::GET, "/api/v1/users/me", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(header, None);
}

#[tokio::test]
async fn rate_limit_headers_are_not_fabricated() {
    // 機構が未実装のヘッダを体裁だけ整えて返さないこと（判断 32）。
    let state = test_state();
    let token = login(&state, "octo");
    let resp = test_router(state.clone())
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/meta")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    for header in ["ratelimit-limit", "ratelimit-remaining", "ratelimit-reset"] {
        assert!(
            resp.headers().get(header).is_none(),
            "{header} を実装していないのに付与している"
        );
    }
}
