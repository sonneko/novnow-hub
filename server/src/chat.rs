//! チャットの hub 管理ストア（設計 §5.8）。
//!
//! 契約 `ChatChannel` / `ChatMessage` をインメモリで保持する。チャットデータは
//! **hub 管理ストアにのみ**保存し、外部基盤へは送らない（設計 §5.8）。
//!
//! 意味論は参照実装（`REF:web/server/chat-port.mjs`）に合わせる。独自の仕様を
//! 発明しないため、次の 4 点をそのまま踏襲する。
//!
//! 1. **論理削除**: 本文を `［削除されました］` に置換し `deleted` を立てる。
//!    行は残すため、履歴には削除済みの痕跡が残る。
//! 2. **メンション抽出**: `@handle` を本文から拾い、重複を除いて出現順に保持する。
//! 3. **版識別子（`etag`）**: 本文・編集日時・作成日時・削除状態から導出し、
//!    見える状態が変われば必ず変わる（`If-Match` の照合に使う）。
//! 4. **`unreadCount`**: 「自分以外の未削除メッセージのうち、既読位置より後」の件数。
//!    既読位置はメッセージ一覧の**先頭ページ**を読んだ時に前進する。
//!
//! 永続化はしない（登録簿・通知・リリース・利用者像と同じ方針。判断 2・30・31）。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::RwLock;

use crate::ports::{
    ChatChannel, ChatMessage, ChatPort, ChatPostResult, PortError,
};

/// 共有されるチャットストア。
pub type SharedChatStore = std::sync::Arc<ChatStore>;

/// 論理削除時に本文を置き換える固定文言（参照実装と同じ）。
pub const DELETED_BODY: &str = "［削除されました］";

/// 本文の上限（契約 `ChatMessage.body` の `maxLength: 4000`）。
pub const MAX_BODY_CHARS: usize = 4000;
/// ルーム名の上限（契約 `ChatChannel.name` の `maxLength: 80`）。
pub const MAX_CHANNEL_NAME_CHARS: usize = 80;
/// ルーム説明の上限（契約 `ChatChannel.description` の `maxLength: 200`）。
pub const MAX_CHANNEL_DESCRIPTION_CHARS: usize = 200;

/// 内部で保持するメッセージ（版識別子を都度導出するため生の値を持つ）。
#[derive(Debug, Clone)]
struct StoredMessage {
    id: String,
    channel_id: String,
    author_handle: String,
    body: String,
    mentions: Vec<String>,
    /// 編集時刻（epoch 秒）。未編集は `None`。
    edited_at: Option<i64>,
    deleted: bool,
    /// 作成時刻（epoch 秒）。
    created_at: i64,
}

impl StoredMessage {
    fn to_port_message(&self) -> ChatMessage {
        ChatMessage {
            id: self.id.clone(),
            channel_id: self.channel_id.clone(),
            author_handle: self.author_handle.clone(),
            body: self.body.clone(),
            mentions: self.mentions.clone(),
            edited_at: self.edited_at,
            deleted: self.deleted,
            created_at: self.created_at,
            etag: message_version(self),
        }
    }
}

/// 内部で保持するルーム。
#[derive(Debug, Clone)]
struct StoredChannel {
    id: String,
    project_id: String,
    name: String,
    description: Option<String>,
    created_at: i64,
}

/// 既読位置（利用者 × ルーム）。
#[derive(Debug, Clone)]
struct ReadPosition {
    /// 最後に読んだメッセージの (created_at, id)。
    created_at: i64,
    message_id: String,
}

/// メッセージの版識別子を導出する（参照実装 `messageVersion` と同じ入力）。
///
/// 参照実装は SHA-256 で base64url を返すが、本実装は同時更新の検出にのみ
/// 使うため FNV-1a 64bit の 16 進表記とする（暗号学的強度は不要。判断 30(c)・31(c)）。
/// **入力（本文・編集日時・作成日時・削除状態・ID）は参照実装と同一**にし、
/// 見える状態が変われば必ず値が変わることを保証する。
fn message_version(message: &StoredMessage) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    feed(message.id.as_bytes());
    feed(b"\n");
    feed(message.body.as_bytes());
    feed(b"\n");
    match message.edited_at {
        Some(t) => feed(t.to_string().as_bytes()),
        None => feed(b""),
    }
    feed(b"\n");
    feed(message.created_at.to_string().as_bytes());
    feed(b"\n");
    feed(if message.deleted { b"1" } else { b"0" });
    format!("{hash:016x}")
}

/// 本文から `@handle` を抽出する（参照実装 `extractMentions` と同じ規則）。
///
/// 単語の途中（`foo@bar`）は拾わず、末尾の `.` と `-` は切り落とす。
/// 重複は最初の表記を残して除く（大文字小文字を同一視）。
pub fn extract_mentions(body: &str) -> Vec<String> {
    let chars: Vec<char> = body.chars().collect();
    let mut found: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c != '@' {
            i += 1;
            continue;
        }
        // `@` の直前が単語構成文字なら、メールアドレス等の一部とみなして拾わない。
        let boundary_ok = if i == 0 {
            true
        } else {
            let prev = chars[i - 1];
            !(prev.is_alphanumeric() || prev == '_' || prev == '.' || prev == '+')
        };
        if !boundary_ok {
            i += 1;
            continue;
        }
        // 直後は「文字・数字・_」で始まる必要がある。
        let mut j = i + 1;
        if j >= chars.len() || !(chars[j].is_alphanumeric() || chars[j] == '_') {
            i += 1;
            continue;
        }
        // 以降は「文字・数字・_・.・-」を最大 64 文字まで。
        let start = j;
        let mut count = 0;
        while j < chars.len()
            && count < 64
            && (chars[j].is_alphanumeric() || matches!(chars[j], '_' | '.' | '-'))
        {
            j += 1;
            count += 1;
        }
        let mut handle: Vec<char> = chars[start..j].to_vec();
        // 末尾の `.` と `-` は句読点として切り落とす。
        while matches!(handle.last(), Some('.') | Some('-')) {
            handle.pop();
        }
        if handle.is_empty() {
            i = j.max(i + 1);
            continue;
        }
        let handle: String = handle.into_iter().collect();
        let key = handle.to_lowercase();
        if !seen.contains(&key) {
            seen.push(key);
            found.push(handle);
        }
        i = j;
    }
    found
}

/// インメモリのチャットストア。
#[derive(Default)]
pub struct ChatStore {
    channels: RwLock<Vec<StoredChannel>>,
    /// ルーム ID → メッセージ（作成順の挿入順を保つため `Vec`）。
    messages: RwLock<HashMap<String, Vec<StoredMessage>>>,
    /// (利用者ハンドル小文字, ルーム ID) → 既読位置。
    reads: RwLock<HashMap<(String, String), ReadPosition>>,
    channel_counter: AtomicU64,
    message_counter: AtomicU64,
}

impl ChatStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn next_channel_id(&self) -> String {
        let n = self.channel_counter.fetch_add(1, Ordering::Relaxed);
        format!("cht_{n}")
    }

    fn next_message_id(&self) -> String {
        let n = self.message_counter.fetch_add(1, Ordering::Relaxed);
        format!("msg_{n}")
    }

    /// ルームが指定プロジェクトに属することを検証する。
    fn ensure_channel(&self, project_id: &str, channel_id: &str) -> Result<(), PortError> {
        let channels = self.channels.read().map_err(|_| PortError::Unavailable)?;
        let found = channels
            .iter()
            .any(|c| c.id == channel_id && c.project_id == project_id);
        if found {
            Ok(())
        } else {
            Err(PortError::NotFound)
        }
    }

    /// 利用者の既読位置を前進させる（後退はさせない）。
    fn advance_read(&self, reader: &str, project_id: &str, channel_id: &str) {
        let latest = {
            let messages = match self.messages.read() {
                Ok(m) => m,
                Err(_) => return,
            };
            messages
                .get(channel_id)
                .and_then(|list| list.last())
                .map(|m| (m.created_at, m.id.clone()))
        };
        let Some((created_at, message_id)) = latest else {
            return;
        };
        let mut reads = match self.reads.write() {
            Ok(r) => r,
            Err(_) => return,
        };
        let key = (reader.to_lowercase(), channel_id.to_string());
        let should_advance = match reads.get(&key) {
            None => true,
            Some(current) => (created_at, message_id.clone()) > (current.created_at, current.message_id.clone()),
        };
        if should_advance {
            let _ = project_id; // ルーム ID はプロジェクト内で一意なのでキーに含めない。
            reads.insert(
                key,
                ReadPosition {
                    created_at,
                    message_id,
                },
            );
        }
    }

    /// 未読件数を数える（参照実装 `listChannels` と同じ規則）。
    fn unread_count(&self, reader: &str, channel_id: &str) -> usize {
        let messages = match self.messages.read() {
            Ok(m) => m,
            Err(_) => return 0,
        };
        let Some(list) = messages.get(channel_id) else {
            return 0;
        };
        let reader_key = reader.to_lowercase();
        let reads = match self.reads.read() {
            Ok(r) => r,
            Err(_) => return 0,
        };
        let position = reads.get(&(reader_key.clone(), channel_id.to_string()));
        list.iter()
            .filter(|m| !m.deleted)
            .filter(|m| m.author_handle.to_lowercase() != reader_key)
            .filter(|m| match position {
                None => true,
                Some(p) => (m.created_at, m.id.clone()) > (p.created_at, p.message_id.clone()),
            })
            .count()
    }

    /// カーソル（`created_at:id`）を復号する。
    fn decode_cursor(raw: &str) -> Result<(i64, String), PortError> {
        let (ts, id) = raw
            .split_once(':')
            .ok_or(PortError::InvalidResponse)?;
        let ts: i64 = ts.parse().map_err(|_| PortError::InvalidResponse)?;
        if id.is_empty() {
            return Err(PortError::InvalidResponse);
        }
        Ok((ts, id.to_string()))
    }
}

impl ChatPort for ChatStore {
    fn list_channels(
        &self,
        project_id: &str,
        reader_handle: Option<&str>,
    ) -> Result<Vec<ChatChannel>, PortError> {
        let channels = self.channels.read().map_err(|_| PortError::Unavailable)?;
        let mut items: Vec<&StoredChannel> = channels
            .iter()
            .filter(|c| c.project_id == project_id)
            .collect();
        // 作成順（`created_at ASC, id ASC`）。
        items.sort_by(|a, b| (a.created_at, a.id.clone()).cmp(&(b.created_at, b.id.clone())));
        Ok(items
            .into_iter()
            .map(|c| ChatChannel {
                id: c.id.clone(),
                name: c.name.clone(),
                description: c.description.clone(),
                unread_count: match reader_handle {
                    // 匿名閲覧は未読を持たない（既読位置が無いため 0）。
                    None => 0,
                    Some(reader) => self.unread_count(reader, &c.id) as i64,
                },
                created_at: c.created_at,
            })
            .collect())
    }

    fn create_channel(
        &self,
        project_id: &str,
        name: &str,
        description: Option<&str>,
        now: i64,
    ) -> Result<ChatChannel, PortError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > MAX_CHANNEL_NAME_CHARS {
            return Err(PortError::InvalidResponse);
        }
        if description.is_some_and(|d| d.chars().count() > MAX_CHANNEL_DESCRIPTION_CHARS) {
            return Err(PortError::InvalidResponse);
        }
        let channel = StoredChannel {
            id: self.next_channel_id(),
            project_id: project_id.to_string(),
            name: name.to_string(),
            description: description.map(str::to_string),
            created_at: now,
        };
        let mut channels = self.channels.write().map_err(|_| PortError::Unavailable)?;
        channels.push(channel.clone());
        if let Ok(mut messages) = self.messages.write() {
            messages.entry(channel.id.clone()).or_default();
        }
        Ok(ChatChannel {
            id: channel.id,
            name: channel.name,
            description: channel.description,
            unread_count: 0,
            created_at: channel.created_at,
        })
    }

    fn list_messages(
        &self,
        project_id: &str,
        channel_id: &str,
        reader_handle: Option<&str>,
        cursor: Option<&str>,
        limit: usize,
    ) -> Result<(Vec<ChatMessage>, Option<String>), PortError> {
        self.ensure_channel(project_id, channel_id)?;
        let cursor_pos = match cursor {
            None | Some("") => None,
            Some(raw) => Some(Self::decode_cursor(raw)?),
        };
        let messages = self.messages.read().map_err(|_| PortError::Unavailable)?;
        let list = messages.get(channel_id).cloned().unwrap_or_default();
        drop(messages);

        // 作成の**降順**で新しい方から取り、カーソル分だけ飛ばす。
        let mut newest_first: Vec<StoredMessage> = list;
        newest_first.sort_by(|a, b| (b.created_at, b.id.clone()).cmp(&(a.created_at, a.id.clone())));
        let start = match &cursor_pos {
            None => 0,
            Some((ts, id)) => newest_first
                .iter()
                .position(|m| (m.created_at, m.id.clone()) < (*ts, id.clone()))
                .unwrap_or(newest_first.len()),
        };
        let mut page: Vec<StoredMessage> = newest_first
            .into_iter()
            .skip(start)
            .take(limit + 1)
            .collect();
        let has_more = page.len() > limit;
        page.truncate(limit);
        let next_cursor = if has_more {
            page.last().map(|m| format!("{}:{}", m.created_at, m.id))
        } else {
            None
        };
        // ページ内は古い順（`created_at ASC, id ASC`）に戻す。
        page.reverse();

        // 先頭ページを読んだら既読位置を前進させる（参照実装と同じ）。
        if let (Some(reader), None) = (reader_handle, cursor_pos) {
            self.advance_read(reader, project_id, channel_id);
        }

        Ok((
            page.iter().map(|m| m.to_port_message()).collect(),
            next_cursor,
        ))
    }

    fn post_message(
        &self,
        project_id: &str,
        channel_id: &str,
        author_handle: &str,
        body: &str,
        now: i64,
    ) -> Result<ChatPostResult, PortError> {
        self.ensure_channel(project_id, channel_id)?;
        let body = body.trim();
        if body.is_empty() || body.chars().count() > MAX_BODY_CHARS {
            return Err(PortError::InvalidResponse);
        }
        let message = StoredMessage {
            id: self.next_message_id(),
            channel_id: channel_id.to_string(),
            author_handle: author_handle.to_string(),
            body: body.to_string(),
            mentions: extract_mentions(body),
            edited_at: None,
            deleted: false,
            created_at: now,
        };
        let result = ChatPostResult {
            message: message.to_port_message(),
            recipients: message.mentions.clone(),
        };
        let mut messages = self.messages.write().map_err(|_| PortError::Unavailable)?;
        messages
            .entry(channel_id.to_string())
            .or_default()
            .push(message);
        drop(messages);
        // **既読位置は投稿では進めない**（参照実装と同じ。`unreadCount` は
        // 自分の投稿を除いて数えるため、投稿で未読が増えることはない）。
        let _ = (project_id, author_handle);
        Ok(result)
    }

    fn edit_message(
        &self,
        project_id: &str,
        channel_id: &str,
        message_id: &str,
        actor_handle: &str,
        body: &str,
        expected_etag: Option<&str>,
        now: i64,
    ) -> Result<ChatMessage, PortError> {
        self.ensure_channel(project_id, channel_id)?;
        let mut messages = self.messages.write().map_err(|_| PortError::Unavailable)?;
        let list = messages
            .get_mut(channel_id)
            .ok_or(PortError::NotFound)?;
        let message = list
            .iter_mut()
            .find(|m| m.id == message_id)
            .ok_or(PortError::NotFound)?;

        // 削除済みは「存在しない」として扱う（参照実装と同じ）。
        if message.deleted {
            return Err(PortError::NotFound);
        }
        // 編集は投稿者のみ。
        if message.author_handle.to_lowercase() != actor_handle.to_lowercase() {
            return Err(PortError::PermissionDenied);
        }
        // `If-Match` があれば版を照合する。
        if let Some(expected) = expected_etag {
            if expected != message_version(message) {
                return Err(PortError::Conflict);
            }
        }
        let body = body.trim();
        if body.is_empty() || body.chars().count() > MAX_BODY_CHARS {
            return Err(PortError::InvalidResponse);
        }
        message.body = body.to_string();
        message.mentions = extract_mentions(body);
        message.edited_at = Some(now);
        Ok(message.to_port_message())
    }

    fn delete_message(
        &self,
        project_id: &str,
        channel_id: &str,
        message_id: &str,
        actor_handle: &str,
        is_project_owner: bool,
    ) -> Result<(), PortError> {
        self.ensure_channel(project_id, channel_id)?;
        let mut messages = self.messages.write().map_err(|_| PortError::Unavailable)?;
        let list = messages
            .get_mut(channel_id)
            .ok_or(PortError::NotFound)?;
        let message = list
            .iter_mut()
            .find(|m| m.id == message_id)
            .ok_or(PortError::NotFound)?;
        // 投稿者本人か、プロジェクト所有者のみ。
        let is_author = message.author_handle.to_lowercase() == actor_handle.to_lowercase();
        if !is_project_owner && !is_author {
            return Err(PortError::PermissionDenied);
        }
        // 論理削除。既に削除済みなら何もしない（冪等）。
        if !message.deleted {
            message.body = DELETED_BODY.to_string();
            message.mentions.clear();
            message.deleted = true;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> ChatStore {
        let s = ChatStore::new();
        s.create_channel("prj_1", "general", Some("雑談"), 100).unwrap();
        s
    }

    #[test]
    fn mentions_are_extracted_and_deduplicated() {
        assert_eq!(
            extract_mentions("こんにちは @sora と @Octo と @sora"),
            vec!["sora".to_string(), "Octo".to_string()]
        );
        // メールアドレスの一部は拾わない。
        assert!(extract_mentions("mail: foo@bar.com").is_empty());
        // 末尾の句読点は切り落とす。
        assert_eq!(extract_mentions("@sora. です"), vec!["sora".to_string()]);
        assert_eq!(extract_mentions("@sora- です"), vec!["sora".to_string()]);
        // 日本語のハンドルも拾う。
        assert_eq!(extract_mentions("@そら さん"), vec!["そら".to_string()]);
        // `@` だけ・記号直後は拾わない。
        assert!(extract_mentions("@ @- @.").is_empty());
    }

    #[test]
    fn channels_are_listed_in_creation_order() {
        let s = store();
        s.create_channel("prj_1", "random", None, 200).unwrap();
        let list = s.list_channels("prj_1", None).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "general");
        assert_eq!(list[1].name, "random");
        // 別プロジェクトのルームは見えない。
        assert!(s.list_channels("prj_2", None).unwrap().is_empty());
    }

    #[test]
    fn create_channel_validates_name_and_description() {
        let s = ChatStore::new();
        assert!(matches!(
            s.create_channel("p", "  ", None, 1),
            Err(PortError::InvalidResponse)
        ));
        assert!(matches!(
            s.create_channel("p", &"あ".repeat(81), None, 1),
            Err(PortError::InvalidResponse)
        ));
        assert!(matches!(
            s.create_channel("p", "ok", Some(&"あ".repeat(201)), 1),
            Err(PortError::InvalidResponse)
        ));
    }

    #[test]
    fn post_and_list_messages_are_oldest_first() {
        let s = store();
        let ch = "cht_0";
        s.post_message("prj_1", ch, "sora", "1 つめ", 10).unwrap();
        s.post_message("prj_1", ch, "sora", "2 つめ", 20).unwrap();
        let (items, next) = s.list_messages("prj_1", ch, None, None, 20).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].body, "1 つめ");
        assert_eq!(items[1].body, "2 つめ");
        assert!(next.is_none());
    }

    #[test]
    fn post_message_rejects_invalid_body() {
        let s = store();
        assert!(matches!(
            s.post_message("prj_1", "cht_0", "sora", "   ", 1),
            Err(PortError::InvalidResponse)
        ));
        assert!(matches!(
            s.post_message("prj_1", "cht_0", "sora", &"あ".repeat(4001), 1),
            Err(PortError::InvalidResponse)
        ));
        // 未知のルームは 404。
        assert!(matches!(
            s.post_message("prj_1", "cht_999", "sora", "x", 1),
            Err(PortError::NotFound)
        ));
    }

    #[test]
    fn pagination_returns_newest_page_first_with_cursor() {
        let s = store();
        for i in 0..5 {
            s.post_message("prj_1", "cht_0", "sora", &format!("m{i}"), 100 + i)
                .unwrap();
        }
        let (first, cursor) = s.list_messages("prj_1", "cht_0", None, None, 2).unwrap();
        // 先頭ページは**新しい方**の 2 件を古い順で返す。
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].body, "m3");
        assert_eq!(first[1].body, "m4");
        let cursor = cursor.expect("nextCursor があること");

        let (second, next) = s
            .list_messages("prj_1", "cht_0", None, Some(&cursor), 2)
            .unwrap();
        assert_eq!(second.len(), 2);
        assert_eq!(second[0].body, "m1");
        assert_eq!(second[1].body, "m2");
        assert!(next.is_some());
    }

    #[test]
    fn bad_cursor_is_rejected() {
        let s = store();
        for bad in ["bogus", "notanumber:msg_0", "123:"] {
            assert!(
                s.list_messages("prj_1", "cht_0", None, Some(bad), 20)
                    .is_err(),
                "cursor {bad} は不正であるべき"
            );
        }
    }

    #[test]
    fn unread_counts_exclude_own_and_deleted() {
        let s = store();
        // sora が 1 件投稿（自分ので未読にならない）。
        s.post_message("prj_1", "cht_0", "sora", "mine", 10).unwrap();
        // octo が 2 件投稿。
        s.post_message("prj_1", "cht_0", "octo", "a", 20).unwrap();
        s.post_message("prj_1", "cht_0", "octo", "b", 30).unwrap();

        let list = s.list_channels("prj_1", Some("sora")).unwrap();
        assert_eq!(list[0].unread_count, 2, "他人の 2 件が未読");

        // octo から見ると sora の 1 件が未読。
        let list = s.list_channels("prj_1", Some("octo")).unwrap();
        assert_eq!(list[0].unread_count, 1);

        // 匿名は未読を持たない。
        let list = s.list_channels("prj_1", None).unwrap();
        assert_eq!(list[0].unread_count, 0);
    }

    #[test]
    fn reading_first_page_clears_unread() {
        let s = store();
        s.post_message("prj_1", "cht_0", "octo", "a", 20).unwrap();
        assert_eq!(s.list_channels("prj_1", Some("sora")).unwrap()[0].unread_count, 1);
        // 先頭ページを読むと既読位置が進む。
        let _ = s.list_messages("prj_1", "cht_0", Some("sora"), None, 20).unwrap();
        assert_eq!(s.list_channels("prj_1", Some("sora")).unwrap()[0].unread_count, 0);
    }

    #[test]
    fn deleted_messages_do_not_count_as_unread() {
        let s = store();
        let posted = s.post_message("prj_1", "cht_0", "octo", "a", 20).unwrap();
        assert_eq!(s.list_channels("prj_1", Some("sora")).unwrap()[0].unread_count, 1);
        s.delete_message("prj_1", "cht_0", &posted.message.id, "octo", false)
            .unwrap();
        assert_eq!(
            s.list_channels("prj_1", Some("sora")).unwrap()[0].unread_count,
            0,
            "削除済みは未読に数えない"
        );
    }

    #[test]
    fn edit_requires_author_and_matching_etag() {
        let s = store();
        let posted = s.post_message("prj_1", "cht_0", "sora", "before", 10).unwrap();
        let id = posted.message.id.clone();
        let etag = posted.message.etag.clone();

        // 他人は編集できない。
        assert!(matches!(
            s.edit_message("prj_1", "cht_0", &id, "octo", "x", None, 20),
            Err(PortError::PermissionDenied)
        ));
        // 古い etag は競合。
        assert!(matches!(
            s.edit_message("prj_1", "cht_0", &id, "sora", "x", Some("stale"), 20),
            Err(PortError::Conflict)
        ));
        // 正しい etag なら成功し、版が変わる。
        let edited = s
            .edit_message("prj_1", "cht_0", &id, "sora", "after", Some(&etag), 20)
            .unwrap();
        assert_eq!(edited.body, "after");
        assert_eq!(edited.edited_at, Some(20));
        assert_ne!(edited.etag, etag);
    }

    #[test]
    fn etag_changes_on_delete() {
        let s = store();
        let posted = s.post_message("prj_1", "cht_0", "sora", "x", 10).unwrap();
        let before = posted.message.etag.clone();
        s.delete_message("prj_1", "cht_0", &posted.message.id, "sora", false)
            .unwrap();
        let (items, _) = s.list_messages("prj_1", "cht_0", None, None, 20).unwrap();
        assert_ne!(items[0].etag, before, "削除で版が変わること");
    }

    #[test]
    fn delete_is_logical_and_author_or_owner_only() {
        let s = store();
        let posted = s.post_message("prj_1", "cht_0", "sora", "秘密の本文", 10).unwrap();
        let id = posted.message.id.clone();

        // 第三者は削除できない。
        assert!(matches!(
            s.delete_message("prj_1", "cht_0", &id, "octo", false),
            Err(PortError::PermissionDenied)
        ));
        // 投稿者本人は削除できる。
        s.delete_message("prj_1", "cht_0", &id, "sora", false).unwrap();
        let (items, _) = s.list_messages("prj_1", "cht_0", None, None, 20).unwrap();
        assert!(items[0].deleted);
        assert_eq!(items[0].body, DELETED_BODY);
        assert!(items[0].mentions.is_empty(), "削除時にメンションも消す");
    }

    #[test]
    fn project_owner_can_delete_others_message() {
        let s = store();
        let posted = s.post_message("prj_1", "cht_0", "octo", "x", 10).unwrap();
        s.delete_message("prj_1", "cht_0", &posted.message.id, "sora", true)
            .unwrap();
        let (items, _) = s.list_messages("prj_1", "cht_0", None, None, 20).unwrap();
        assert!(items[0].deleted);
    }

    #[test]
    fn delete_is_idempotent() {
        let s = store();
        let posted = s.post_message("prj_1", "cht_0", "sora", "x", 10).unwrap();
        let id = posted.message.id.clone();
        s.delete_message("prj_1", "cht_0", &id, "sora", false).unwrap();
        let (first, _) = s.list_messages("prj_1", "cht_0", None, None, 20).unwrap();
        let etag = first[0].etag.clone();
        // 2 回目は状態を変えない（版も変わらない）。
        s.delete_message("prj_1", "cht_0", &id, "sora", false).unwrap();
        let (second, _) = s.list_messages("prj_1", "cht_0", None, None, 20).unwrap();
        assert_eq!(second[0].etag, etag);
    }

    #[test]
    fn deleted_message_cannot_be_edited() {
        let s = store();
        let posted = s.post_message("prj_1", "cht_0", "sora", "x", 10).unwrap();
        s.delete_message("prj_1", "cht_0", &posted.message.id, "sora", false)
            .unwrap();
        assert!(matches!(
            s.edit_message("prj_1", "cht_0", &posted.message.id, "sora", "y", None, 20),
            Err(PortError::NotFound)
        ));
    }

    #[test]
    fn channel_of_another_project_is_not_found() {
        let s = store();
        // ルーム ID は存在するが、別プロジェクトからは触れない。
        assert!(matches!(
            s.list_messages("prj_other", "cht_0", None, None, 20),
            Err(PortError::NotFound)
        ));
        assert!(matches!(
            s.post_message("prj_other", "cht_0", "sora", "x", 1),
            Err(PortError::NotFound)
        ));
    }

    #[test]
    fn mentions_are_updated_on_edit() {
        let s = store();
        let posted = s
            .post_message("prj_1", "cht_0", "sora", "@octo 見て", 10)
            .unwrap();
        assert_eq!(posted.recipients, vec!["octo".to_string()]);
        let edited = s
            .edit_message(
                "prj_1",
                "cht_0",
                &posted.message.id,
                "sora",
                "@sora2 に変更",
                None,
                20,
            )
            .unwrap();
        assert_eq!(edited.mentions, vec!["sora2".to_string()]);
    }
}
