//! `PATCH`/`DELETE /projects/{projectId}` の統合テスト（T2 バッチ C-1・C-2）。
//!
//! 契約 `api/openapi.yaml` の `updateProject`・`deleteProject` に準拠することを
//! `build_router` 越しに検証する。観点:
//!
//! - 所有者は 200/204、非所有者は 403、未登録は 404、未認証は 401
//! - 部分更新（省略した項目は据え置き、`tags: []` は全消し）
//! - `If-Match` の不一致は 409、一致すれば通る
//! - `etag` がメタの内容から導出され、更新で必ず変わる（判断 32）
//! - `DELETE` は論理削除（`archived`）で冪等。**保管基盤は消さない**
//! - 取り下げ後は匿名の読み取りが 404 になる（C-5 のゲートと接続）
//! - `derivativePolicy` が常に `allowed` 固定だった不備の回帰

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use axum::Router;
use serde_json::Value;
use tower::ServiceExt;

use crate::app_state::AppState;
use crate::ports::{Identity, ProjectVisibility};
use crate::registry::ProjectRecord;
use crate::test_support::{register_test_project, response_text, test_router, test_state};

/// 認証済みセッションのアクセストークンを作る。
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

/// 所有者 `octo` のプロジェクトを登録する（タグ・派生方針・版を持つ）。
fn register(state: &AppState, project_id: &str) -> ProjectRecord {
    register_test_project(state, project_id, "octo/demo");
    let mut record = state.projects.get(project_id).expect("登録済み");
    record.owner_handle = "octo".to_string();
    record.title = "元のタイトル".to_string();
    record.description = Some("元の説明".to_string());
    record.tags = vec!["ファンタジー".to_string()];
    record.derivative_policy = "disallowed".to_string();
    record.updated_at = 1_000;
    record.etag = crate::registry::derive_project_etag(&record);
    state.projects.register(record.clone());
    record
}

fn req(
    method: Method,
    path: &str,
    token: Option<&str>,
    body: Option<&str>,
    if_match: Option<&str>,
) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(path);
    if let Some(t) = token {
        builder = builder.header("authorization", format!("Bearer {t}"));
    }
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    if let Some(etag) = if_match {
        builder = builder.header("if-match", format!("\"{etag}\""));
    }
    builder
        .body(Body::from(body.unwrap_or_default().to_string()))
        .unwrap()
}

async fn call(router: Router, request: Request<Body>) -> (StatusCode, Value) {
    let resp = router.oneshot(request).await.unwrap();
    let (status, body) = response_text(resp).await;
    (status, serde_json::from_str(&body).unwrap_or(Value::Null))
}

// ---------------------------------------------------------------------------
// PATCH
// ---------------------------------------------------------------------------

#[tokio::test]
async fn patch_updates_fields_and_bumps_etag() {
    let state = test_state();
    let before = register(&state, "prj_u");
    let token = login(&state, "octo");

    let (status, body) = call(
        test_router(state.clone()),
        req(
            Method::PATCH,
            "/api/v1/projects/prj_u",
            Some(&token),
            Some(r#"{"title":"新しいタイトル","tags":["SF","ミステリ"]}"#),
            None,
        ),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "body={body}");
    assert_eq!(body["title"], serde_json::json!("新しいタイトル"));
    assert_eq!(body["tags"], serde_json::json!(["SF", "ミステリ"]));
    // 省略した項目は据え置き。
    assert_eq!(body["description"], serde_json::json!("元の説明"));
    assert_eq!(body["license"], serde_json::json!("cc-by"));
    // 版が進む（判断 32 の核心）。
    assert_ne!(body["etag"], serde_json::json!(before.etag));
    assert_eq!(body["id"], serde_json::json!("prj_u"));
    assert_eq!(state.projects.get("prj_u").unwrap().title, "新しいタイトル");
}

#[tokio::test]
async fn patch_with_stale_if_match_is_conflict() {
    let state = test_state();
    register(&state, "prj_u");
    let token = login(&state, "octo");
    let (status, body) = call(
        test_router(state.clone()),
        req(
            Method::PATCH,
            "/api/v1/projects/prj_u",
            Some(&token),
            Some(r#"{"title":"競合"}"#),
            Some("0000000000000000"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "body={body}");
    assert_eq!(body["code"], serde_json::json!("conflict"));
    assert_eq!(state.projects.get("prj_u").unwrap().title, "元のタイトル");
}

#[tokio::test]
async fn patch_with_matching_if_match_succeeds_then_conflicts() {
    let state = test_state();
    let current = register(&state, "prj_u");
    let token = login(&state, "octo");
    let (status, body) = call(
        test_router(state.clone()),
        req(
            Method::PATCH,
            "/api/v1/projects/prj_u",
            Some(&token),
            Some(r#"{"title":"版一致"}"#),
            Some(&current.etag),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={body}");

    // 2 回目は同じ If-Match では通らない（版が進んでいるため）。
    let (status, _) = call(
        test_router(state.clone()),
        req(
            Method::PATCH,
            "/api/v1/projects/prj_u",
            Some(&token),
            Some(r#"{"title":"もう一度"}"#),
            Some(&current.etag),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn patch_is_owner_only() {
    let state = test_state();
    register(&state, "prj_u");
    let other = login(&state, "sora");
    let (status, body) = call(
        test_router(state.clone()),
        req(
            Method::PATCH,
            "/api/v1/projects/prj_u",
            Some(&other),
            Some(r#"{"title":"乗っ取り"}"#),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "body={body}");
    assert_eq!(body["code"], serde_json::json!("permission_denied"));
    assert_eq!(state.projects.get("prj_u").unwrap().title, "元のタイトル");
}

#[tokio::test]
async fn patch_requires_authentication_and_existing_project() {
    let state = test_state();
    register(&state, "prj_u");
    let token = login(&state, "octo");

    let (status, _) = call(
        test_router(state.clone()),
        req(Method::PATCH, "/api/v1/projects/prj_u", None, Some("{}"), None),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = call(
        test_router(state.clone()),
        req(
            Method::PATCH,
            "/api/v1/projects/nope",
            Some(&token),
            Some(r#"{"title":"x"}"#),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn patch_validates_each_field() {
    let state = test_state();
    register(&state, "prj_u");
    let token = login(&state, "octo");
    let long_title = "あ".repeat(121);
    let long_desc = "あ".repeat(501);
    let long_tag = "あ".repeat(51);
    let cases = vec![
        r#"{"title":""}"#.to_string(),
        r#"{"title":"   "}"#.to_string(),
        format!(r#"{{"title":"{long_title}"}}"#),
        format!(r#"{{"description":"{long_desc}"}}"#),
        r#"{"license":"gpl"}"#.to_string(),
        r#"{"visibility":"secret"}"#.to_string(),
        r#"{"derivativePolicy":"maybe"}"#.to_string(),
        r#"{"tags":["a","b","c","d","e","f","g","h","i","j","k"]}"#.to_string(),
        r#"{"tags":[""]}"#.to_string(),
        format!(r#"{{"tags":["{long_tag}"]}}"#),
    ];
    for body in cases {
        let (status, resp) = call(
            test_router(state.clone()),
            req(
                Method::PATCH,
                "/api/v1/projects/prj_u",
                Some(&token),
                Some(&body),
                None,
            ),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "body={body} resp={resp}");
    }
    // 検証に落ちた場合、内容は変わっていない。
    assert_eq!(state.projects.get("prj_u").unwrap().title, "元のタイトル");
}

#[tokio::test]
async fn patch_clears_description_and_tags_when_empty() {
    let state = test_state();
    register(&state, "prj_u");
    let token = login(&state, "octo");
    let (status, body) = call(
        test_router(state.clone()),
        req(
            Method::PATCH,
            "/api/v1/projects/prj_u",
            Some(&token),
            Some(r#"{"description":"","tags":[]}"#),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    assert!(body.get("description").is_none(), "空文字は省略に正規化する");
    assert_eq!(body["tags"], serde_json::json!([]));
    assert_eq!(state.projects.get("prj_u").unwrap().tags.len(), 0);
}

#[tokio::test]
async fn patch_can_change_visibility_both_ways() {
    let state = test_state();
    register(&state, "prj_u");
    let token = login(&state, "octo");

    for target in ["private", "public"] {
        let (status, body) = call(
            test_router(state.clone()),
            req(
                Method::PATCH,
                "/api/v1/projects/prj_u",
                Some(&token),
                Some(&format!(r#"{{"visibility":"{target}"}}"#)),
                None,
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "target={target} body={body}");
        assert_eq!(body["visibility"], serde_json::json!(target));
    }
}

#[tokio::test]
async fn patch_returns_record_derivative_policy() {
    // 従来は常に "allowed" を返していた不備の回帰テスト。
    let state = test_state();
    register(&state, "prj_u");
    let token = login(&state, "octo");
    let (status, body) = call(
        test_router(state.clone()),
        req(
            Method::PATCH,
            "/api/v1/projects/prj_u",
            Some(&token),
            Some(r#"{"derivativePolicy":"allowed-with-conditions"}"#),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    assert_eq!(
        body["derivativePolicy"],
        serde_json::json!("allowed-with-conditions")
    );

    // GET でも保存済みの値が返る。
    let (_, detail) = call(
        test_router(state.clone()),
        req(Method::GET, "/api/v1/projects/prj_u", None, None, None),
    )
    .await;
    assert_eq!(
        detail["derivativePolicy"],
        serde_json::json!("allowed-with-conditions")
    );
}

// ---------------------------------------------------------------------------
// DELETE
// ---------------------------------------------------------------------------

#[tokio::test]
async fn delete_archives_and_is_idempotent() {
    let state = test_state();
    register(&state, "prj_d");
    let token = login(&state, "octo");

    for attempt in 0..2 {
        let (status, _) = call(
            test_router(state.clone()),
            req(Method::DELETE, "/api/v1/projects/prj_d", Some(&token), None, None),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "attempt={attempt}");
    }
    assert_eq!(
        state.projects.get("prj_d").unwrap().visibility,
        ProjectVisibility::Archived
    );
}

#[tokio::test]
async fn delete_hides_project_from_public_reads() {
    let state = test_state();
    register(&state, "prj_d");
    let token = login(&state, "octo");
    call(
        test_router(state.clone()),
        req(Method::DELETE, "/api/v1/projects/prj_d", Some(&token), None, None),
    )
    .await;

    // 公開の詳細から消える（C-5 のゲートと接続）。
    let (status, _) = call(
        test_router(state.clone()),
        req(Method::GET, "/api/v1/projects/prj_d", None, None, None),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // 公開一覧からも消える。
    let (_, page) = call(
        test_router(state.clone()),
        req(Method::GET, "/api/v1/projects", None, None, None),
    )
    .await;
    assert!(
        !page["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == serde_json::json!("prj_d")),
        "取り下げたプロジェクトが一覧に残っている: {page}"
    );
}

#[tokio::test]
async fn delete_does_not_touch_storage_shell() {
    // `delete_project_shell` は実削除（DELETE /repos/{full_name}）を呼ぶため
    // 使わない（判断 32）。保管基盤へ一切アクセスしないことを、到達不能な
    // API ベース URL でも 204 になることで示す。
    let mut config = crate::test_support::test_config();
    config.github_api_base = "http://127.0.0.1:1".to_string();
    let state = crate::build_app_state(config);
    register(&state, "prj_d");
    let token = login(&state, "octo");
    let (status, body) = call(
        test_router(state.clone()),
        req(Method::DELETE, "/api/v1/projects/prj_d", Some(&token), None, None),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "body={body}");
}

#[tokio::test]
async fn delete_is_owner_only() {
    let state = test_state();
    register(&state, "prj_d");
    let other = login(&state, "sora");
    let (status, body) = call(
        test_router(state.clone()),
        req(Method::DELETE, "/api/v1/projects/prj_d", Some(&other), None, None),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "body={body}");
    assert_eq!(
        state.projects.get("prj_d").unwrap().visibility,
        ProjectVisibility::Public
    );
}

#[tokio::test]
async fn delete_requires_authentication_and_existing_project() {
    let state = test_state();
    register(&state, "prj_d");
    let token = login(&state, "octo");

    let (status, _) = call(
        test_router(state.clone()),
        req(Method::DELETE, "/api/v1/projects/prj_d", None, None, None),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = call(
        test_router(state.clone()),
        req(Method::DELETE, "/api/v1/projects/nope", Some(&token), None, None),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn archive_and_patch_reach_the_same_state() {
    // `DELETE` は「archived への遷移」の糖衣。`PATCH` でも同じ状態に到達できる。
    let state = test_state();
    register(&state, "prj_d");
    let token = login(&state, "octo");
    let (status, body) = call(
        test_router(state.clone()),
        req(
            Method::PATCH,
            "/api/v1/projects/prj_d",
            Some(&token),
            Some(r#"{"visibility":"archived"}"#),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    assert_eq!(body["visibility"], serde_json::json!("archived"));

    // 既に archived なので DELETE は何も変えず 204（版も進めない）。
    let before = state.projects.get("prj_d").unwrap();
    let (status, _) = call(
        test_router(state.clone()),
        req(Method::DELETE, "/api/v1/projects/prj_d", Some(&token), None, None),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let after = state.projects.get("prj_d").unwrap();
    assert_eq!(before.etag, after.etag, "冪等: 版も進めない");
}
