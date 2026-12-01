//! `GET`/`PATCH /notifications/settings` の統合テスト（T2 バッチ C-3）。
//!
//! 契約 `getNotificationSettings`・`updateNotificationSettings` に準拠することを
//! `build_router` 越しに検証する。観点:
//!
//! - 未認証は 401
//! - 既定で **27 組**（9 kind × 3 channel）を返し、`in_app` のみ `true`
//! - `PATCH` は upsert（送った組だけ更新、他は据え置き）
//! - `ETag` が返り、内容が変わると変わる。古い `If-Match` は 409
//! - 契約の enum に無い `kind`／`channel` は 400
//! - `in_app=false` にすると通知が作られない（設定が実際に効く）

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use axum::Router;
use serde_json::Value;
use tower::ServiceExt;

use crate::app_state::AppState;
use crate::ports::{Identity, NotificationKind, NotificationPort};
use crate::test_support::{response_text, test_router, test_state};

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

fn req(method: Method, token: Option<&str>, body: Option<&str>, if_match: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri("/api/v1/notifications/settings");
    if let Some(t) = token {
        builder = builder.header("authorization", format!("Bearer {t}"));
    }
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    if let Some(etag) = if_match {
        builder = builder.header("if-match", etag);
    }
    builder
        .body(Body::from(body.unwrap_or_default().to_string()))
        .unwrap()
}

/// ヘッダ（`ETag`・`X-Unread-Count`）も取りたいので生の応答を返す。
async fn call(router: Router, request: Request<Body>) -> (StatusCode, axum::http::HeaderMap, Value) {
    let resp = router.oneshot(request).await.unwrap();
    let headers = resp.headers().clone();
    let (status, body) = response_text(resp).await;
    (status, headers, serde_json::from_str(&body).unwrap_or(Value::Null))
}

#[tokio::test]
async fn settings_require_authentication() {
    let state = test_state();
    for method in [Method::GET, Method::PATCH] {
        let body = (method == Method::PATCH).then_some(r#"{"settings":[]}"#);
        let (status, _, _) = call(test_router(state.clone()), req(method.clone(), None, body, None)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "method={method}");
    }
}

#[tokio::test]
async fn settings_default_to_27_rows_with_in_app_only() {
    let state = test_state();
    let token = login(&state, "octo");
    let (status, headers, body) = call(test_router(state.clone()), req(Method::GET, Some(&token), None, None)).await;

    assert_eq!(status, StatusCode::OK, "body={body}");
    let items = body.as_array().expect("配列");
    assert_eq!(items.len(), 27, "9 kind × 3 channel");

    // 契約の enum の全組み合わせが揃っている。
    let mut pairs: Vec<(String, String)> = items
        .iter()
        .map(|i| (i["kind"].as_str().unwrap().to_string(), i["channel"].as_str().unwrap().to_string()))
        .collect();
    pairs.sort();
    pairs.dedup();
    assert_eq!(pairs.len(), 27, "組み合わせが重複している");

    // 既定は in_app のみ true。
    for item in items {
        let expected = item["channel"] == serde_json::json!("in_app");
        assert_eq!(item["enabled"], serde_json::json!(expected), "item={item}");
    }

    // `ETag` と `X-Unread-Count` が付く。
    assert!(headers.get("etag").is_some(), "ETag が無い");
    assert_eq!(headers.get("x-unread-count").unwrap(), "0");
}

#[tokio::test]
async fn settings_patch_is_upsert_and_keeps_others() {
    let state = test_state();
    let token = login(&state, "octo");
    let (status, _, body) = call(
        test_router(state.clone()),
        req(
            Method::PATCH,
            Some(&token),
            Some(r#"{"settings":[{"kind":"mention","channel":"in_app","enabled":false}]}"#),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    let items = body.as_array().unwrap();
    assert_eq!(items.len(), 27);
    let mentioned = items
        .iter()
        .find(|i| i["kind"] == serde_json::json!("mention") && i["channel"] == serde_json::json!("in_app"))
        .unwrap();
    assert_eq!(mentioned["enabled"], serde_json::json!(false));
    // 送っていない組は既定のまま。
    let other = items
        .iter()
        .find(|i| i["kind"] == serde_json::json!("mention") && i["channel"] == serde_json::json!("email"))
        .unwrap();
    assert_eq!(other["enabled"], serde_json::json!(false));
    let issue = items
        .iter()
        .find(|i| i["kind"] == serde_json::json!("issue_created") && i["channel"] == serde_json::json!("in_app"))
        .unwrap();
    assert_eq!(issue["enabled"], serde_json::json!(true), "据え置き");
}

#[tokio::test]
async fn settings_etag_changes_and_guards_updates() {
    let state = test_state();
    let token = login(&state, "octo");
    let (_, headers, _) = call(test_router(state.clone()), req(Method::GET, Some(&token), None, None)).await;
    let etag = headers.get("etag").unwrap().to_str().unwrap().to_string();

    // 一致する If-Match なら通る。
    let (status, headers2, _) = call(
        test_router(state.clone()),
        req(
            Method::PATCH,
            Some(&token),
            Some(r#"{"settings":[{"kind":"mention","channel":"email","enabled":true}]}"#),
            Some(&etag),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let new_etag = headers2.get("etag").unwrap().to_str().unwrap().to_string();
    assert_ne!(new_etag, etag, "内容が変われば版が変わる");

    // 古い If-Match は 409。
    let (status, _, body) = call(
        test_router(state.clone()),
        req(
            Method::PATCH,
            Some(&token),
            Some(r#"{"settings":[{"kind":"mention","channel":"email","enabled":false}]}"#),
            Some(&etag),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "body={body}");
}

#[tokio::test]
async fn settings_reject_unknown_enum_values() {
    let state = test_state();
    let token = login(&state, "octo");
    let cases = [
        r#"{"settings":[{"kind":"unknown_kind","channel":"in_app","enabled":true}]}"#,
        r#"{"settings":[{"kind":"mention","channel":"sms","enabled":true}]}"#,
    ];
    for body in cases {
        let (status, _, resp) = call(
            test_router(state.clone()),
            req(Method::PATCH, Some(&token), Some(body), None),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "body={body} resp={resp}");
    }
}

#[tokio::test]
async fn settings_are_per_user() {
    let state = test_state();
    let octo = login(&state, "octo");
    let sora = login(&state, "sora");
    call(
        test_router(state.clone()),
        req(
            Method::PATCH,
            Some(&octo),
            Some(r#"{"settings":[{"kind":"mention","channel":"in_app","enabled":false}]}"#),
            None,
        ),
    )
    .await;

    let (_, _, body) = call(test_router(state.clone()), req(Method::GET, Some(&sora), None, None)).await;
    let mentioned = body
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == serde_json::json!("mention") && i["channel"] == serde_json::json!("in_app"))
        .unwrap();
    assert_eq!(mentioned["enabled"], serde_json::json!(true), "他人の設定に影響しない");
}

#[tokio::test]
async fn disabling_in_app_suppresses_notifications() {
    // 設定が「飾り」でないことの検証（emit が実際にスキップする）。
    let state = test_state();
    let token = login(&state, "octo");
    call(
        test_router(state.clone()),
        req(
            Method::PATCH,
            Some(&token),
            Some(
                r#"{"settings":[
                    {"kind":"mention","channel":"in_app","enabled":false},
                    {"kind":"issue_created","channel":"in_app","enabled":false}
                ]}"#,
            ),
            None,
        ),
    )
    .await;

    state
        .notifications
        .emit("u-octo", NotificationKind::Mention, None, None, "題", "本文")
        .await
        .unwrap();
    state
        .notifications
        .emit("u-octo", NotificationKind::IssueCreated, None, None, "題", "本文")
        .await
        .unwrap();
    // 無効にしていない種別は従来どおり作られる（制御実験）。
    state
        .notifications
        .emit("u-octo", NotificationKind::IssueComment, None, None, "題", "本文")
        .await
        .unwrap();

    let (items, _) = state
        .notifications
        .list_notifications("u-octo", None, false, None, 20)
        .await
        .unwrap();
    assert_eq!(items.len(), 1, "無効化した種別だけが抑止される: {items:?}");
    assert_eq!(items[0].kind, NotificationKind::IssueComment);
}

#[tokio::test]
async fn notification_kind_round_trips_through_settings() {
    // 9 種すべてが設定 API で往復できる（`as_str` と `parse_kind` の対応）。
    let state = test_state();
    let token = login(&state, "octo");
    let (_, _, body) = call(test_router(state.clone()), req(Method::GET, Some(&token), None, None)).await;
    let kinds: Vec<String> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap().to_string())
        .collect();
    for kind in kinds {
        let payload = format!(
            r#"{{"settings":[{{"kind":"{kind}","channel":"web_push","enabled":true}}]}}"#
        );
        let (status, _, resp) = call(
            test_router(state.clone()),
            req(Method::PATCH, Some(&token), Some(&payload), None),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "kind={kind} resp={resp}");
    }
}
