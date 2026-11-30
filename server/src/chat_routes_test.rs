//! チャット 6 操作の統合テスト（T2 バッチ 2）。
//!
//! 契約 `api/openapi.yaml` の `chat` タグに準拠することを `build_router` 越しに
//! 検証する。観点:
//!
//! - ルーム一覧・メッセージ履歴は**匿名で 200**（契約 `security: []`）
//! - 書き込み系は未認証で 401
//! - ルーム作成は所有者のみ（第三者 403）、名前・説明の長さを検証（400）
//! - メッセージ投稿は 201、`mentions` を抽出する
//! - 編集は投稿者のみ（403）、`If-Match` 不一致は 409、削除済みは 404
//! - 削除は論理削除で 204、`body` が `［削除されました］` に置換され `deleted: true`
//! - 削除は投稿者またはプロジェクト所有者のみ（第三者 403）
//! - 未登録プロジェクトは 404、非公開プロジェクトは匿名に 404（秘匿）
//! - メッセージ一覧のカーソル（不正は 400）
//!
//! 判断: `REF:docs/handoff.md` §4 判断 31。

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use serde_json::Value;
use tower::ServiceExt;

use crate::app_state::AppState;
use crate::ports::{ChatPort, Identity, ProjectVisibility};
use crate::registry::ProjectRecord;
use crate::test_support::{register_test_project, response_text, test_router, test_state};

/// 認証済みセッションのアクセストークンを用意する。
fn login(state: &AppState, handle: &str) -> String {
    let identity = Identity {
        id: format!("u-{handle}"),
        handle: handle.to_string(),
        display_name: handle.to_string(),
        avatar_url: None,
    };
    state
        .sessions
        .create_with_identity(&format!("u-{handle}"), Some(identity))
        .session_id
}

/// プロジェクトを登録する（所有者と公開範囲を指定）。
fn register(state: &AppState, project_id: &str, owner: &str, visibility: ProjectVisibility) {
    register_test_project(state, project_id, "octo/demo");
    let mut record: ProjectRecord = state.projects.get(project_id).expect("登録済み");
    record.owner_handle = owner.to_string();
    record.visibility = visibility;
    state.projects.register(record);
}

fn req(method: &str, path: &str, token: Option<&str>, body: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(path);
    if let Some(t) = token {
        builder = builder.header("authorization", format!("Bearer {t}"));
    }
    match body {
        Some(b) => builder
            .header("content-type", "application/json")
            .body(Body::from(b.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

fn req_if_match(
    method: &str,
    path: &str,
    token: &str,
    body: &str,
    if_match: &str,
) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .header("if-match", format!("\"{if_match}\""))
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn call(router: Router, request: Request<Body>) -> (StatusCode, Value) {
    let resp = router.oneshot(request).await.unwrap();
    let (status, body) = response_text(resp).await;
    (status, serde_json::from_str(&body).unwrap_or(Value::Null))
}

/// テスト用にプロジェクトとルームを用意し、ルーム ID を返す。
async fn setup_room(state: &AppState, token: &str) -> String {
    let (status, body) = call(
        test_router(state.clone()),
        req(
            "POST",
            "/api/v1/projects/prj_c/chat/channels",
            Some(token),
            Some(r#"{"name":"general","description":"雑談"}"#),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "body={body}");
    body["id"].as_str().unwrap().to_string()
}

// ---------------------------------------------------------------------------
// ルーム
// ---------------------------------------------------------------------------

#[tokio::test]
async fn list_channels_is_anonymous() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let token = login(&state, "sora");
    let _room = setup_room(&state, &token).await;

    let (status, body) = call(
        test_router(state),
        req("GET", "/api/v1/projects/prj_c/chat/channels", None, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    let items = body.as_array().expect("配列であること");
    assert_eq!(items.len(), 1);
    // 契約 `ChatChannel` の必須項目。
    for key in ["id", "name", "createdAt"] {
        assert!(items[0].get(key).is_some(), "必須項目 {key}: {body}");
    }
    // 匿名は未読を持たない。
    assert_eq!(items[0]["unreadCount"], 0);
}

#[tokio::test]
async fn create_channel_requires_authentication() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let (status, _) = call(
        test_router(state),
        req(
            "POST",
            "/api/v1/projects/prj_c/chat/channels",
            None,
            Some(r#"{"name":"x"}"#),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn create_channel_is_owner_only() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let other = login(&state, "octo");
    let (status, body) = call(
        test_router(state),
        req(
            "POST",
            "/api/v1/projects/prj_c/chat/channels",
            Some(&other),
            Some(r#"{"name":"x"}"#),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "body={body}");
}

#[tokio::test]
async fn create_channel_validates_name() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let token = login(&state, "sora");
    let router = test_router(state);

    for body in [
        r#"{"name":""}"#,
        r#"{"name":"   "}"#,
        r#"{}"#,
    ] {
        let (status, _) = call(
            router.clone(),
            req(
                "POST",
                "/api/v1/projects/prj_c/chat/channels",
                Some(&token),
                Some(body),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "body={body}");
    }

    // 81 文字のルーム名は 400。
    let long = "あ".repeat(81);
    let (status, _) = call(
        router.clone(),
        req(
            "POST",
            "/api/v1/projects/prj_c/chat/channels",
            Some(&token),
            Some(&format!(r#"{{"name":"{long}"}}"#)),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 201 文字の説明は 400。
    let long_desc = "あ".repeat(201);
    let (status, _) = call(
        router,
        req(
            "POST",
            "/api/v1/projects/prj_c/chat/channels",
            Some(&token),
            Some(&format!(r#"{{"name":"ok","description":"{long_desc}"}}"#)),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn channels_of_private_project_are_hidden() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Private);
    let (status, body) = call(
        test_router(state),
        req("GET", "/api/v1/projects/prj_c/chat/channels", None, None),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "not_found");
}

#[tokio::test]
async fn owners_can_use_chat_of_their_private_project() {
    // 実機検証で見つかった不整合の回帰テスト。所有者は非公開プロジェクトに
    // ルームを作れるのに、直後の一覧・投稿・削除が 404 になっていた。
    let state = test_state();
    register(&state, "prj_c", "octo", ProjectVisibility::Private);
    let token = login(&state, "octo");
    let channel = setup_room(&state, &token).await;

    // 所有者の一覧・履歴は見える。
    let (status, body) = call(
        test_router(state.clone()),
        req(
            "GET",
            "/api/v1/projects/prj_c/chat/channels",
            Some(&token),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    assert_eq!(body.as_array().map(|a| a.len()), Some(1));

    let path = format!("/api/v1/projects/prj_c/chat/channels/{channel}/messages");
    let (status, body) = call(
        test_router(state.clone()),
        req(
            "POST",
            &path,
            Some(&token),
            Some(r#"{"body":"内輪の話"}"#),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "body={body}");
    let message_id = body["id"].as_str().unwrap().to_string();

    let (status, _) = call(
        test_router(state.clone()),
        req("GET", &path, Some(&token), None),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // 編集・削除も所有者（投稿者）として通る。
    let etag = body_etag(&state, "prj_c", &channel, &message_id);
    let (status, _) = call(
        test_router(state.clone()),
        req_if_match(
            "PATCH",
            &format!("{path}/{message_id}"),
            &token,
            r#"{"body":"内輪の話（改）"}"#,
            &etag,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        test_router(state.clone()),
        req(
            "DELETE",
            &format!("{path}/{message_id}"),
            Some(&token),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn non_owners_cannot_see_private_project_chat() {
    let state = test_state();
    register(&state, "prj_c", "octo", ProjectVisibility::Private);
    let owner = login(&state, "octo");
    let channel = setup_room(&state, &owner).await;
    let other = login(&state, "sora");

    // 一覧・履歴は非所有者に 404（存在を秘匿）。
    for path in [
        "/api/v1/projects/prj_c/chat/channels".to_string(),
        format!("/api/v1/projects/prj_c/chat/channels/{channel}/messages"),
    ] {
        let (status, body) = call(
            test_router(state.clone()),
            req("GET", &path, Some(&other), None),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "path={path} body={body}");
    }

    // 投稿も 404（403 で存在を示さない）。
    let (status, _) = call(
        test_router(state.clone()),
        req(
            "POST",
            &format!("/api/v1/projects/prj_c/chat/channels/{channel}/messages"),
            Some(&other),
            Some(r#"{"body":"侵入"}"#),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// ルーム内メッセージの現在の `etag` を取り出す（テスト用の補助）。
fn body_etag(state: &AppState, project_id: &str, channel_id: &str, message_id: &str) -> String {
    let (items, _) = state
        .chat
        .list_messages(project_id, channel_id, None, None, 100)
        .expect("履歴");
    items
        .into_iter()
        .find(|m| m.id == message_id)
        .expect("メッセージ")
        .etag
}

#[tokio::test]
async fn channels_of_unknown_project_are_not_found() {
    let state = test_state();
    let (status, _) = call(
        test_router(state),
        req("GET", "/api/v1/projects/nope/chat/channels", None, None),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// ---------------------------------------------------------------------------
// メッセージ
// ---------------------------------------------------------------------------

#[tokio::test]
async fn post_message_creates_201_and_extracts_mentions() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let token = login(&state, "sora");
    let room = setup_room(&state, &token).await;

    let (status, body) = call(
        test_router(state),
        req(
            "POST",
            &format!("/api/v1/projects/prj_c/chat/channels/{room}/messages"),
            Some(&token),
            Some(r#"{"body":"@octo さん、確認お願いします"}"#),
        ),
    )
    .await;

    assert_eq!(status, StatusCode::CREATED, "body={body}");
    // 契約 `ChatMessage` の必須項目。
    for key in ["id", "channelId", "authorHandle", "body", "deleted", "createdAt"] {
        assert!(body.get(key).is_some(), "必須項目 {key}: {body}");
    }
    assert_eq!(body["authorHandle"], "sora");
    assert_eq!(body["deleted"], false);
    assert_eq!(body["mentions"], serde_json::json!(["octo"]));
    // 未編集は `editedAt` が null（契約は [string, 'null']）。
    assert!(body["editedAt"].is_null());
    assert!(body["etag"].as_str().is_some_and(|s| !s.is_empty()));
}

#[tokio::test]
async fn post_message_requires_authentication_and_validates_body() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let token = login(&state, "sora");
    let room = setup_room(&state, &token).await;
    let path = format!("/api/v1/projects/prj_c/chat/channels/{room}/messages");
    let router = test_router(state);

    // 未認証は 401。
    let (status, _) = call(
        router.clone(),
        req("POST", &path, None, Some(r#"{"body":"x"}"#)),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // 空・欠落・長すぎる本文は 400。
    for body in [r#"{"body":""}"#, r#"{"body":"   "}"#, r#"{}"#] {
        let (status, _) = call(
            router.clone(),
            req("POST", &path, Some(&token), Some(body)),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "body={body}");
    }
    let long = "あ".repeat(4001);
    let (status, _) = call(
        router,
        req(
            "POST",
            &path,
            Some(&token),
            Some(&format!(r#"{{"body":"{long}"}}"#)),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn list_messages_is_anonymous_and_oldest_first() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let token = login(&state, "sora");
    let room = setup_room(&state, &token).await;
    let path = format!("/api/v1/projects/prj_c/chat/channels/{room}/messages");
    for text in ["1 つめ", "2 つめ", "3 つめ"] {
        let (status, _) = call(
            test_router(state.clone()),
            req(
                "POST",
                &path,
                Some(&token),
                Some(&format!(r#"{{"body":"{text}"}}"#)),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
    }

    let (status, body) = call(test_router(state), req("GET", &path, None, None)).await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    let items = body["items"].as_array().unwrap();
    let bodies: Vec<&str> = items.iter().map(|m| m["body"].as_str().unwrap()).collect();
    assert_eq!(bodies, vec!["1 つめ", "2 つめ", "3 つめ"], "古い順");
    assert!(body["nextCursor"].is_null());
}

#[tokio::test]
async fn list_messages_paginates_and_rejects_bad_cursor() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let token = login(&state, "sora");
    let room = setup_room(&state, &token).await;
    let path = format!("/api/v1/projects/prj_c/chat/channels/{room}/messages");
    for i in 0..5 {
        let _ = call(
            test_router(state.clone()),
            req(
                "POST",
                &path,
                Some(&token),
                Some(&format!(r#"{{"body":"m{i}"}}"#)),
            ),
        )
        .await;
    }

    let (status, first) = call(
        test_router(state.clone()),
        req("GET", &format!("{path}?limit=2"), None, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["items"].as_array().unwrap().len(), 2);
    let cursor = first["nextCursor"].as_str().expect("nextCursor");
    // 先頭ページは新しい方の 2 件。
    assert_eq!(first["items"][0]["body"], "m3");
    assert_eq!(first["items"][1]["body"], "m4");

    let (status, second) = call(
        test_router(state.clone()),
        req("GET", &format!("{path}?limit=2&cursor={cursor}"), None, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second["items"][0]["body"], "m1");

    // 不正なカーソルは 400。
    let (status, _) = call(
        test_router(state),
        req("GET", &format!("{path}?cursor=bogus"), None, None),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn messages_of_unknown_channel_are_not_found() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let (status, _) = call(
        test_router(state),
        req(
            "GET",
            "/api/v1/projects/prj_c/chat/channels/cht_999/messages",
            None,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn unread_count_is_visible_to_authenticated_reader() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let sora = login(&state, "sora");
    let octo = login(&state, "octo");
    let room = setup_room(&state, &sora).await;

    // octo が 2 件投稿。
    for text in ["a", "b"] {
        let _ = call(
            test_router(state.clone()),
            req(
                "POST",
                &format!("/api/v1/projects/prj_c/chat/channels/{room}/messages"),
                Some(&octo),
                Some(&format!(r#"{{"body":"{text}"}}"#)),
            ),
        )
        .await;
    }

    // sora から見ると 2 件未読。
    let (status, body) = call(
        test_router(state.clone()),
        req(
            "GET",
            "/api/v1/projects/prj_c/chat/channels",
            Some(&sora),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body[0]["unreadCount"], 2);

    // 先頭ページを読むと既読になり 0 になる。
    let _ = call(
        test_router(state.clone()),
        req(
            "GET",
            &format!("/api/v1/projects/prj_c/chat/channels/{room}/messages"),
            Some(&sora),
            None,
        ),
    )
    .await;
    let (_, body) = call(
        test_router(state),
        req(
            "GET",
            "/api/v1/projects/prj_c/chat/channels",
            Some(&sora),
            None,
        ),
    )
    .await;
    assert_eq!(body[0]["unreadCount"], 0);
}

// ---------------------------------------------------------------------------
// 編集
// ---------------------------------------------------------------------------

#[tokio::test]
async fn edit_message_updates_body_and_etag() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let token = login(&state, "sora");
    let room = setup_room(&state, &token).await;
    let (_, posted) = call(
        test_router(state.clone()),
        req(
            "POST",
            &format!("/api/v1/projects/prj_c/chat/channels/{room}/messages"),
            Some(&token),
            Some(r#"{"body":"before"}"#),
        ),
    )
    .await;
    let id = posted["id"].as_str().unwrap();
    let etag = posted["etag"].as_str().unwrap();

    let (status, body) = call(
        test_router(state),
        req_if_match(
            "PATCH",
            &format!("/api/v1/projects/prj_c/chat/channels/{room}/messages/{id}"),
            &token,
            r#"{"body":"after"}"#,
            etag,
        ),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "body={body}");
    assert_eq!(body["body"], "after");
    assert_ne!(body["etag"], posted["etag"], "版が変わること");
    assert!(!body["editedAt"].is_null(), "編集時刻が入ること");
}

#[tokio::test]
async fn edit_message_rejects_stale_if_match_with_409() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let token = login(&state, "sora");
    let room = setup_room(&state, &token).await;
    let (_, posted) = call(
        test_router(state.clone()),
        req(
            "POST",
            &format!("/api/v1/projects/prj_c/chat/channels/{room}/messages"),
            Some(&token),
            Some(r#"{"body":"x"}"#),
        ),
    )
    .await;
    let id = posted["id"].as_str().unwrap();

    let (status, _) = call(
        test_router(state),
        req_if_match(
            "PATCH",
            &format!("/api/v1/projects/prj_c/chat/channels/{room}/messages/{id}"),
            &token,
            r#"{"body":"y"}"#,
            "deadbeefdeadbeef",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn edit_message_is_author_only() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let sora = login(&state, "sora");
    let octo = login(&state, "octo");
    let room = setup_room(&state, &sora).await;
    let (_, posted) = call(
        test_router(state.clone()),
        req(
            "POST",
            &format!("/api/v1/projects/prj_c/chat/channels/{room}/messages"),
            Some(&sora),
            Some(r#"{"body":"x"}"#),
        ),
    )
    .await;
    let id = posted["id"].as_str().unwrap();

    let (status, body) = call(
        test_router(state),
        req(
            "PATCH",
            &format!("/api/v1/projects/prj_c/chat/channels/{room}/messages/{id}"),
            Some(&octo),
            Some(r#"{"body":"乗っ取り"}"#),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "body={body}");
}

#[tokio::test]
async fn edit_message_requires_authentication() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let token = login(&state, "sora");
    let room = setup_room(&state, &token).await;
    let (status, _) = call(
        test_router(state),
        req(
            "PATCH",
            &format!("/api/v1/projects/prj_c/chat/channels/{room}/messages/msg_0"),
            None,
            Some(r#"{"body":"x"}"#),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

// ---------------------------------------------------------------------------
// 削除
// ---------------------------------------------------------------------------

#[tokio::test]
async fn delete_message_is_logical_and_returns_204() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let token = login(&state, "sora");
    let room = setup_room(&state, &token).await;
    let path = format!("/api/v1/projects/prj_c/chat/channels/{room}/messages");
    let (_, posted) = call(
        test_router(state.clone()),
        req("POST", &path, Some(&token), Some(r#"{"body":"秘密の本文"}"#)),
    )
    .await;
    let id = posted["id"].as_str().unwrap();

    let (status, _) = call(
        test_router(state.clone()),
        req("DELETE", &format!("{path}/{id}"), Some(&token), None),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // 履歴には残り、本文が置換され `deleted: true` になる。
    let (_, list) = call(test_router(state), req("GET", &path, None, None)).await;
    let item = &list["items"][0];
    assert_eq!(item["deleted"], true);
    assert_eq!(item["body"], "［削除されました］");
    assert_eq!(item["mentions"], serde_json::json!([]));
}

#[tokio::test]
async fn delete_message_allows_project_owner_but_not_third_party() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let sora = login(&state, "sora");
    let octo = login(&state, "octo");
    let third = login(&state, "neko");
    let room = setup_room(&state, &sora).await;
    let path = format!("/api/v1/projects/prj_c/chat/channels/{room}/messages");
    let (_, posted) = call(
        test_router(state.clone()),
        req("POST", &path, Some(&octo), Some(r#"{"body":"x"}"#)),
    )
    .await;
    let id = posted["id"].as_str().unwrap();

    // 第三者は 403。
    let (status, _) = call(
        test_router(state.clone()),
        req("DELETE", &format!("{path}/{id}"), Some(&third), None),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // プロジェクト所有者（sora）は他人のメッセージも削除できる。
    let (status, _) = call(
        test_router(state),
        req("DELETE", &format!("{path}/{id}"), Some(&sora), None),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn delete_message_requires_authentication() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let token = login(&state, "sora");
    let room = setup_room(&state, &token).await;
    let (status, _) = call(
        test_router(state),
        req(
            "DELETE",
            &format!("/api/v1/projects/prj_c/chat/channels/{room}/messages/msg_0"),
            None,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn deleted_message_cannot_be_edited() {
    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let token = login(&state, "sora");
    let room = setup_room(&state, &token).await;
    let path = format!("/api/v1/projects/prj_c/chat/channels/{room}/messages");
    let (_, posted) = call(
        test_router(state.clone()),
        req("POST", &path, Some(&token), Some(r#"{"body":"x"}"#)),
    )
    .await;
    let id = posted["id"].as_str().unwrap();
    let _ = call(
        test_router(state.clone()),
        req("DELETE", &format!("{path}/{id}"), Some(&token), None),
    )
    .await;

    let (status, _) = call(
        test_router(state),
        req("PATCH", &format!("{path}/{id}"), Some(&token), Some(r#"{"body":"y"}"#)),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// ---------------------------------------------------------------------------
// メンション通知
// ---------------------------------------------------------------------------

#[tokio::test]
async fn mention_creates_notification_for_registered_user() {
    use crate::ports::NotificationPort;

    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let sora = login(&state, "sora");
    let octo = login(&state, "octo");
    // octo を利用者ストアに載せる（`GET /users/me` 相当）。
    let _ = call(
        test_router(state.clone()),
        req("GET", "/api/v1/users/me", Some(&octo), None),
    )
    .await;
    let room = setup_room(&state, &sora).await;

    let _ = call(
        test_router(state.clone()),
        req(
            "POST",
            &format!("/api/v1/projects/prj_c/chat/channels/{room}/messages"),
            Some(&sora),
            Some(r#"{"body":"@octo 確認お願いします"}"#),
        ),
    )
    .await;

    let (items, _) = state
        .notifications
        .list_notifications("u-octo", None, false, None, 20)
        .await
        .unwrap();
    assert_eq!(items.len(), 1, "メンションで通知が 1 件");
    assert!(items[0].title.contains("@sora"));
}

#[tokio::test]
async fn self_mention_does_not_notify() {
    use crate::ports::NotificationPort;

    let state = test_state();
    register(&state, "prj_c", "sora", ProjectVisibility::Public);
    let sora = login(&state, "sora");
    let _ = call(
        test_router(state.clone()),
        req("GET", "/api/v1/users/me", Some(&sora), None),
    )
    .await;
    let room = setup_room(&state, &sora).await;

    let _ = call(
        test_router(state.clone()),
        req(
            "POST",
            &format!("/api/v1/projects/prj_c/chat/channels/{room}/messages"),
            Some(&sora),
            Some(r#"{"body":"@sora 自分のメモ"}"#),
        ),
    )
    .await;

    let (items, _) = state
        .notifications
        .list_notifications("u-sora", None, false, None, 20)
        .await
        .unwrap();
    assert!(items.is_empty(), "自分へのメンションは通知しない");
}
