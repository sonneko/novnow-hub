//! `GET /projects/{projectId}`（プロジェクト詳細）の統合テスト。
//!
//! 契約 `api/openapi.yaml` の `getProject`（`security: []`・200 で `Project`・
//! 404 で `not_found`）に準拠することを `build_router` 越しに検証する。
//!
//! 詳細は読者ビューとプロジェクトページが**最初に叩く**経路であり、
//! これが 404 になると画面全体がエラー表示になる。そのため
//! 「匿名で 200」「応答が契約の `Project` 必須項目を満たす」「保管基盤の語彙を
//! 漏らさない」「一覧と同じ写像で形状が一致する」「未登録・非公開は 404」を
//! 観点として固定する（判断: `REF:docs/handoff.md` §4 判断 29）。

use axum::http::StatusCode;
use axum::Router;
use tower::ServiceExt;

use crate::app_state::AppState;
use crate::ports::ProjectVisibility;
use crate::registry::ProjectRecord;
use crate::test_support::{get_request, register_test_project, response_text, test_router, test_state};

/// 非公開として登録するための補助（`register_test_project` は公開で登録する）。
fn register_with_visibility(state: &AppState, project_id: &str, visibility: ProjectVisibility) {
    register_test_project(state, project_id, "octo/demo");
    let mut record = state.projects.get(project_id).expect("登録済み");
    record.visibility = visibility;
    state.projects.register(record);
}

async fn get_json(router: Router, path: &str) -> (StatusCode, serde_json::Value) {
    let resp = router.oneshot(get_request(path)).await.unwrap();
    let (status, body) = response_text(resp).await;
    (status, serde_json::from_str(&body).unwrap_or(serde_json::Value::Null))
}

// ---------------------------------------------------------------------------
// 正常系
// ---------------------------------------------------------------------------

#[tokio::test]
async fn detail_is_anonymous_and_contract_shaped() {
    let state = test_state();
    register_test_project(&state, "prj_d", "octo/demo");
    let (status, body) = get_json(test_router(state), "/api/v1/projects/prj_d").await;

    assert_eq!(status, StatusCode::OK, "body={body}");

    // 契約 `Project` の必須項目（api/openapi.yaml の required）。
    for key in [
        "id",
        "slug",
        "title",
        "ownerHandle",
        "license",
        "visibility",
        "derivativePolicy",
        "derivativeCount",
        "defaultBranchName",
        "etag",
        "createdAt",
        "updatedAt",
        "publishedUrl",
    ] {
        assert!(body.get(key).is_some(), "必須項目 {key} が無い: {body}");
    }
    assert_eq!(body["id"], serde_json::json!("prj_d"));
    assert_eq!(body["visibility"], serde_json::json!("public"));
    assert!(body["publishedUrl"].as_str().unwrap().contains("prj_d"));
    assert!(body["tags"].is_array());
}

#[tokio::test]
async fn detail_does_not_leak_storage_vocabulary() {
    let state = test_state();
    register_test_project(&state, "prj_leak", "octo/demo");
    let (_, body) = get_json(test_router(state), "/api/v1/projects/prj_leak").await;

    // 保管基盤の語彙（所有者／リポジトリ名・分岐の内部名）を応答に含めない。
    let raw = body.to_string();
    assert!(!raw.contains("octo/demo"), "保管単位名が漏れている: {raw}");
    assert!(!raw.contains("shell"), "保管単位の語彙が漏れている: {raw}");
}

#[tokio::test]
async fn detail_matches_list_item_shape() {
    // 一覧と詳細が同じ写像（`to_project_response`）を使うことを固定する。
    // 形状が分岐するとフロントエンドの型検証が崩れるため。
    let state = test_state();
    register_test_project(&state, "prj_same", "octo/demo");
    let router = test_router(state);

    let (list_status, list) = get_json(router.clone(), "/api/v1/projects").await;
    assert_eq!(list_status, StatusCode::OK);
    let item = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == serde_json::json!("prj_same"))
        .expect("一覧に登録済みプロジェクトが無い")
        .clone();

    let (detail_status, detail) = get_json(router, "/api/v1/projects/prj_same").await;
    assert_eq!(detail_status, StatusCode::OK);
    assert_eq!(detail, item, "一覧の項目と詳細の応答が一致しない");
}

// ---------------------------------------------------------------------------
// 異常系（存在を秘匿する）
// ---------------------------------------------------------------------------

#[tokio::test]
async fn detail_returns_404_for_unknown_project() {
    let (status, body) = get_json(test_router(test_state()), "/api/v1/projects/nope").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], serde_json::json!("not_found"));
}

#[tokio::test]
async fn detail_hides_private_project() {
    let state = test_state();
    register_with_visibility(&state, "prj_priv", ProjectVisibility::Private);
    let (status, body) = get_json(test_router(state), "/api/v1/projects/prj_priv").await;

    assert_eq!(status, StatusCode::NOT_FOUND, "非公開は匿名に秘匿する: {body}");
    assert_eq!(body["code"], serde_json::json!("not_found"));
}

#[tokio::test]
async fn detail_hides_archived_project() {
    let state = test_state();
    register_with_visibility(&state, "prj_arch", ProjectVisibility::Archived);
    let (status, body) = get_json(test_router(state), "/api/v1/projects/prj_arch").await;

    assert_eq!(status, StatusCode::NOT_FOUND, "取り下げ済みも匿名に秘匿する: {body}");
    assert_eq!(body["code"], serde_json::json!("not_found"));
}

#[tokio::test]
async fn detail_rejects_unsupported_methods() {
    // 契約は `get`/`patch`/`delete` のみを定義する。
    //
    // `patch`/`delete` は T2 バッチ C で配線済みで、未認証は認証ゲートで 401。
    // 契約に無い `put` も、同じパスの書き込み用サブルーターに載っているため
    // **認証ゲートが先に効いて 401** になる（405 より手前で弾かれる）。契約に
    // 無いメソッドが「未認証には存在も漏らさない」結果になるので、これは
    // 意図した挙動として固定する。認証済みなら 405 になることも併せて確認する。
    let state = test_state();
    register_test_project(&state, "prj_m", "octo/demo");

    for method in [
        axum::http::Method::PATCH,
        axum::http::Method::DELETE,
        axum::http::Method::PUT,
    ] {
        let resp = test_router(state.clone())
            .oneshot(
                axum::http::Request::builder()
                    .method(method.clone())
                    .uri("/api/v1/projects/prj_m")
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "method={method}");
    }

    // 認証済みなら、契約に無い `put` は 405。
    let token = state
        .sessions
        .create_with_identity(
            "u-octo",
            Some(crate::ports::Identity {
                id: "u-octo".into(),
                handle: "octo".into(),
                display_name: "octo".into(),
                avatar_url: None,
            }),
        )
        .session_id;
    let resp = test_router(state.clone())
        .oneshot(
            axum::http::Request::builder()
                .method(axum::http::Method::PUT)
                .uri("/api/v1/projects/prj_m")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {token}"))
                .body(axum::body::Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::METHOD_NOT_ALLOWED);
}

// 未使用インポート回避のため `ProjectRecord` を型注釈に使う。
#[allow(dead_code)]
fn _assert_record_type(record: &ProjectRecord) -> &str {
    record.shell_id.as_str()
}
