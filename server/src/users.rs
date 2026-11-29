//! 利用者像の hub 管理ストア（設計 §5.2）。
//!
//! 契約 `User` / `PublicUser` の利用者像をインメモリで保持する。
//! 通知（`REF:server/src/notifications.rs`）・リリース（`REF:server/src/releases.rs`）
//! と同じ方針で、DB 導入時に本実装を差し替えるだけで移行できるよう
//! ポート（`UserPort`）越しにアクセスする（判断: `REF:docs/handoff.md` §4 判断 2・30）。
//!
//! 認証で得た `Identity`（`REF:server/src/ports.rs`）を初回の利用者像として
//! 登録し、以後は本ストアが表示名・自己紹介・アイコンの正となる。
//! 所属（フォロー関係等）は持たない（設計 §5.2「所属情報は返さない」）。

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use crate::ports::{PortError, PublicUser, UserPort, UserProfile, UserUpdate};

/// 共有される利用者ストア。
pub type SharedUserStore = Arc<UserStore>;

/// インメモリの利用者ストア。
///
/// 利用者 ID とハンドルの双方から引けるよう 2 本の索引を持つ。
/// ハンドルは契約の規約どおり小文字で正規化して保持する。
#[derive(Default)]
pub struct UserStore {
    by_id: RwLock<HashMap<String, UserProfile>>,
    /// 正規化済みハンドル → 利用者 ID。
    by_handle: RwLock<HashMap<String, String>>,
}

impl UserStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// ハンドルを契約の規則で正規化する（小文字化）。
    ///
    /// 契約 `handle` の `pattern` は `^[a-z0-9](?:[a-z0-9-]{0,37}[a-z0-9])?$`
    /// のため、大文字は保持できない。外部基盤の login をそのまま採用できるよう
    /// 小文字化のみ行う（判断: `REF:docs/handoff.md` §4 判断 30(a)）。
    pub fn normalize_handle(raw: &str) -> String {
        raw.trim().to_lowercase()
    }

    /// ハンドルが契約の `pattern` に適合するか。
    ///
    /// 正規表現 crate は依存追加が必要なため、手書きで検査する
    /// （判断 28(g) と同じ方針）。
    pub fn is_valid_handle(handle: &str) -> bool {
        let bytes = handle.as_bytes();
        if bytes.is_empty() || bytes.len() > 39 {
            return false;
        }
        let is_lower = |b: u8| b.is_ascii_lowercase();
        let is_digit = |b: u8| b.is_ascii_digit();
        let is_alnum = |b: u8| is_lower(b) || is_digit(b);
        if !is_alnum(bytes[0]) {
            return false;
        }
        if !is_alnum(bytes[bytes.len() - 1]) {
            return false;
        }
        bytes
            .iter()
            .all(|&b| is_alnum(b) || b == b'-')
    }

    /// 認証で得た利用者像を登録する（既存なら表示名等を保ったまま何もしない）。
    ///
    /// ログインのたびに呼ばれるため冪等にする。既に存在する場合は
    /// `PATCH /users/me` で更新された値を上書きしない。
    pub fn ensure_from_identity(
        &self,
        id: &str,
        handle: &str,
        display_name: &str,
        avatar_url: Option<&str>,
        created_at: i64,
    ) -> UserProfile {
        let handle = Self::normalize_handle(handle);
        if let Some(existing) = self.get_by_id(id) {
            return existing;
        }
        let profile = UserProfile {
            id: id.to_string(),
            handle: handle.clone(),
            display_name: display_name.to_string(),
            // 外部基盤は未設定時に空文字を返すことがある。契約は `format: uri`
            // のため、空文字は「未設定」として `None` に正規化する（判断 30(a)）。
            avatar_url: avatar_url.filter(|u| !u.trim().is_empty()).map(str::to_string),
            bio: None,
            created_at,
            etag: String::new(),
        };
        self.insert(profile)
    }

    fn insert(&self, mut profile: UserProfile) -> UserProfile {
        // etag は内容から導出する（チャットのメッセージ版識別子と同じ発想）。
        profile.etag = derive_etag(&profile);
        if let Ok(mut by_handle) = self.by_handle.write() {
            by_handle.insert(profile.handle.clone(), profile.id.clone());
        }
        if let Ok(mut by_id) = self.by_id.write() {
            by_id.insert(profile.id.clone(), profile.clone());
        }
        profile
    }

    /// 利用者 ID で引く。
    pub fn get_by_id(&self, id: &str) -> Option<UserProfile> {
        self.by_id.read().ok()?.get(id).cloned()
    }

    /// ハンドル（大文字小文字を問わない）で引く。
    pub fn get_by_handle(&self, handle: &str) -> Option<UserProfile> {
        let key = Self::normalize_handle(handle);
        let by_handle = self.by_handle.read().ok()?;
        let id = by_handle.get(&key)?;
        self.by_id.read().ok()?.get(id).cloned()
    }

    /// 利用者像を更新する。`expected_etag` が指定されていて現在値と異なれば競合。
    ///
    /// 契約 `updateMe` の `If-Match` に対応する（設計 §4.7）。
    pub fn update(
        &self,
        user_id: &str,
        patch: &UserUpdate,
        expected_etag: Option<&str>,
    ) -> Result<UserProfile, PortError> {
        let current = self.get_by_id(user_id).ok_or(PortError::NotFound)?;
        if let Some(expected) = expected_etag {
            if !expected.is_empty() && expected != current.etag {
                return Err(PortError::Conflict);
            }
        }
        let mut updated = current;
        if let Some(name) = &patch.display_name {
            updated.display_name = name.clone();
        }
        if let Some(avatar) = &patch.avatar_url {
            // 空文字での更新は「未設定へ戻す」と解釈する（`format: uri` を守るため）。
            updated.avatar_url = if avatar.trim().is_empty() {
                None
            } else {
                Some(avatar.clone())
            };
        }
        // `bio` は `null` を明示的に受け取ると消去、省略なら据え置き。
        // `Option<Option<String>>` で「未指定」と「null」を区別する。
        if let Some(bio) = &patch.bio {
            updated.bio = bio.clone();
        }
        Ok(self.insert(updated))
    }

    /// 全利用者のスナップショット（検索の走査用）。
    pub fn all(&self) -> Vec<UserProfile> {
        self.by_id
            .read()
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default()
    }
}

impl UserPort for UserStore {
    fn get_by_id(&self, id: &str) -> Option<UserProfile> {
        UserStore::get_by_id(self, id)
    }

    fn get_by_handle(&self, handle: &str) -> Option<UserProfile> {
        UserStore::get_by_handle(self, handle)
    }

    fn update(
        &self,
        user_id: &str,
        patch: &UserUpdate,
        expected_etag: Option<&str>,
    ) -> Result<UserProfile, PortError> {
        UserStore::update(self, user_id, patch, expected_etag)
    }

    fn all(&self) -> Vec<UserProfile> {
        UserStore::all(self)
    }
}

/// `UserProfile` を契約 `PublicUser` へ写像する。
///
/// 公開像は `bio` とアイコン・公開作品数のみを返し、所属情報は含めない
/// （設計 §5.2）。`publishedProjectCount` は呼び出し側が登録簿から数える。
pub fn to_public_user(profile: &UserProfile, published_project_count: i64) -> PublicUser {
    PublicUser {
        id: profile.id.clone(),
        handle: profile.handle.clone(),
        display_name: profile.display_name.clone(),
        avatar_url: profile.avatar_url.clone(),
        bio: profile.bio.clone(),
        published_project_count,
        created_at: profile.created_at,
    }
}

/// 内容から版識別子を導出する。
///
/// 暗号学的強度は不要（同時更新の検出にのみ使う）ため、FNV-1a 64bit の
/// 16 進表記で十分とする。依存追加を避けるため自前で計算する。
fn derive_etag(profile: &UserProfile) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    feed(profile.id.as_bytes());
    feed(profile.handle.as_bytes());
    feed(profile.display_name.as_bytes());
    feed(profile.avatar_url.as_deref().unwrap_or("").as_bytes());
    feed(profile.bio.as_deref().unwrap_or("").as_bytes());
    feed(&profile.created_at.to_le_bytes());
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store_with_user() -> UserStore {
        let store = UserStore::new();
        store.ensure_from_identity("u-1", "Sora", "そら", None, 100);
        store
    }

    #[test]
    fn handle_is_normalized_to_lowercase() {
        assert_eq!(UserStore::normalize_handle("  SoRa  "), "sora");
    }

    #[test]
    fn handle_pattern_accepts_and_rejects() {
        assert!(UserStore::is_valid_handle("sora"));
        assert!(UserStore::is_valid_handle("sora-2"));
        assert!(UserStore::is_valid_handle("a"));
        assert!(!UserStore::is_valid_handle(""));
        assert!(!UserStore::is_valid_handle("-sora"));
        assert!(!UserStore::is_valid_handle("sora-"));
        assert!(!UserStore::is_valid_handle("Sora"));
        assert!(!UserStore::is_valid_handle("so ra"));
        assert!(!UserStore::is_valid_handle(&"a".repeat(40)));
    }

    #[test]
    fn ensure_is_idempotent_and_keeps_edited_values() {
        let store = store_with_user();
        let updated = store
            .update(
                "u-1",
                &UserUpdate {
                    display_name: Some("新しい名前".into()),
                    avatar_url: None,
                    bio: None,
                },
                None,
            )
            .unwrap();
        assert_eq!(updated.display_name, "新しい名前");
        // 再ログインしても上書きされない。
        let again = store.ensure_from_identity("u-1", "sora", "そら", None, 100);
        assert_eq!(again.display_name, "新しい名前");
    }

    #[test]
    fn lookup_by_handle_is_case_insensitive() {
        let store = store_with_user();
        assert_eq!(store.get_by_handle("SORA").unwrap().id, "u-1");
        assert!(store.get_by_handle("nobody").is_none());
    }

    #[test]
    fn update_conflicts_on_stale_etag() {
        let store = store_with_user();
        let current = store.get_by_id("u-1").unwrap();
        assert!(matches!(
            store.update(
                "u-1",
                &UserUpdate {
                    display_name: Some("x".into()),
                    avatar_url: None,
                    bio: None,
                },
                Some("stale"),
            ),
            Err(PortError::Conflict)
        ));
        // 正しい etag なら成功し、etag が変わる。
        let next = store
            .update(
                "u-1",
                &UserUpdate {
                    display_name: Some("x".into()),
                    avatar_url: None,
                    bio: None,
                },
                Some(&current.etag),
            )
            .unwrap();
        assert_ne!(next.etag, current.etag);
    }

    #[test]
    fn update_missing_user_is_not_found() {
        let store = UserStore::new();
        assert!(matches!(
            store.update(
                "nope",
                &UserUpdate {
                    display_name: None,
                    avatar_url: None,
                    bio: None,
                },
                None,
            ),
            Err(PortError::NotFound)
        ));
    }

    #[test]
    fn bio_none_keeps_value_and_some_none_clears_it() {
        let store = store_with_user();
        let with_bio = store
            .update(
                "u-1",
                &UserUpdate {
                    display_name: None,
                    avatar_url: None,
                    bio: Some(Some("自己紹介".into())),
                },
                None,
            )
            .unwrap();
        assert_eq!(with_bio.bio.as_deref(), Some("自己紹介"));
        // 未指定（None）は据え置き。
        let kept = store
            .update(
                "u-1",
                &UserUpdate {
                    display_name: None,
                    avatar_url: None,
                    bio: None,
                },
                None,
            )
            .unwrap();
        assert_eq!(kept.bio.as_deref(), Some("自己紹介"));
        // 明示的な null は消去。
        let cleared = store
            .update(
                "u-1",
                &UserUpdate {
                    display_name: None,
                    avatar_url: None,
                    bio: Some(None),
                },
                None,
            )
            .unwrap();
        assert_eq!(cleared.bio, None);
    }

    #[test]
    fn empty_avatar_is_normalized_to_none() {
        // 外部基盤が未設定時に空文字を返しても、`format: uri` を破らない。
        let store = UserStore::new();
        let profile = store.ensure_from_identity("u-9", "empty", "空", Some(""), 1);
        assert_eq!(profile.avatar_url, None);
        let updated = store
            .update(
                "u-9",
                &UserUpdate {
                    display_name: None,
                    avatar_url: Some("".into()),
                    bio: None,
                },
                None,
            )
            .unwrap();
        assert_eq!(updated.avatar_url, None);
    }

    #[test]
    fn public_user_carries_counts_and_no_membership() {
        let store = store_with_user();
        let profile = store.get_by_id("u-1").unwrap();
        let public = to_public_user(&profile, 3);
        assert_eq!(public.published_project_count, 3);
        assert_eq!(public.handle, "sora");
    }
}
