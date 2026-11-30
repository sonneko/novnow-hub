//! 通知の hub 管理ストア（設計 §6）。
//!
//! 通知は hub 管理ストアにのみ保存し、外部基盤には送らない（設計 §6.1）。
//! ドメインイベントから `emit` でファンアウトし、通知センターが
//! `list_notifications`・`mark_read` で操作する。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use crate::ports::{Notification, NotificationKind, NotificationPort, PortError};

/// 共有される通知ストア。
pub type SharedNotificationStore = Arc<NotificationStore>;

/// 通知設定の 1 組（契約 `NotificationSetting`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationSetting {
    /// 通知種別（契約 `NotificationKind` の 9 種）。
    pub kind: NotificationKind,
    /// 配信チャネル（`in_app`／`email`／`web_push`）。
    pub channel: String,
    /// 有効か。
    pub enabled: bool,
}

/// 契約 `NotificationKind` の 9 種（並びは契約の enum 順）。
pub const NOTIFICATION_KINDS: [NotificationKind; 9] = [
    NotificationKind::DerivativeCreated,
    NotificationKind::ProposalMerged,
    NotificationKind::ProposalAutomergeFailed,
    NotificationKind::ProposalComment,
    NotificationKind::IssueCreated,
    NotificationKind::IssueComment,
    NotificationKind::Mention,
    NotificationKind::JobFinished,
    NotificationKind::PublishRebuilt,
];

/// 配信チャネルの 3 種（契約 `NotificationSetting.channel` の enum 順）。
pub const NOTIFICATION_CHANNELS: [&str; 3] = ["in_app", "email", "web_push"];

/// 既定の有効状態。`in_app` のみ有効、`email`／`web_push` は無効。
///
/// 配信自体が現状 `in_app` のみのため、既定を「配信できるものだけ有効」に
/// 揃える（判断 32）。
pub fn default_enabled(channel: &str) -> bool {
    channel == "in_app"
}

/// 利用者ごとの設定（`(kind, channel)` → enabled）の入れ物。
type SettingsByUser = HashMap<String, HashMap<(String, String), bool>>;

/// インメモリの通知ストア。利用者ごとに通知を保持する。
#[derive(Default)]
pub struct NotificationStore {
    /// user_id → 通知一覧（新しい順）。
    by_user: RwLock<HashMap<String, Vec<Notification>>>,
    /// user_id → 明示的に保存された設定（kind, channel）→ enabled。
    ///
    /// 保存されていない組は `default_enabled` で補う（27 組すべてを
    /// 事前に持たない）。
    settings: RwLock<SettingsByUser>,
    /// user_id → 設定の版識別子（`ETag`）。
    settings_etag: RwLock<HashMap<String, String>>,
    id_counter: AtomicU64,
}

impl NotificationStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn next_id(&self) -> String {
        let n = self.id_counter.fetch_add(1, Ordering::Relaxed);
        format!("notif-{n}")
    }

    /// 指定利用者の未読通知件数（`X-Unread-Count` ヘッダ用）。
    pub fn unread_count(&self, user_id: &str) -> usize {
        self.by_user
            .read()
            .map(|store| {
                store
                    .get(user_id)
                    .map(|list| list.iter().filter(|n| !n.read).count())
                    .unwrap_or(0)
            })
            .unwrap_or(0)
    }
}

impl NotificationStore {
    /// 利用者の通知設定を **27 組すべて**返す（契約 `NotificationSetting`）。
    ///
    /// 保存されていない組は既定値（`in_app` のみ有効）で補う。保存済みだけを
    /// 返すと、クライアントが「未設定＝既定値」を推測する必要が生じ、既定値の
    /// 定義がクライアントへ漏れるため全件返す（判断 32）。
    pub fn list_settings(&self, user_id: &str) -> Vec<NotificationSetting> {
        let saved = self.settings.read().ok();
        let mut out = Vec::with_capacity(NOTIFICATION_KINDS.len() * NOTIFICATION_CHANNELS.len());
        for kind in NOTIFICATION_KINDS {
            for channel in NOTIFICATION_CHANNELS {
                let enabled = saved
                    .as_ref()
                    .and_then(|map| map.get(user_id))
                    .and_then(|per_user| {
                        per_user.get(&(kind.as_str().to_string(), channel.to_string()))
                    })
                    .copied()
                    .unwrap_or_else(|| default_enabled(channel));
                out.push(NotificationSetting {
                    kind,
                    channel: channel.to_string(),
                    enabled,
                });
            }
        }
        out
    }

    /// 通知設定の版識別子（`ETag`）。
    ///
    /// 一度も更新していない利用者でも安定した値（全組が既定値の状態）を返す。
    pub fn settings_etag(&self, user_id: &str) -> String {
        self.settings_etag
            .read()
            .ok()
            .and_then(|map| map.get(user_id).cloned())
            .unwrap_or_else(|| derive_settings_etag(&self.list_settings(user_id)))
    }

    /// 通知設定を **upsert** する（送られた組だけ更新し、他は据え置き）。
    ///
    /// `expected_etag` が指定されていて現在値と異なれば `Conflict`（409）。
    /// 成功時は更新後の全 27 組を返す。
    pub fn update_settings(
        &self,
        user_id: &str,
        changes: &[(NotificationKind, String, bool)],
        expected_etag: Option<&str>,
    ) -> Result<Vec<NotificationSetting>, PortError> {
        if let Some(expected) = expected_etag {
            if expected != self.settings_etag(user_id) {
                return Err(PortError::Conflict);
            }
        }
        if !changes.is_empty() {
            let mut store = self.settings.write().map_err(|_| PortError::Unavailable)?;
            let per_user = store.entry(user_id.to_string()).or_default();
            for (kind, channel, enabled) in changes {
                per_user.insert((kind.as_str().to_string(), channel.clone()), *enabled);
            }
        }
        let settings = self.list_settings(user_id);
        let etag = derive_settings_etag(&settings);
        if let Ok(mut map) = self.settings_etag.write() {
            map.insert(user_id.to_string(), etag);
        }
        Ok(settings)
    }

    /// 指定種別・チャネルが有効か（配信時のフィルタ）。
    pub fn is_enabled(&self, user_id: &str, kind: NotificationKind, channel: &str) -> bool {
        let Ok(store) = self.settings.read() else {
            return default_enabled(channel);
        };
        let key = (kind.as_str().to_string(), channel.to_string());
        store
            .get(user_id)
            .and_then(|per_user| per_user.get(&key))
            .copied()
            .unwrap_or_else(|| default_enabled(channel))
    }
}

/// 通知設定の内容から版識別子を導出する（公開。応答ヘッダの組み立て用）。
pub fn settings_etag_of(settings: &[NotificationSetting]) -> String {
    derive_settings_etag(settings)
}

/// 通知設定の内容から版識別子を導出する（FNV-1a 64bit・16 進）。
///
/// 同時更新の検出にのみ使うため暗号学的強度は要さない（判断 30(c)・32）。
fn derive_settings_etag(settings: &[NotificationSetting]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for setting in settings {
        feed(setting.kind.as_str().as_bytes());
        feed(&[0u8]);
        feed(setting.channel.as_bytes());
        feed(&[0u8]);
        feed(&[u8::from(setting.enabled)]);
    }
    format!("{hash:016x}")
}

impl NotificationPort for NotificationStore {
    async fn list_notifications(
        &self,
        user_id: &str,
        kind: Option<NotificationKind>,
        unread_only: bool,
        cursor: Option<&str>,
        limit: usize,
    ) -> Result<(Vec<Notification>, Option<String>), PortError> {
        let store = self.by_user.read().map_err(|_| PortError::Unavailable)?;
        let mut items: Vec<Notification> = store
            .get(user_id)
            .map(|list| {
                list.iter()
                    .filter(|n| kind.is_none_or(|k| n.kind == k))
                    .filter(|n| !unread_only || !n.read)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        items.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| b.id.cmp(&a.id))
        });

        let offset = cursor.and_then(|c| c.parse::<usize>().ok()).unwrap_or(0);
        let offset = offset.min(items.len());
        let total = items.len();
        let page: Vec<Notification> = items.into_iter().skip(offset).take(limit).collect();
        let next_offset = offset + page.len();
        let next_cursor = if next_offset < total {
            Some(next_offset.to_string())
        } else {
            None
        };
        Ok((page, next_cursor))
    }

    async fn mark_read(
        &self,
        user_id: &str,
        ids: &[String],
        all: bool,
    ) -> Result<(), PortError> {
        let mut store = self.by_user.write().map_err(|_| PortError::Unavailable)?;
        let Some(list) = store.get_mut(user_id) else {
            return Ok(());
        };
        if all {
            for notification in list {
                notification.read = true;
            }
            return Ok(());
        }
        for notification in list {
            if ids.contains(&notification.id) {
                notification.read = true;
            }
        }
        Ok(())
    }

    async fn emit(
        &self,
        user_id: &str,
        kind: NotificationKind,
        project_id: Option<&str>,
        project_slug: Option<&str>,
        title: &str,
        body: &str,
    ) -> Result<(), PortError> {
        // 通知設定（`in_app`）が無効なら作らない（判断 32）。
        // 設定を「飾り」にしないための 1 か所。呼び出し元は変更しない。
        if !self.is_enabled(user_id, kind, "in_app") {
            return Ok(());
        }
        let now = chrono::Utc::now().timestamp();
        let notification = Notification {
            id: self.next_id(),
            kind,
            project_id: project_id.map(|s| s.to_string()),
            project_slug: project_slug.map(|s| s.to_string()),
            title: title.to_string(),
            body: body.to_string(),
            read: false,
            created_at: now,
        };
        let mut store = self.by_user.write().map_err(|_| PortError::Unavailable)?;
        store.entry(user_id.to_string()).or_default().push(notification);
        Ok(())
    }
}
