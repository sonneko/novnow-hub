//! 利用者像のルーター（設計 §5.2、契約 `users`）。
//!
//! 実装する操作:
//!   - `GET /users/me`（要認証、契約 `getMe`）
//!   - `PATCH /users/me`（要認証、契約 `updateMe`。`If-Match` で楽観ロック）
//!   - `GET /users/{handle}`（匿名可、契約 `getUserByHandle`）
//!   - `GET /users/me/projects`（要認証、契約 `listMyProjects`。非公開も返す）
//!   - `GET /search/users`（匿名可、契約 `searchUsers`）
//!
//! 判断（`REF:docs/handoff.md` §4 判断 30）:
//!   - 利用者像は hub 管理ストア（`REF:server/src/users.rs`）を正とする。
//!     認証のたびに `ensure_from_identity` で冪等に登録する。
//!   - 契約に無いフィールドは返さない。所属情報は公開像に含めない（設計 §5.2）。
//!   - `PATCH` の `displayName` 空文字は契約の `minLength: 1` に反するため 400。
//!   - `bio` は `null` を明示すると消去、省略なら据え置き。

use axum::extract::{Path, Query, State};
use axum::extract::Extension;
use axum::http::HeaderMap;
use axum::Json;
use serde::{Deserialize, Serialize};

use crate::app_state::AppState;
use crate::error::ApiError;
use crate::middleware::RequestIdentity;
use crate::ports::{ProjectVisibility, PublicUser, UserProfile, UserUpdate};
use crate::registry::{self, ProjectRecord};
use crate::routes::projects::{to_project_response, ProjectPageResponse, ProjectResponse};
use crate::routes::shared::{iso8601, map_port_error};

/// 1 ページの既定件数（契約 `limit` の `default: 20`）。
const DEFAULT_PAGE_LIMIT: usize = 20;
/// 1 ページの上限（契約 `limit` の `maximum: 100`）。
const MAX_PAGE_LIMIT: usize = 100;
/// 検索語の上限（契約 `searchUsers` の `maxLength: 100`）。
const MAX_QUERY_CHARS: usize = 100;
/// 表示名の上限（契約 `User.displayName` の `maxLength: 80`）。
const MAX_DISPLAY_NAME_CHARS: usize = 80;
/// 自己紹介の上限（契約 `User.bio` の `maxLength: 500`）。
const MAX_BIO_CHARS: usize = 500;

/// 認証済み利用者の `Identity` から利用者像を用意する。
///
/// ログイン直後はストアに存在しないため、`Identity` を種にして登録する。
/// `Post /projects` などと同じく、`Identity` が無いセッションは 401 とする。
fn ensure_profile(
    state: &AppState,
    identity: &RequestIdentity,
    now: i64,
) -> Result<UserProfile, ApiError> {
    let id = identity
        .session
        .identity
        .as_ref()
        .ok_or_else(|| ApiError::AuthenticationRequired("利用者の情報がありません".into()))?;
    Ok(state.users.ensure_from_identity(
        &id.id,
        &id.handle,
        &id.display_name,
        id.avatar_url.as_deref(),
        now,
    ))
}

/// レスポンス用の利用者像（契約 `User` に準拠、camelCase）。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserResponse {
    pub id: String,
    pub handle: String,
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bio: Option<String>,
    pub created_at: String,
    pub etag: String,
}

/// レスポンス用の公開利用者像（契約 `PublicUser` に準拠、camelCase）。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicUserResponse {
    pub id: String,
    pub handle: String,
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bio: Option<String>,
    pub published_project_count: i64,
    pub created_at: String,
}

/// 公開利用者像のページ（契約 `PublicUserPage`）。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicUserPageResponse {
    pub items: Vec<PublicUserResponse>,
    pub next_cursor: Option<String>,
}

fn to_user_response(profile: &UserProfile) -> UserResponse {
    UserResponse {
        id: profile.id.clone(),
        handle: profile.handle.clone(),
        display_name: profile.display_name.clone(),
        avatar_url: profile.avatar_url.clone(),
        bio: profile.bio.clone(),
        created_at: iso8601(profile.created_at),
        etag: profile.etag.clone(),
    }
}

fn to_public_user_response(public: &PublicUser) -> PublicUserResponse {
    PublicUserResponse {
        id: public.id.clone(),
        handle: public.handle.clone(),
        display_name: public.display_name.clone(),
        avatar_url: public.avatar_url.clone(),
        bio: public.bio.clone(),
        published_project_count: public.published_project_count,
        created_at: iso8601(public.created_at),
    }
}

/// 指定ハンドルの公開作品数を数える（登録簿の走査）。
fn count_published(state: &AppState, handle: &str) -> i64 {
    let target = handle.to_lowercase();
    state
        .projects
        .all()
        .iter()
        .filter(|r| r.visibility == ProjectVisibility::Public)
        .filter(|r| r.owner_handle.to_lowercase() == target)
        .count() as i64
}

/// 利用者像を公開像へ写像する（公開作品数を添える）。
fn to_public(state: &AppState, profile: &UserProfile) -> PublicUser {
    crate::users::to_public_user(profile, count_published(state, &profile.handle))
}

/// `GET /users/me`（要認証）。
pub async fn get_me(
    State(state): State<AppState>,
    Extension(identity): Extension<RequestIdentity>,
) -> Result<Json<UserResponse>, ApiError> {
    let profile = ensure_profile(&state, &identity, registry::now_unix())?;
    Ok(Json(to_user_response(&profile)))
}

/// `PATCH /users/me` のリクエスト本体（契約 `UserUpdate`）。
///
/// `bio` は「省略」と「明示的な null」を区別するため二重 `Option` で受ける。
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserUpdateBody {
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default, deserialize_with = "deserialize_optional_nullable")]
    pub bio: Option<Option<String>>,
}

/// 省略＝`None`（`#[serde(default)]` が効く）、`null`＝`Some(None)`、値あり＝`Some(Some(v))`。
///
/// `Option<Option<String>>` を素で使うと `null` が外側の `None` に潰れて
/// 「省略」と区別できないため、明示的に一段包む。
fn deserialize_optional_nullable<'de, D>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let inner = Option::<String>::deserialize(deserializer)?;
    Ok(Some(inner))
}

/// `PATCH /users/me`（要認証）。`If-Match` で楽観ロックする。
pub async fn update_me(
    State(state): State<AppState>,
    Extension(identity): Extension<RequestIdentity>,
    headers: HeaderMap,
    Json(body): Json<UserUpdateBody>,
) -> Result<Json<UserResponse>, ApiError> {
    let current = ensure_profile(&state, &identity, registry::now_unix())?;

    // 契約の制約を手動で検証する（`displayName` は 1〜80 字）。
    if let Some(name) = &body.display_name {
        let len = name.chars().count();
        if len == 0 {
            return Err(ApiError::ValidationFailed(
                "displayName を空にはできません".into(),
            ));
        }
        if len > MAX_DISPLAY_NAME_CHARS {
            return Err(ApiError::ValidationFailed(format!(
                "displayName は {MAX_DISPLAY_NAME_CHARS} 文字以下にしてください"
            )));
        }
    }
    if let Some(Some(bio)) = &body.bio {
        if bio.chars().count() > MAX_BIO_CHARS {
            return Err(ApiError::ValidationFailed(format!(
                "bio は {MAX_BIO_CHARS} 文字以下にしてください"
            )));
        }
    }
    if let Some(avatar) = &body.avatar_url {
        // 契約は `format: uri`。少なくともスキーム付きの絶対 URL を要求する。
        if !(avatar.starts_with("https://") || avatar.starts_with("http://")) {
            return Err(ApiError::ValidationFailed(
                "avatarUrl は http(s) の絶対 URL を指定してください".into(),
            ));
        }
    }

    let patch = UserUpdate {
        display_name: body.display_name,
        avatar_url: body.avatar_url,
        bio: body.bio,
    };
    let expected_etag = headers
        .get(axum::http::header::IF_MATCH)
        .and_then(|v| v.to_str().ok())
        // `If-Match: "abc"` の引用符を外す。`*` は「任意」なので照合しない。
        .and_then(|v| {
            let trimmed = v.trim().trim_matches('"');
            if trimmed.is_empty() || trimmed == "*" {
                None
            } else {
                Some(trimmed.to_string())
            }
        });

    let updated = state
        .users
        .update(
            &current.id,
            &patch,
            expected_etag.as_deref(),
        )
        .map_err(map_port_error)?;
    Ok(Json(to_user_response(&updated)))
}

/// `GET /users/{handle}`（匿名可）。
pub async fn get_user_by_handle(
    State(state): State<AppState>,
    Path(handle): Path<String>,
) -> Result<Json<PublicUserResponse>, ApiError> {
    let profile = state.users.get_by_handle(&handle).ok_or_else(|| {
        ApiError::NotFound(format!("利用者が見つかりません: {handle}"))
    })?;
    Ok(Json(to_public_user_response(&to_public(&state, &profile))))
}

/// `GET /users/me/projects` のクエリ（契約 `listMyProjects`）。
#[derive(Debug, Deserialize)]
pub struct MyProjectsQuery {
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}

/// `GET /users/me/projects`（要認証）。**非公開のものも返す**。
///
/// 契約は「自分のプロジェクト一覧（非公開含む）」。表示順とカーソルは
/// 公開一覧（`GET /projects`）と同じ規約（`updated_at DESC, id DESC`）に揃え、
/// カーソルの接頭辞だけ `mine:` として公開一覧のカーソルと混同しないようにする。
pub async fn list_my_projects(
    State(state): State<AppState>,
    Extension(identity): Extension<RequestIdentity>,
    Query(params): Query<MyProjectsQuery>,
) -> Result<Json<ProjectPageResponse>, ApiError> {
    let profile = ensure_profile(&state, &identity, registry::now_unix())?;
    let limit = resolve_limit(params.limit)?;

    let owner = profile.handle.to_lowercase();
    let mut items: Vec<ProjectRecord> = state
        .projects
        .all()
        .into_iter()
        .filter(|r| r.owner_handle.to_lowercase() == owner)
        .collect();
    // `updated_at DESC, project_id DESC` の全順序。
    items.sort_by(|a, b| {
        (b.updated_at, b.project_id.clone()).cmp(&(a.updated_at, a.project_id.clone()))
    });

    // カーソルは `mine:{updated_at}:{project_id}`。不正なカーソルは 400。
    let start = match params.cursor.as_deref() {
        None | Some("") => 0,
        Some(raw) => {
            let rest = raw.strip_prefix("mine:").ok_or_else(|| {
                ApiError::ValidationFailed("cursor が不正です".into())
            })?;
            let (ts, id) = rest.split_once(':').ok_or_else(|| {
                ApiError::ValidationFailed("cursor が不正です".into())
            })?;
            let ts: i64 = ts.parse().map_err(|_| {
                ApiError::ValidationFailed("cursor が不正です".into())
            })?;
            // 直前ページの末尾より後ろ（= 小さい側）から再開する。
            items
                .iter()
                .position(|r| (r.updated_at, r.project_id.clone()) < (ts, id.to_string()))
                .unwrap_or(items.len())
        }
    };

    let page: Vec<ProjectRecord> = items.into_iter().skip(start).take(limit + 1).collect();
    let has_next = page.len() > limit;
    let page: Vec<ProjectRecord> = page.into_iter().take(limit).collect();
    let next_cursor = if has_next {
        page.last().map(|r| format!("mine:{}:{}", r.updated_at, r.project_id))
    } else {
        None
    };

    let items: Vec<ProjectResponse> = page
        .iter()
        .map(|r| to_project_response(r, &state.config))
        .collect();
    Ok(Json(ProjectPageResponse { items, next_cursor }))
}

/// `GET /search/users` のクエリ（契約 `searchUsers`）。
#[derive(Debug, Deserialize)]
pub struct SearchUsersQuery {
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}

/// `GET /search/users`（匿名可）。ハンドル・表示名の部分一致で探す。
///
/// 関連度は「ハンドル前方一致 > ハンドル部分一致 > 表示名部分一致」の順。
pub async fn search_users(
    State(state): State<AppState>,
    Query(params): Query<SearchUsersQuery>,
) -> Result<Json<PublicUserPageResponse>, ApiError> {
    let q = params.q.unwrap_or_default();
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return Err(ApiError::ValidationFailed("q を指定してください".into()));
    }
    if q.chars().count() > MAX_QUERY_CHARS {
        return Err(ApiError::ValidationFailed(format!(
            "q は {MAX_QUERY_CHARS} 文字以下にしてください"
        )));
    }
    let limit = resolve_limit(params.limit)?;

    let mut scored: Vec<(i32, PublicUser)> = state
        .users
        .all()
        .into_iter()
        .filter_map(|profile| {
            let handle = profile.handle.to_lowercase();
            let name = profile.display_name.to_lowercase();
            let score = if handle == q {
                300
            } else if handle.starts_with(&q) {
                200
            } else if handle.contains(&q) {
                100
            } else if name.contains(&q) {
                50
            } else {
                return None;
            };
            Some((score, to_public(&state, &profile)))
        })
        .collect();
    // 関連度降順 → ハンドル昇順（全順序）。
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.handle.cmp(&b.1.handle)));

    let start = match params.cursor.as_deref() {
        None | Some("") => 0,
        Some(raw) => {
            let rest = raw.strip_prefix("users:").ok_or_else(|| {
                ApiError::ValidationFailed("cursor が不正です".into())
            })?;
            let (score, handle) = rest.rsplit_once(':').ok_or_else(|| {
                ApiError::ValidationFailed("cursor が不正です".into())
            })?;
            let score: i32 = score.parse().map_err(|_| {
                ApiError::ValidationFailed("cursor が不正です".into())
            })?;
            // 並びは「関連度の降順 → ハンドルの昇順」なので、単純なタプル比較では
            // 表せない。カーソルより**後ろ**に来る最初の位置を明示的に探す。
            scored
                .iter()
                .position(|(s, u)| {
                    *s < score || (*s == score && u.handle.as_str() > handle)
                })
                .unwrap_or(scored.len())
        }
    };

    let page: Vec<(i32, PublicUser)> = scored.into_iter().skip(start).take(limit + 1).collect();
    let has_next = page.len() > limit;
    let page: Vec<(i32, PublicUser)> = page.into_iter().take(limit).collect();
    let next_cursor = if has_next {
        page.last()
            .map(|(s, u)| format!("users:{s}:{}", u.handle))
    } else {
        None
    };

    Ok(Json(PublicUserPageResponse {
        items: page.iter().map(|(_, u)| to_public_user_response(u)).collect(),
        next_cursor,
    }))
}

/// `limit` クエリを検証してページサイズへ解決する（契約 `limit` の範囲）。
fn resolve_limit(raw: Option<u32>) -> Result<usize, ApiError> {
    match raw {
        None => Ok(DEFAULT_PAGE_LIMIT),
        Some(n) => {
            if n < 1 || n > MAX_PAGE_LIMIT as u32 {
                Err(ApiError::ValidationFailed(format!(
                    "limit は 1 以上 {MAX_PAGE_LIMIT} 以下にしてください（{n}）"
                )))
            } else {
                Ok(n as usize)
            }
        }
    }
}
