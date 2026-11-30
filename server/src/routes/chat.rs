//! チャットのルーター（設計 §5.8、契約 `chat`）。
//!
//! 実装する操作:
//!   - `GET    /projects/{projectId}/chat/channels`（匿名可）
//!   - `POST   /projects/{projectId}/chat/channels`（要認証）
//!   - `GET    /projects/{projectId}/chat/channels/{channelId}/messages`（匿名可）
//!   - `POST   /projects/{projectId}/chat/channels/{channelId}/messages`（要認証）
//!   - `PATCH  /projects/{projectId}/chat/channels/{channelId}/messages/{messageId}`（要認証）
//!   - `DELETE /projects/{projectId}/chat/channels/{channelId}/messages/{messageId}`（要認証）
//!
//! 判断（`REF:docs/handoff.md` §4 判断 31）:
//!   - 意味論は参照実装（`REF:web/server/chat-api.mjs`・`REF:web/server/chat-port.mjs`）と
//!     `REF:web/src/components/pages/ChatPage.svelte` に合わせる。
//!   - **読み取りは匿名可**（契約 `security: []`）。ただし匿名には未読が無いため
//!     `unreadCount` は 0 を返す。未読を数えるにはセッションが必要で、
//!     認証ヘッダがあれば未読を数える（認証は任意）。
//!   - 書き込みは `require_auth` を通す。投稿者判定にはセッションの `Identity` を使う。
//!   - `PUT`／未知のメソッドは 405、未登録プロジェクトは 404。

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;

use crate::app_state::AppState;
use crate::error::ApiError;
use crate::middleware::RequestIdentity;
use crate::ports::{ChatChannel, ChatMessage, ChatPort, PortError};
use crate::registry::now_unix;
use crate::routes::shared::{iso8601, map_port_error, resolve_project};

use axum::extract::Extension;

/// 1 ページの既定件数（契約 `limit` の `default: 20`）。
const DEFAULT_PAGE_LIMIT: usize = 20;
/// 1 ページの上限（契約 `limit` の `maximum: 100`）。
const MAX_PAGE_LIMIT: usize = 100;

/// ルームのレスポンス（契約 `ChatChannel`、camelCase）。
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatChannelResponse {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub unread_count: i64,
    pub created_at: String,
}

/// メッセージのレスポンス（契約 `ChatMessage`、camelCase）。
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessageResponse {
    pub id: String,
    pub channel_id: String,
    pub author_handle: String,
    pub body: String,
    pub mentions: Vec<String>,
    /// 契約 `ChatMessage.editedAt` は `[string, 'null']` のため、未編集は `null`。
    pub edited_at: Option<String>,
    pub deleted: bool,
    pub created_at: String,
    pub etag: String,
}

/// メッセージのページ（契約 `ChatMessagePage`）。
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessagePageResponse {
    pub items: Vec<ChatMessageResponse>,
    pub next_cursor: Option<String>,
}

fn to_channel_response(channel: &ChatChannel) -> ChatChannelResponse {
    ChatChannelResponse {
        id: channel.id.clone(),
        name: channel.name.clone(),
        description: channel.description.clone(),
        unread_count: channel.unread_count,
        created_at: iso8601(channel.created_at),
    }
}

fn to_message_response(message: &ChatMessage) -> ChatMessageResponse {
    ChatMessageResponse {
        id: message.id.clone(),
        channel_id: message.channel_id.clone(),
        author_handle: message.author_handle.clone(),
        body: message.body.clone(),
        mentions: message.mentions.clone(),
        edited_at: message.edited_at.map(iso8601),
        deleted: message.deleted,
        created_at: iso8601(message.created_at),
        etag: message.etag.clone(),
    }
}

/// 任意認証: `Authorization: Bearer` があれば検証してハンドルを返す。
///
/// 契約の読み取り系は `security: []`（匿名可）だが、`unreadCount` を出すには
/// 閲覧者を知る必要がある。**認証ヘッダが無ければ匿名として扱い**（401 にしない）、
/// 無効なトークンが付いていた場合も匿名として扱う（参照実装の `resolveActor` と同じ）。
fn optional_handle(state: &AppState, headers: &HeaderMap) -> Option<String> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .filter(|t| !t.is_empty())?;
    let session = state.sessions.verify_access(token)?;
    session.identity.map(|identity| identity.handle)
}

/// 認証必須ハンドラ用に、セッションからハンドルを取り出す。
fn required_handle(identity: &RequestIdentity) -> Result<String, ApiError> {
    identity
        .session
        .identity
        .as_ref()
        .map(|i| i.handle.clone())
        .ok_or_else(|| ApiError::AuthenticationRequired("利用者の情報がありません".into()))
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

/// ストアの `InvalidResponse` は入力検証の失敗として 400 に写像する。
fn map_chat_error(e: PortError) -> ApiError {
    match e {
        PortError::InvalidResponse => {
            ApiError::ValidationFailed("入力内容が不正です".into())
        }
        other => map_port_error(other),
    }
}

/// 非公開・取り下げ済みプロジェクトのチャットは**所有者にだけ**見せる。
///
/// 匿名・非所有者には存在を秘匿して `404` を返す（公開読み取り系と同じ扱い。
/// `REF:docs/handoff.md` §4 判断 29(b)）。所有者の判定はハンドルの大小同一視。
/// 実機検証で「所有者が自分の非公開プロジェクトにルームを作れるのに、直後の
/// 一覧・投稿が 404 になる」不整合が見つかったため、作成（所有者限定）と
/// 読み取り・投稿の可否判定をこの 1 か所に揃えた。
fn ensure_project_visible(
    record: &crate::registry::ProjectRecord,
    reader: Option<&str>,
    project_id: &str,
) -> Result<(), ApiError> {
    if record.visibility == crate::ports::ProjectVisibility::Public {
        return Ok(());
    }
    let is_owner = reader
        .map(|handle| handle.to_lowercase() == record.owner_handle.to_lowercase())
        .unwrap_or(false);
    if is_owner {
        return Ok(());
    }
    Err(ApiError::NotFound(format!(
        "プロジェクトが見つかりません: {project_id}"
    )))
}

// ---------------------------------------------------------------------------
// GET /projects/{projectId}/chat/channels
// ---------------------------------------------------------------------------

/// `GET /projects/{projectId}/chat/channels`（匿名可）。
pub async fn list_channels(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Vec<ChatChannelResponse>>, ApiError> {
    let record = resolve_project(&state, &project_id)?;
    // 非公開・取り下げ済みは匿名・非所有者に存在を秘匿する（所有者は読める）。
    let reader = optional_handle(&state, &headers);
    ensure_project_visible(&record, reader.as_deref(), &project_id)?;
    let channels = state
        .chat
        .list_channels(&project_id, reader.as_deref())
        .map_err(map_chat_error)?;
    Ok(Json(channels.iter().map(to_channel_response).collect()))
}

/// `POST /projects/{projectId}/chat/channels` の本体（契約 `createChatChannel`）。
#[derive(Debug, serde::Deserialize)]
pub struct CreateChannelBody {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

/// `POST /projects/{projectId}/chat/channels`（要認証）。
pub async fn create_channel(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Extension(identity): Extension<RequestIdentity>,
    Json(body): Json<CreateChannelBody>,
) -> Result<Response, ApiError> {
    let record = resolve_project(&state, &project_id)?;
    // ルーム作成は所有者・協働者の操作。第三者は 403。
    let actor = required_handle(&identity)?;
    if record.owner_handle.to_lowercase() != actor.to_lowercase() {
        return Err(ApiError::PermissionDenied(
            "ルームを作成する権限がありません".into(),
        ));
    }
    let name = body.name.trim();
    if name.is_empty() {
        return Err(ApiError::ValidationFailed(
            "name を指定してください".into(),
        ));
    }
    if name.chars().count() > crate::chat::MAX_CHANNEL_NAME_CHARS {
        return Err(ApiError::ValidationFailed(format!(
            "name は {} 文字以下にしてください",
            crate::chat::MAX_CHANNEL_NAME_CHARS
        )));
    }
    if body
        .description
        .as_deref()
        .is_some_and(|d| d.chars().count() > crate::chat::MAX_CHANNEL_DESCRIPTION_CHARS)
    {
        return Err(ApiError::ValidationFailed(format!(
            "description は {} 文字以下にしてください",
            crate::chat::MAX_CHANNEL_DESCRIPTION_CHARS
        )));
    }
    let channel = state
        .chat
        .create_channel(
            &project_id,
            name,
            body.description.as_deref(),
            now_unix(),
        )
        .map_err(map_chat_error)?;
    Ok((StatusCode::CREATED, Json(to_channel_response(&channel))).into_response())
}

// ---------------------------------------------------------------------------
// GET /projects/{projectId}/chat/channels/{channelId}/messages
// ---------------------------------------------------------------------------

/// `GET .../messages` のクエリ（契約 `listChatMessages`）。
#[derive(Debug, serde::Deserialize)]
pub struct ListMessagesQuery {
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}

/// `GET /projects/{projectId}/chat/channels/{channelId}/messages`（匿名可）。
pub async fn list_messages(
    State(state): State<AppState>,
    Path((project_id, channel_id)): Path<(String, String)>,
    Query(params): Query<ListMessagesQuery>,
    headers: HeaderMap,
) -> Result<Json<ChatMessagePageResponse>, ApiError> {
    let record = resolve_project(&state, &project_id)?;
    let limit = resolve_limit(params.limit)?;
    let reader = optional_handle(&state, &headers);
    ensure_project_visible(&record, reader.as_deref(), &project_id)?;
    let (items, next_cursor) = state
        .chat
        .list_messages(
            &project_id,
            &channel_id,
            reader.as_deref(),
            params.cursor.as_deref(),
            limit,
        )
        .map_err(map_chat_error)?;
    Ok(Json(ChatMessagePageResponse {
        items: items.iter().map(to_message_response).collect(),
        next_cursor,
    }))
}

// ---------------------------------------------------------------------------
// POST /projects/{projectId}/chat/channels/{channelId}/messages
// ---------------------------------------------------------------------------

/// `POST .../messages` の本体（契約 `postChatMessage`）。
#[derive(Debug, serde::Deserialize)]
pub struct PostMessageBody {
    #[serde(default)]
    pub body: String,
}

/// `POST /projects/{projectId}/chat/channels/{channelId}/messages`（要認証）。
pub async fn post_message(
    State(state): State<AppState>,
    Path((project_id, channel_id)): Path<(String, String)>,
    Extension(identity): Extension<RequestIdentity>,
    Json(body): Json<PostMessageBody>,
) -> Result<Response, ApiError> {
    let record = resolve_project(&state, &project_id)?;
    let actor = required_handle(&identity)?;
    ensure_project_visible(&record, Some(&actor), &project_id)?;
    let text = body.body.trim();
    if text.is_empty() {
        return Err(ApiError::ValidationFailed(
            "body を指定してください".into(),
        ));
    }
    if text.chars().count() > crate::chat::MAX_BODY_CHARS {
        return Err(ApiError::ValidationFailed(format!(
            "body は {} 文字以下にしてください",
            crate::chat::MAX_BODY_CHARS
        )));
    }
    let posted = state
        .chat
        .post_message(&project_id, &channel_id, &actor, text, now_unix())
        .map_err(map_chat_error)?;
    // メンションされた利用者へ通知をファンアウトする（設計 §5.8）。
    // 通知の宛先解決は T2 バッチ 3（通知設定）以降に拡張するため、ここでは
    // 宛先が存在する利用者のみに送る（未登録ハンドルは黙って落とす）。
    for recipient in &posted.recipients {
        if let Some(profile) = state.users.get_by_handle(recipient) {
            if profile.handle.to_lowercase() == actor.to_lowercase() {
                continue;
            }
            use crate::ports::{NotificationKind, NotificationPort};
            let title = format!("@{actor} さんからのメンション");
            let body_text: String = posted.message.body.chars().take(200).collect();
            let _ = state
                .notifications
                .emit(
                    &profile.id,
                    NotificationKind::Mention,
                    Some(&project_id),
                    Some(&record.title),
                    &title,
                    &body_text,
                )
                .await;
        }
    }
    Ok((StatusCode::CREATED, Json(to_message_response(&posted.message))).into_response())
}

// ---------------------------------------------------------------------------
// PATCH / DELETE .../messages/{messageId}
// ---------------------------------------------------------------------------

/// `PATCH .../messages/{messageId}` の本体（契約 `editChatMessage`）。
#[derive(Debug, serde::Deserialize)]
pub struct EditMessageBody {
    #[serde(default)]
    pub body: String,
}

/// `If-Match` ヘッダを正規化する（引用符を外す。`*` は照合しない）。
fn normalize_if_match(headers: &HeaderMap) -> Option<String> {
    headers
        .get(axum::http::header::IF_MATCH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            let trimmed = v.trim().trim_matches('"');
            if trimmed.is_empty() || trimmed == "*" {
                None
            } else {
                Some(trimmed.to_string())
            }
        })
}

/// `PATCH /projects/{projectId}/chat/channels/{channelId}/messages/{messageId}`（要認証）。
#[allow(clippy::too_many_arguments)]
pub async fn edit_message(
    State(state): State<AppState>,
    Path((project_id, channel_id, message_id)): Path<(String, String, String)>,
    Extension(identity): Extension<RequestIdentity>,
    headers: HeaderMap,
    Json(body): Json<EditMessageBody>,
) -> Result<Json<ChatMessageResponse>, ApiError> {
    let record = resolve_project(&state, &project_id)?;
    let actor = required_handle(&identity)?;
    ensure_project_visible(&record, Some(&actor), &project_id)?;
    let text = body.body.trim();
    if text.is_empty() {
        return Err(ApiError::ValidationFailed(
            "body を指定してください".into(),
        ));
    }
    if text.chars().count() > crate::chat::MAX_BODY_CHARS {
        return Err(ApiError::ValidationFailed(format!(
            "body は {} 文字以下にしてください",
            crate::chat::MAX_BODY_CHARS
        )));
    }
    let expected = normalize_if_match(&headers);
    let edited = state
        .chat
        .edit_message(
            &project_id,
            &channel_id,
            &message_id,
            &actor,
            text,
            expected.as_deref(),
            now_unix(),
        )
        .map_err(map_chat_error)?;
    Ok(Json(to_message_response(&edited)))
}

/// `DELETE /projects/{projectId}/chat/channels/{channelId}/messages/{messageId}`（要認証）。
pub async fn delete_message(
    State(state): State<AppState>,
    Path((project_id, channel_id, message_id)): Path<(String, String, String)>,
    Extension(identity): Extension<RequestIdentity>,
) -> Result<StatusCode, ApiError> {
    let record = resolve_project(&state, &project_id)?;
    let actor = required_handle(&identity)?;
    ensure_project_visible(&record, Some(&actor), &project_id)?;
    // プロジェクト所有者は他人のメッセージも削除できる（契約の概要）。
    let is_owner = record.owner_handle.to_lowercase() == actor.to_lowercase();
    state
        .chat
        .delete_message(&project_id, &channel_id, &message_id, &actor, is_owner)
        .map_err(map_chat_error)?;
    Ok(StatusCode::NO_CONTENT)
}
