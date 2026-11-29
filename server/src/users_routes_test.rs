//! 利用者像（`/users/*`・`/search/users`）の統合テスト。
//!
//! 契約 `api/openapi.yaml` の `users`／`search` タグの操作に準拠することを
//! `build_router` 越しに検証する（T2 バッチ 1）。観点:
//!
//! - `GET /users/me` は認証必須で、契約 `User` の必須項目を満たす
//! - 認証済みでも `Identity` が無いセッションは 401
//! - `PATCH /users/me` は表示名を更新し、`etag` が変わる（楽観ロック）
//! - `If-Match` が古い場合は 409
//! - 空の `displayName`・上限超過は 400
//! - `GET /users/{handle}` は匿名可で、契約 `PublicUser` を返し**所属情報を含まない**
//! - `GET /users/me/projects` は**非公開も返す**（公開一覧との違い）
//! - `GET /search/users` は `q` 必須で、ハンドル・表示名の部分一致で探せる
//!
//! 判断: `REF:docs/handoff.md` §4 判断 30。

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use serde_json::Value;
use tower::ServiceExt;

use crate::app_state::AppState;
use crate::ports::{Identity, ProjectVisibility};
use crate::registry::ProjectRecord;
use crate::test_support::{
    get_request, register_test_project, response_text, test_router, test_state,
};

/// 認証済みセッションのアクセストークンを用意する。
fn login(state: &AppState, id: &str, handle: &str, display_name: &str) -> String {
    let identity = Identity {
        id: id.to_string(),
        handle: handle.to_string(),
        display_name: display_name.to_string(),
        avatar_url: None,
    };
    state
        .sessions
        .create_with_identity(id, Some(identity))
        .session_id
}

/// `Identity` を持たないセッション（認証は通るが利用者像が無い）。
fn login_without_identity(state: &AppState) -> String {
    state.sessions.create("u-anon").session_id
}

fn patch_request(path: &str, body: &str, token: &str, if_match: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder()
        .method("PATCH")
        .uri(path)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"));
    if let Some(etag) = if_match {
        builder = builder.header("if-match", format!("\"{etag}\""));
    }
    builder.body(Body::from(body.to_string())).unwrap()
}

async fn json_call(router: Router, req: Request<Body>) -> (StatusCode, Value) {
    let resp = router.oneshot(req).await.unwrap();
    let (status, body) = response_text(resp).await;
    (status, serde_json::from_str(&body).unwrap_or(Value::Null))
}

fn register_project(
    state: &AppState,
    project_id: &str,
    owner: &str,
    visibility: ProjectVisibility,
) {
    register_test_project(state, project_id, "octo/demo");
    let mut record: ProjectRecord = state.projects.get(project_id).expect("登録済み");
    record.owner_handle = owner.to_string();
    record.visibility = visibility;
    state.projects.register(record);
}

// ---------------------------------------------------------------------------
// GET /users/me
// ---------------------------------------------------------------------------

#[tokio::test]
async fn get_me_requires_authentication() {
    let state = test_state();
    let (status, _) = json_call(
        test_router(state),
        get_request("/api/v1/users/me"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn get_me_returns_contract_user() {
    let state = test_state();
    let token = login(&state, "u-1", "sora", "そら");
    let (status, body) = json_call(
        test_router(state),
        json_get("/api/v1/users/me", Some(&token)),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "body={body}");
    // 契約 `User` の必須項目。
    for key in ["id", "handle", "displayName", "createdAt"] {
        assert!(body.get(key).is_some(), "必須項目 {key} が無い: {body}");
    }
    assert_eq!(body["id"], "u-1");
    // ハンドルは正規化（小文字）される。
    assert_eq!(body["handle"], "sora");
    assert_eq!(body["displayName"], "そら");
    // `etag` は楽観ロック用に付く。
    assert!(body["etag"].as_str().is_some_and(|s| !s.is_empty()));
    // 契約に無いフィールド（所属等）は返さない。
    assert!(body.get("memberships").is_none());
    assert!(body.get("email").is_none());
}

#[tokio::test]
async fn get_me_without_identity_is_unauthorized() {
    let state = test_state();
    let token = login_without_identity(&state);
    let (status, _) = json_call(
        test_router(state),
        json_get("/api/v1/users/me", Some(&token)),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn get_me_is_idempotent_across_logins() {
    let state = test_state();
    let token = login(&state, "u-1", "sora", "そら");
    let router = test_router(state.clone());
    let (status, first) = json_call(router, json_get("/api/v1/users/me", Some(&token))).await;
    assert_eq!(status, StatusCode::OK);

    // 同じ利用者で別セッション（再ログイン相当）。
    let token2 = login(&state, "u-1", "sora", "そら");
    let (status, second) = json_call(
        test_router(state),
        json_get("/api/v1/users/me", Some(&token2)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["etag"], second["etag"], "再ログインで版が変わってはならない");
}

// ---------------------------------------------------------------------------
// PATCH /users/me
// ---------------------------------------------------------------------------

#[tokio::test]
async fn patch_me_updates_display_name_and_etag() {
    let state = test_state();
    let token = login(&state, "u-1", "sora", "そら");
    let before = json_call(
        test_router(state.clone()),
        json_get("/api/v1/users/me", Some(&token)),
    )
    .await
    .1;

    let (status, body) = json_call(
        test_router(state),
        patch_request(
            "/api/v1/users/me",
            r#"{"displayName":"新しい名前"}"#,
            &token,
            None,
        ),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "body={body}");
    assert_eq!(body["displayName"], "新しい名前");
    assert_ne!(body["etag"], before["etag"], "更新で版が変わること");
    // 未指定の項目は据え置き。
    assert_eq!(body["handle"], "sora");
}

#[tokio::test]
async fn patch_me_rejects_stale_if_match() {
    let state = test_state();
    let token = login(&state, "u-1", "sora", "そら");
    // 先に一度取得して etag を確定させる。
    let _ = json_call(
        test_router(state.clone()),
        json_get("/api/v1/users/me", Some(&token)),
    )
    .await;

    let (status, body) = json_call(
        test_router(state),
        patch_request(
            "/api/v1/users/me",
            r#"{"displayName":"x"}"#,
            &token,
            Some("deadbeefdeadbeef"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "body={body}");
}

#[tokio::test]
async fn patch_me_accepts_matching_if_match() {
    let state = test_state();
    let token = login(&state, "u-1", "sora", "そら");
    let current = json_call(
        test_router(state.clone()),
        json_get("/api/v1/users/me", Some(&token)),
    )
    .await
    .1;
    let etag = current["etag"].as_str().unwrap().to_string();

    let (status, body) = json_call(
        test_router(state),
        patch_request("/api/v1/users/me", r#"{"displayName":"x"}"#, &token, Some(&etag)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    assert_eq!(body["displayName"], "x");
}

#[tokio::test]
async fn patch_me_validates_display_name_and_bio() {
    let state = test_state();
    let token = login(&state, "u-1", "sora", "そら");
    let router = test_router(state);

    // 空の表示名は契約の minLength: 1 に反する。
    let (status, _) = json_call(
        router.clone(),
        patch_request("/api/v1/users/me", r#"{"displayName":""}"#, &token, None),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 81 文字は maxLength: 80 に反する。
    let long = "あ".repeat(81);
    let (status, _) = json_call(
        router.clone(),
        patch_request(
            "/api/v1/users/me",
            &format!(r#"{{"displayName":"{long}"}}"#),
            &token,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 501 文字の bio は maxLength: 500 に反する。
    let long_bio = "あ".repeat(501);
    let (status, _) = json_call(
        router,
        patch_request(
            "/api/v1/users/me",
            &format!(r#"{{"bio":"{long_bio}"}}"#),
            &token,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn patch_me_clears_bio_only_when_explicitly_null() {
    let state = test_state();
    let token = login(&state, "u-1", "sora", "そら");

    let (status, with_bio) = json_call(
        test_router(state.clone()),
        patch_request(
            "/api/v1/users/me",
            r#"{"bio":"自己紹介"}"#,
            &token,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(with_bio["bio"], "自己紹介");

    // 省略なら据え置き。
    let (_, kept) = json_call(
        test_router(state.clone()),
        patch_request("/api/v1/users/me", r#"{"displayName":"y"}"#, &token, None),
    )
    .await;
    assert_eq!(kept["bio"], "自己紹介", "省略時は消えてはならない");

    // 明示的な null は消去。
    let (_, cleared) = json_call(
        test_router(state),
        patch_request("/api/v1/users/me", r#"{"bio":null}"#, &token, None),
    )
    .await;
    assert!(cleared.get("bio").is_none(), "null で消えること: {cleared}");
}

#[tokio::test]
async fn patch_me_requires_authentication() {
    let state = test_state();
    let req = Request::builder()
        .method("PATCH")
        .uri("/api/v1/users/me")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"displayName":"x"}"#))
        .unwrap();
    let (status, _) = json_call(test_router(state), req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

// ---------------------------------------------------------------------------
// GET /users/{handle}
// ---------------------------------------------------------------------------

#[tokio::test]
async fn get_user_by_handle_is_anonymous_and_public_shaped() {
    let state = test_state();
    let token = login(&state, "u-1", "sora", "そら");
    // プロフィールを用意する（初回アクセスでストアに載る）。
    let _ = json_call(
        test_router(state.clone()),
        json_get("/api/v1/users/me", Some(&token)),
    )
    .await;

    let (status, body) = json_call(
        test_router(state),
        get_request("/api/v1/users/sora"),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "body={body}");
    for key in ["id", "handle", "displayName", "createdAt"] {
        assert!(body.get(key).is_some(), "必須項目 {key} が無い: {body}");
    }
    // 公開像は公開作品数を持つ。
    assert_eq!(body["publishedProjectCount"], 0);
    // 契約 `PublicUser` に無いフィールドは返さない。
    assert!(body.get("etag").is_none(), "公開像に etag は含めない");
    assert!(body.get("bio").is_none() || body["bio"].is_null() || body["bio"].is_string());
}

#[tokio::test]
async fn get_user_by_handle_is_case_insensitive_and_counts_published() {
    let state = test_state();
    let token = login(&state, "u-1", "sora", "そら");
    let _ = json_call(
        test_router(state.clone()),
        json_get("/api/v1/users/me", Some(&token)),
    )
    .await;
    register_project(&state, "prj_a", "sora", ProjectVisibility::Public);
    register_project(&state, "prj_b", "sora", ProjectVisibility::Public);
    // 非公開は数えない。
    register_project(&state, "prj_c", "sora", ProjectVisibility::Private);

    let (status, body) = json_call(
        test_router(state),
        get_request("/api/v1/users/SoRa"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    assert_eq!(body["publishedProjectCount"], 2);
}

#[tokio::test]
async fn get_user_by_handle_is_not_found_for_unknown() {
    let state = test_state();
    let (status, body) = json_call(
        test_router(state),
        get_request("/api/v1/users/nobody"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "not_found");
}

// ---------------------------------------------------------------------------
// GET /users/me/projects
// ---------------------------------------------------------------------------

#[tokio::test]
async fn my_projects_includes_private_and_excludes_others() {
    let state = test_state();
    let token = login(&state, "u-1", "sora", "そら");
    register_project(&state, "prj_pub", "sora", ProjectVisibility::Public);
    register_project(&state, "prj_priv", "sora", ProjectVisibility::Private);
    register_project(&state, "prj_arch", "sora", ProjectVisibility::Archived);
    register_project(&state, "prj_other", "octo", ProjectVisibility::Public);

    let (status, body) = json_call(
        test_router(state),
        json_get("/api/v1/users/me/projects", Some(&token)),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "body={body}");
    let ids: Vec<&str> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    // 自分の 3 件（非公開・取り下げ含む）が返り、他人の 1 件は返らない。
    assert_eq!(ids.len(), 3, "ids={ids:?}");
    assert!(ids.contains(&"prj_priv"), "非公開が含まれること: {ids:?}");
    assert!(ids.contains(&"prj_arch"), "取り下げが含まれること: {ids:?}");
    assert!(!ids.contains(&"prj_other"), "他人の作品は含めない: {ids:?}");
}

#[tokio::test]
async fn my_projects_paginates_with_cursor() {
    let state = test_state();
    let token = login(&state, "u-1", "sora", "そら");
    for i in 0..3 {
        register_project(&state, &format!("prj_{i}"), "sora", ProjectVisibility::Public);
    }
    let (status, first) = json_call(
        test_router(state.clone()),
        json_get("/api/v1/users/me/projects?limit=2", Some(&token)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["items"].as_array().unwrap().len(), 2);
    let cursor = first["nextCursor"].as_str().expect("nextCursor があること");

    let (status, second) = json_call(
        test_router(state),
        json_get(
            &format!("/api/v1/users/me/projects?limit=2&cursor={cursor}"),
            Some(&token),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second["items"].as_array().unwrap().len(), 1);
    assert!(second["nextCursor"].is_null());
}

#[tokio::test]
async fn my_projects_rejects_bad_cursor_and_limit() {
    let state = test_state();
    let token = login(&state, "u-1", "sora", "そら");
    let (status, _) = json_call(
        test_router(state.clone()),
        json_get("/api/v1/users/me/projects?cursor=bogus", Some(&token)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = json_call(
        test_router(state),
        json_get("/api/v1/users/me/projects?limit=101", Some(&token)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn my_projects_requires_authentication() {
    let state = test_state();
    let (status, _) = json_call(
        test_router(state),
        get_request("/api/v1/users/me/projects"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn me_is_not_swallowed_by_handle_route() {
    // `/users/me` が `/users/{handle}` に解釈されると 404 になる。
    // 認証済みなら必ず 200 になることを固定する。
    let state = test_state();
    let token = login(&state, "u-1", "sora", "そら");
    let (status, _) = json_call(
        test_router(state),
        json_get("/api/v1/users/me", Some(&token)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

// ---------------------------------------------------------------------------
// GET /search/users
// ---------------------------------------------------------------------------

#[tokio::test]
async fn search_users_query_is_required() {
    let state = test_state();
    for path in ["/api/v1/search/users", "/api/v1/search/users?q=", "/api/v1/search/users?q=%20"] {
        let (status, _) = json_call(test_router(state.clone()), get_request(path)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "path={path}");
    }
}

#[tokio::test]
async fn search_users_matches_handle_and_display_name() {
    let state = test_state();
    // 3 人をストアに載せる（ログイン相当）。
    for (id, handle, name) in [
        ("u-1", "sora", "そら"),
        ("u-2", "sorata", "空田"),
        ("u-3", "octo", "sora midori"),
    ] {
        let token = login(&state, id, handle, name);
        let _ = json_call(
            test_router(state.clone()),
            json_get("/api/v1/users/me", Some(&token)),
        )
        .await;
    }

    // ハンドルの前方一致（sora・sorata）。表示名「sora midori」も当たる。
    let (status, body) = json_call(
        test_router(state.clone()),
        get_request("/api/v1/search/users?q=sora"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={body}");
    let handles: Vec<&str> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["handle"].as_str().unwrap())
        .collect();
    assert!(handles.contains(&"sora"), "handles={handles:?}");
    assert!(handles.contains(&"sorata"), "handles={handles:?}");
    // 表示名一致（sora midori）も拾う。
    assert!(handles.contains(&"octo"), "表示名一致も拾う: {handles:?}");
    // 関連度順（ハンドル前方一致が表示名一致より先）。
    let sora_idx = handles.iter().position(|h| *h == "sora").unwrap();
    let octo_idx = handles.iter().position(|h| *h == "octo").unwrap();
    assert!(sora_idx < octo_idx, "関連度順であること: {handles:?}");

    // 一致しない語は空。
    let (status, body) = json_call(
        test_router(state),
        get_request("/api/v1/search/users?q=zzz"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["items"].as_array().unwrap().is_empty());
    assert!(body["nextCursor"].is_null());
}

#[tokio::test]
async fn search_users_paginates() {
    let state = test_state();
    for i in 0..3 {
        let token = login(&state, &format!("u-{i}"), &format!("sora{i}"), "そら");
        let _ = json_call(
            test_router(state.clone()),
            json_get("/api/v1/users/me", Some(&token)),
        )
        .await;
    }
    let (status, first) = json_call(
        test_router(state.clone()),
        get_request("/api/v1/search/users?q=sora&limit=2"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["items"].as_array().unwrap().len(), 2);
    let cursor = first["nextCursor"].as_str().expect("nextCursor");
    let (status, second) = json_call(
        test_router(state),
        get_request(&format!("/api/v1/search/users?q=sora&limit=2&cursor={cursor}")),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second["items"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn search_users_rejects_long_query() {
    let state = test_state();
    let q = "a".repeat(101);
    let (status, _) = json_call(
        test_router(state),
        get_request(&format!("/api/v1/search/users?q={q}")),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

// ---------------------------------------------------------------------------
// 補助
// ---------------------------------------------------------------------------

fn json_get(path: &str, token: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder().method("GET").uri(path);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    builder.body(Body::empty()).unwrap()
}
