# 開発計画（Plans）

本書は現在の開発状況サマリ、実装計画、およびマイルストーンを記述する。完了済みの履歴は `REF:docs/history.md` を参照すること。

---

## 1. 全体進捗サマリ

<!-- SYNC:START project-status -->
| 区分 | 状態 | 対象範囲 | 参照 |
|---|---|---|---|
| 初期マイルストーン | 完了 | プロジェクトセットアップ・ドキュメント管理規則の策定 | `REF:docs/history.md` |
| M1 仕様策定 | 完了 | 仕様書・API 契約（OpenAPI 3.1）・マイルストーン計画の策定 | `REF:docs/plans.md#m1-specs` |
| M2 フロントエンド基盤 | 完了 | Astro／Svelte、API 型生成、OpenAPI モック、アプリシェル、CI 拡張（契約スキーマ検証 + Prism モックのスモークテストを docs ジョブに追加済み） | `REF:docs/plans.md#m2-frontend-mock` |
| M3 公開と閲覧 | 完了 | 読者ビュー・公開ページの静的シェル事前描画・ETag キャッシュ・公開ウィザード UI・バックエンド骨格（Rust + Axum）・GitHub アダプター最小実装・公開フロー本体（multipart 取込・novnow 軽量検証・保管単位作成・hub 登録・公開ページ生成）・プロジェクト一覧・検索（`GET /search/projects`）を実装 | `REF:docs/plans.md#m3-thin-slice` |
| M4 コラボレーション | 完了 | Proposal／Issue UI と SQLite ChatPort 参照実装・チャット UI、ProposalPort／IssuePort／AutomergePort／CheckStatusPort の GitHub 実装と契約テスト、提案系／課題系／automerge 系の HTTP ルート配線、自動マージの予約・取消・状態表示 UI を実装。通知センター・未読バッジ・通知ファンアウトを実装。Webhook 受信（署名検証）による公開ページ再生成とキャッシュ失効を実装 | `REF:docs/plans.md#m4-collaboration` |
| M5 novnow 特化機能 | 完了 | セットアップ URL 発行・解決と派生（DerivationPort・派生ツリー UI）と、novnow 診断・エクスポートの非同期ジョブ基盤（JobPort・「点検」タブ）を実装。PR #51 としてマージ済み | `REF:docs/plans.md#m5-novnow-features` |
| M6 マルチプラットフォーム | 完了 | Tauri v2 デスクトップビルドと配布パイプライン、PWA（manifest・Service Worker オフラインシェル）、Tauri secure storage へのセッション保管、カスタムスキーム（`novnow://`）でのセットアップ URL 受信、未署名インストーラ配布方式を実装。PR #52 としてマージ済み | `REF:docs/plans.md#m6-multiplatform` |
| M7 運用・品質・OSS 公開準備 | 進行中 | §2 本番デプロイ・外形監視・バックアップ・鍵ローテーション、§3 CI 拡張、§5 ドキュメント整備（セルフホストガイド・運営ポリシー・CHANGELOG・リリースノート草案）、§6 測定結果の記録は完了（PR #58〜#61）。§4 セキュリティレビューはトークン暗号化のみ完了、残項目は未実施。§5.3 初回リリース（タグ・GitHub Release）と §6 の実測は後続タスク。 | `REF:docs/plans.md#m7-ops` |
<!-- SYNC:END project-status -->

---

## 2. マイルストーン一覧

<a id="m0-setup"></a>
### M0: プロジェクトセットアップ（完了）
- [x] リポジトリの作成
- [x] ドキュメント管理規則の策定
- [x] GitHub Actions の設定
- [x] 検証スクリプトの作成

<a id="m1-specs"></a>
### M1: 仕様書・設計書・API 契約・計画書（完了）
- [x] `docs/specifications/overview.md`（ユーザーから見える振る舞いの仕様）
- [x] `docs/specifications/api.md`（API 契約: リソース・認証・エラー・ポート定義・モック設計）
- [x] `docs/designs/overview.md` と `docs/designs/api.md`（仕様と見出し一致・実装状態付き）
- [x] `api/openapi.yaml`（OpenAPI 3.1、`openapi-spec-validator` 通過、45 パス）
- [x] モックサーバーの設計（契約に対するモックの作り方。実装は M2）
- [x] 本書（M1 の進捗と M2 以降のマイルストーン計画）
- [x] 人間による仕様書・設計書のレビューとマージ（ユーザーが実施）

<a id="m2-frontend-mock"></a>
### M2: フロントエンド基盤 + モック接続
- [x] `web/` の雛形（Astro + Svelte + TypeScript strict、パッケージマネージャは npm）
- [x] 契約からの API クライアント生成（型 + フェッチャ）と CI での生成物差分チェック
- [x] 開発用モックサーバー（OpenAPI から起動）とテスト用インメモリモック（シード生成スクリプトは未導入: モックは Prism の example 応答と `web/src/test/` の手書きフィクスチャで代替中）
- [x] CI 拡張: 契約のスキーマ検証とモックのスモークテストを docs ジョブに追加
- [x] アプリシェル（レイアウト・i18n（ja/en）・ダーク／ライトテーマ・ルーティング）
- [x] 読者ビュー・プロジェクトページの UI 骨格（モックデータ駆動）
- [x] Tauri v2 の雛形（Web と同一コードベース）

完了条件: モックに接続した読者ビューとプロジェクトページがローカルで動くこと。**達成済み**（CI の docs ジョブで Prism モックのスモークテストとして検証: `docs/script/smoke-mock.sh` がモックを起動し、読者ビュー・プロジェクトページが接続する主要パス（/meta、/projects/{id}、/projects/{id}/reading、/projects/{id}/tree、/projects/{id}/setup）が 2xx を返すことを確認）。

<a id="m3-thin-slice"></a>
### M3: 薄いスライス — 公開と閲覧（Phase 1 最小）（完了）
- [x] バックエンド骨格（Rust + Axum、API 契約にのみ準拠）: `GET /meta`、認証（GitHub OAuth + PKCE）、セッション、認可ミドルウェア（仕様: REF:docs/specifications/m3.md、設計: REF:docs/designs/m3.md）— 実装済み。配置箇所は仕様・設計に未定だったため新規 crate `server/` に配置（PR 本文に記録）。実機検証: `GET /api/v1/meta` が 200 で契約どおりの応答、認証エンドポイントも契約どおり。单元テスト 11 件成功。
- [x] GitHub アダプターの最小実装（保管単位の作成、原子コミット、ツリー／ファイル取得、ETag）（仕様: REF:docs/specifications/m3.md、設計: REF:docs/designs/m3.md）— 実装済み。GitHub アクセスは `adapters/github/` 配下に閉じ込め、ポート経由で差し替え可能。契約スキーマ・型は `api/openapi.yaml` と `docs/designs/api.md` §7 に準拠。
- [x] 公開フロー: zip 取込 → novnow 軽量検証 → 保管単位作成 → hub 登録 → 公開ページ生成（仕様: REF:docs/specifications/m3.md、設計: REF:docs/designs/m3.md）— 実装済み。multipart/form-data パース（純粋 Rust 自前実装）、`POST /projects` ルート（`require_auth` 経由）、novnow 軽量検証（novnow 本体の仕様 §4.2・§4.3 と同一）、保管単位作成（ポート経由）、インメモリ hub 登録（ProjectRegistry）、公開ページ URL 生成（`{HUB_PUBLIC_BASE}/reading/?projectId=…`）。PR #42 で 5 件修正（zip ディレクトリ entry をファイル化しない・バイナリは Base64 で壊さない・保管単位作成後の失敗時は削除・複数行 TOML 値を読める・`schema_version` 検査はトップレベルのみ）。`cargo build`（警告 0）・`cargo test`（69 件）・`cargo clippy -D warnings` 通過。実機検証: サーバ起動で認証ゲート 401・`/meta` 200 を確認。
- [x] 読者ビュー本体（`/reading` の API 接続・本文表示、設計 §3.2）（仕様: REF:docs/specifications/m3.md、設計: REF:docs/designs/m3.md）
- [x] 公開ページへの事前描画と ETag キャッシュ（設計 §3.3）（仕様: REF:docs/specifications/m3.md、設計: REF:docs/designs/m3.md）
- [x] プロジェクト一覧・検索の最小実装（軽量インデックス、カーソルページネーション）（仕様: REF:docs/specifications/m3.md、設計: REF:docs/designs/m3.md）— 実装済み。`GET /projects`（一覧、`sort`・`cursor`・`limit`）と `GET /search/projects`（検索、`q`・`license`・`tag`・`sort`・`cursor`・`limit`）を公開（認証不要、契約に準拠）。バックエンドはインメモリ登録簿のスナップショットを走査する軽量インデックス（`project_index`）でカーソルページネーション（`nextCursor`、総件数は返さない）を実装。公開作品のみ対象。`cargo build`（警告 0）・`cargo test`（92 件）・`cargo clippy -D warnings` 通過。
- [x] 公開ウィザード UI（非エンジニア向け 4 ステップ）と公開完了画面（URL 提示）（PR #8 で実装・マージ済み）（仕様: REF:docs/specifications/m3.md、設計: REF:docs/designs/m3.md）

完了条件: 非エンジニアが zip をアップロードして公開でき、第三者が URL を開いて本文を読めること（本番相当環境）。

<a id="m4-collaboration"></a>
### M4: コラボレーション（変更提案・課題・自動マージ・チャット・通知）（完了）
- [x] ProposalPort／IssuePort／AutomergePort／CheckStatusPort の GitHub 実装と契約テスト（仕様: REF:docs/specifications/m4.md、設計: REF:docs/designs/m4.md）。`server/src/ports.rs` に 4 ポートと hub ドメイン型を定義し、`server/src/adapters/github/client.rs` に GitHub REST API（Pull Requests／Issues／Check Runs／Auto-merge）の呼び出しを追加、`server/src/adapters/github/mod.rs` に GitHub 実装を追加。ローカル mock GitHub API サーバー（axum）による契約テスト 5 件を追加（GitHub 応答形状→hub 型の写像と発信リクエストの REST 契約一致を検証）。検証: `cargo build` 警告 0・`cargo test` 97 件成功・`cargo clippy -D warnings` 通過（PR #44 としてマージ済み）
- [x] 4 ポートの HTTP ルート配線（提案系・課題系・automerge 系）と PR #44 レビュー由来のフォローアップ修正（仕様: REF:docs/specifications/m4.md、設計: REF:docs/designs/m4.md、契約: REF:api/openapi.yaml）。`server/src/routes/collab.rs` を作成し、`build_router` に提案 9・自動マージ 3・課題 7 のルートを登録（読み取りは公開、書き込みは `require_auth`）。`projectId`→`shell_id` 解決・カーソルページネーションを実装。フォローアップ修正として `list_proposals` の二段絞り込みと `get_automerge_state` の状態判定、`map_pr` の承認済み判定を追加し契約テストを拡張。CheckStatusPort の verify 系（`/verify`、`/verify/latest`、`/diagnostics`、`/jobs/{jobId}`）は novnow 妥当性検証で別責務のため配線見送り（判断記録: `REF:docs/handoff.md` 判断 9）。ルート統合テスト 11 件を追加。検証: `cargo build` 警告 0・`cargo test` 110 件成功（うち統合 11・契約 7）・`cargo clippy -D warnings` 通過（PR #45 としてマージ済み）
- [x] 変更提案 UI（一覧・詳細・差分・レビュー）と課題 UI（PR #16 で実装済み）（仕様: REF:docs/specifications/m4.md、設計: REF:docs/designs/m4.md）
- [x] 自動マージの予約・取消・状態表示（GitHub の auto-merge または cron 評価）（仕様: REF:docs/specifications/m4.md、設計: REF:docs/designs/m4.md）。提案の詳細画面に自動マージの状態表示（予約済み／評価中／取り込み済み／条件未達／競合で失敗）と予約条件（必要な承認数・必須チェック・競合なし）を追加し、予約（PUT `/projects/{projectId}/proposals/{number}/automerge`）・取消（DELETE 同パス）・状態取得（GET 同パス）を UI から操作可能にした。操作は発火記録とともに残す（設計 §4.1）。フロントエンドは hub API 契約のみに依存。ルートは PR #45 で配線済み。検証: `npm run check`（43 テスト成功）・`npm run build`（11 ページ生成）（PR #46 としてマージ済み）
- [x] ChatPort の hub 管理ストア実装とチャット UI（Phase 1 は 5 秒間隔の短間隔ポーリング）（仕様: REF:docs/specifications/m4.md、設計: REF:docs/designs/m4.md）
- [x] 通知センターと未読バッジ、ドメインイベントからの通知ファンアウト（仕様: REF:docs/specifications/m4.md、設計: REF:docs/designs/m4.md、契約: REF:api/openapi.yaml）。通知は hub 管理のインメモリストア（`server/src/notifications.rs` の `NotificationStore`）に保存し、`NotificationPort` ポート経由でアクセスする。契約の通知エンドポイントのうち `GET /notifications`（`kind`/`unreadOnly`/`Cursor`/`Limit`、200 で `X-Unread-Count`）と `POST /notifications/read`（`ids`（最大200）または `all`、204）の 2 件を実装（`server/src/routes/notifications.rs`）。**契約にないエンドポイントは作成しない**（`/notifications/settings` は未実装）。ドメインイベントのファンアウトは `server/src/routes/collab.rs` で、提案のコメント・マージ、課題の作成・コメントの書き込み成功后に操作者を含めて `NotificationPort::emit` を発火する。フロントエンドは通知種別（契約の `NotificationKind` 9 種）・未読バッジ・通知センター画面（`web/src/components/pages/NotificationsPage.svelte`）、`AppShell` の通知ベル＋未読バッジ（10 秒ポーリング）を実装し、hub API 契約のみに依存する。判断記録: `REF:docs/handoff.md` 判断 11。検証: web 側 `npm run check`（47 テスト成功・astro check 0 errors）・`npm run build`（12 ページ生成）、server 側 `cargo build`（警告 0）・`cargo test`（113 件成功、うち統合 3 件）・`cargo clippy -D warnings` 通過
- [x] GitHub Webhook 受信（署名検証）による公開ページ再生成とキャッシュ失効（仕様: REF:docs/specifications/m4.md、設計: REF:docs/designs/m4.md）。外部基盤（GitHub）からの Webhook を **サーバー内部のエンドポイント**（`POST /internal/webhook`）で受信し、**HMAC-SHA256 署名検証**（`X-Hub-Signature-256`）でなりすましを防ぐ（`server/src/webhook.rs`）。署名が不正・未設定・ヘッダ欠落のリクエストは拒否する。API 契約（`api/openapi.yaml`）には Webhook 用の公開エンドポイントが存在しないため、**契約には追加しない**。GitHub の概念（イベント名・`repository.full_name`）はアダプター層（`server/src/adapters/github/webhook.rs`）で吸収し、hub 語彙の `WebhookEvent` へ写す。検証後の **push イベント**に応じて対象プロジェクトの公開ページを**非同期ジョブ**で再生成し、キャッシュを失効させる（`RebuildPort` 経由、既定はロギング実装）。受信応答はブロックしない。処理結果はログに残し、失敗時は `WebhookStore::retry` で**手動再実行**できる（`server/src/routes/webhook.rs` に受信ルート、`server/src/lib.rs` に配線）。対象イベントは push を中心とし、非 push は受信自体を認めるが再生成は行わない。判断記録: `REF:docs/handoff.md` 判断 12。検証: server 側 `cargo build`（警告 0）・`cargo test`（131 件成功、うち Webhook 統合 5 件＋単体 13 件）・`cargo clippy -D warnings` 通過

完了条件: 派生 → 変更提案 → 承認 → 自動マージ → 通知、の一連の流れが本番環境で確認できること。

<a id="m5-novnow-features"></a>
### M5: novnow 特化機能（セットアップ URL・派生ツリー・診断）（完了）
- [x] DerivationPort（GitHub Fork 連携 + 派生レコード）と派生ツリー UI（`/derivatives`）（仕様: REF:docs/specifications/m5.md、設計: REF:docs/designs/m5.md）
- [x] セットアップ URL 発行と解決（`/projects/{id}/setup`、`/setup/resolve`）（PR #12 で実装済み）（仕様: REF:docs/specifications/m5.md、設計: REF:docs/designs/m5.md）
- [x] novnow アプリ側ハンドラ仕様の追補（仕様: REF:docs/specifications/m5.md、設計: REF:docs/designs/m5.md）。デスクトップ版は OS のカスタムスキーム（`novnow://`）、ブラウザ版は通常の URL でセットアップ URL を受け取る仕様を追補。受信後の取得→配置→初期化検証→エディタ開封の自動処理と、失敗時の失敗工程表示＋手動取得導線を仕様 §3.3・設計 §3.3 に追補。hub 側はセットアップ URL 発行・解決と取得元情報の提供（`ProjectPage.svelte` のブラウザ URL 表示・コピー・手動取得導線）で対応。契約変更なし
- [x] novnow 診断・エクスポートの非同期ジョブ基盤（JobPort）と実行環境（novnow の WASM 実行、不可なら GitHub Actions 上の novnow CLI）（仕様: REF:docs/specifications/m5.md、設計: REF:docs/designs/m5.md）
- [x] 変更提案差分への novnow 診断差分（新規混入／解消）の付与（仕様: REF:docs/specifications/m5.md、設計: REF:docs/designs/m5.md）。`diff_proposal` で PR の base/head のチェックランを `CheckStatusPort` 経由で取得し、novnow Failure チェックの introduced/resolved を `ProposalDiff.novnowDiagnosticsDelta` に算出（`server/src/adapters/github/mod.rs` の `compute_diagnostics_delta`）。フロントエンド表示は既存を流用。検証: server 側 `cargo build`（警告 0）・`cargo test`・`cargo clippy -D warnings` 通過
- [x] 公開前検証の本格化（novnow check 相当の診断を必須チェックに連動）（仕様: REF:docs/specifications/m5.md、設計: REF:docs/designs/m5.md）。`VerificationService`（`server/src/verification.rs`）が `JobContentPort` 経由でスナップショット取得＋`verify_snapshot` 同期検証を行い、結果を `VerificationStore` に保持。`POST /projects/{id}/verify`（認証必須）・`GET /projects/{id}/verify/latest`（匿名可）を `build_router` に配線（`routes/verify.rs`）。M4 判断 9 で見送りとなった verify 系の配線理由は `docs/handoff.md` 判断 20 に記録。検証: server 側 `cargo build`（警告 0）・`cargo test`（170 件成功）・`cargo clippy -D warnings` 通過

完了条件: セットアップ URL 一発で novnow アプリが作品を開き、診断結果が変更提案フローに乗ること。

<a id="m6-multiplatform"></a>
### M6: マルチプラットフォーム（Tauri・PWA）（実装済み）
- [x] Tauri v2 によるデスクトップビルド（Windows／macOS／Linux）と配布パイプライン（仕様: REF:docs/specifications/m6.md、設計: REF:docs/designs/m6.md）
- [x] PWA 化（manifest、オフラインシェル、読者ビューのオフライン閲覧）（読者ビュー本文のキャッシュ自体は M3 で先行実装済み、PR #19）（仕様: REF:docs/specifications/m6.md、設計: REF:docs/designs/m6.md）
- [x] Tauri secure storage へのセッション保管とカスタムスキームでのセットアップ URL 受信（仕様: REF:docs/specifications/m6.md、設計: REF:docs/designs/m6.md）
- [x] インストーラ署名またはストア配布の方式決定と実装（仕様: REF:docs/specifications/m6.md、設計: REF:docs/designs/m6.md）

完了条件: デスクトップアプリがセットアップ URL 経由で作品を開き、Web と同一の操作体系であること。

<a id="m7-ops"></a>
### M7: 運用・品質・OSS 公開準備（進行中）
- [x] 本番デプロイ（Workers + D1 を既定、VPS + Docker を代替）と外形監視・バックアップ・鍵ローテーション手順（仕様: REF:docs/specifications/m7.md、設計: REF:docs/designs/m7.md）— PR #58/#59 で完了（`deploy/` の資材と `.github/workflows/deploy.yml`・`monitoring.yml` を整備。サーバーの Worker ランタイム適応（`wasm32-unknown-unknown` / wasm-bindgen エントリポイント、`deploy.yml`/`wrangler.toml` のパス整合）も実装。外部サービスの有効化はアカウント側の操作）。**VPS + Docker 構成の静的配信経路**は判断 29 で整備済み（`edge`（nginx）が `web/dist` を配信し、`/api/`・`/internal/` のみ `hub` へ逆プロキシ。`hub` はホスト非公開）
- [x] CI の拡張（契約互換性検査（oasdiff 相当）、`cargo audit`／`npm audit`、カバレッジゲート）（仕様: REF:docs/specifications/m7.md、設計: REF:docs/designs/m7.md）— PR #56 で完了
- [ ] セキュリティレビュー（zip 取込・CSP・トークン暗号化・権限判定）と依存ライセンスの棚卸し（仕様: REF:docs/specifications/m7.md、設計: REF:docs/designs/m7.md）— トークン暗号化は PR #54/#55 で完了。zip 取込のパス traversal 対策・権限判定は実装済みだが、CSP と依存ライセンスの棚卸しは未実施
- [ ] ドキュメント整備（セルフホストガイド・運営ポリシー・CHANGELOG）と初回リリース（仕様: REF:docs/specifications/m7.md、設計: REF:docs/designs/m7.md）— ドキュメント整備は PR #60 で完了。初回リリースは別途指示待ち
  - [x] セルフホストガイド（`docs/self-host-guide.md`、M7 §5.1）を作成（PR #60）
  - [x] 運営ポリシー（`docs/operating-policy.md`、M7 §5.2）を作成（PR #60）
  - [x] CHANGELOG（`CHANGELOG.md`）を作成（PR #60）
  - [x] リリースノート草案（`docs/release-notes-v0.1.0.md`、M7 §5.3、v0.1.0）を作成（PR #60。タグ・GitHub Release は作成せず、別途指示待ち）
  - [ ] 初回リリース（タグ `v0.1.0` の作成・GitHub Release の公開は別途指示待ち）
- [x] 契約にある読み取り系エンドポイントの配線（仕様: REF:docs/specifications/api.md、設計: REF:docs/designs/api.md、契約: REF:api/openapi.yaml）— ドキュメント同期チェックで判明した未配線（判断 27）のうち、読者・セットアップ系の 6 経路（`GET /projects/{projectId}/tree`・`/file`・`/reading`・`/setup`、`GET /setup/resolve`、`POST /projects/{projectId}/releases`）を匿名可／認証必須の契約どおりに `build_router` へ配線。`projectId`→保管単位の解決は既存の `ProjectRegistry` パターンを再利用し、応答に保管基盤の語彙を漏らさない。あわせて `ContentPort` のファイル読み取りを「GitHub の base64（改行入り）を復号し、UTF-8 妥当なら `utf8`、不正バイトなら `base64`」に修正。契約は変更しない。判断は `REF:docs/handoff.md` §4 判断 28
  - [x] 配線: `server/src/routes/contents.rs`（tree・file）、`server/src/routes/reading.rs`（reading）、`server/src/routes/setup.rs`（setup・setup/resolve）、`server/src/routes/releases.rs` と `server/src/releases.rs`（releases）
  - [x] 検証: `cargo build`（警告 0）・`cargo test`（218 件成功）・`cargo clippy --locked --all-targets -- -D warnings` 通過。実サーバー起動（別プロセスの保管基盤代役）で 6 経路すべて 200／201 を実測し、未登録 404・不正入力 400・未認証 401・契約に無い `GET /releases` 405 も確認
  - [x] 配線: `GET /projects/{projectId}`（詳細、匿名可・非公開／取り下げ済みは 404 で秘匿、一覧と同じ写像を共有）— 判断 29
  - [ ] 契約に残る未配線 17 操作（T2 で分割投入。下記 §2.1 のバッチ計画を参照）
- [ ] **T2: 未配線 18 操作の分割投入**（仕様: REF:docs/specifications/api.md §5、設計: REF:docs/designs/api.md §5）— T1 完了を受けて着手。18 操作の内訳は**契約に残る 17 操作**と、**契約に無い `GET /projects/{projectId}/releases` 1 操作**（判断 28(a) の再検討トリガー待ち・本タスクでは実装しない）。分割案は §2.1。
  - [x] バッチ 1: `/users/*` 4 操作＋`GET /search/users`（§2.1 の `A`）— 配線・検証済み（判断 30）
  - [x] バッチ 2: チャット 6 操作（`A` の `/users/me` に依存。§2.1 の `B`）— 配線・検証済み（判断 31）
  - [x] バッチ 3: `PATCH`/`DELETE /projects/{projectId}`＋`GET|PATCH /notifications/settings`（§2.1 の `C`）— 配線・検証済み（判断 32）。可視性ゲートと `X-Unread-Count` を同梱
  - [ ] バッチ 4: `PUT /projects/{projectId}/file`＋`POST /projects/{projectId}/commit`（§2.1 の `D`）
  - [ ] バッチ 5（保留）: `GET /projects/{projectId}/releases`（契約追加が前提。§2.1 の `E`）
- [x] 性能目標の実測検証（LCP・API p95・検索）とコスト実測（仕様: REF:docs/specifications/m7.md、設計: REF:docs/designs/m7.md）— 実測可能項目の測定と記録は PR #61 で完了。実際のブラウザ/サーバー/本番実測は後続タスク
  - [x] 測定結果記録（`docs/performance-measurement.md`、M7 §6.1・§6.2）
  - [ ] LCP 実際のブラウザ実測（Chrome/Lighthouse 未インストールのため未実施、後続タスク）
  - [ ] API p95 実際のサーバー実測（Rust ツールチェーン未インストールのため未実施、後続タスク）
  - [ ] 月間可用性実際の本番実測（本番環境未デプロイのため未実施、後続タスク）
  - [ ] コスト実際の使用量実測（本番環境未デプロイのため未実施、後続タスク）

完了条件: OSS として一般公開できる状態。

<a id="t2-unwired-ops"></a>
### T2: 未配線操作の分割投入（進行中）

契約（`REF:api/openapi.yaml`、61 操作）に対してネイティブサーバーの `build_router`（`REF:server/src/lib.rs`）が配線済みの操作は **59**（バッチ A・B・C 完了時点）。**未配線は 2 操作**（バッチ D の 2）で、これに**契約に存在しない `GET /projects/{projectId}/releases` 1 件**（判断 28(a)、実装しない）を加えた **7 操作**が T2 の残り。`POST /internal/webhook` は契約外の内部エンドポイント（判断 12）で、この数に含めない。

#### 分割方針

依存関係（あるバッチの応答が次のバッチの前提になるもの）と、フロントエンドが既に接続済みかどうかで分割する。1 バッチ＝1 PR。

| バッチ | 対象操作 | 認証 | 分割の理由 |
|---|---|---|---|
| **A** | `GET /users/me`・`PATCH /users/me`・`GET /users/{handle}`・`GET /users/me/projects`・`GET /search/users` | 要認証／匿名可 | 利用者像の基盤。チャットの編集・削除の権限判定（投稿者判定）と `PATCH /users/me` の通知設定が後続バッチの前提になるため最初に置く。5 操作で閉じており、既存の `ProjectRegistry` と同じ「インメモリ登録簿＋ポート経由」の型で実装できる |
| **B** | チャット 6 操作（`GET|POST /chat/channels`・`GET|POST /chat/channels/{channelId}/messages`・`PATCH|DELETE .../messages/{messageId}`） | 匿名可／要認証 | **フロントエンド（`REF:web/src/components/pages/ChatPage.svelte`）が 6 操作すべてを既に呼んでおり、サーバー未配線のため実運用では動かない**。当初の設計では参照実装（`REF:web/server/chat-api.mjs`）のみで、ネイティブサーバー側が無い。投稿者判定に `A` の利用者像を使うため `A` の後 |
| **C** | `PATCH /projects/{projectId}`・`DELETE /projects/{projectId}`・`GET /notifications/settings`・`PATCH /notifications/settings` | 所有者／要認証 | プロジェクトの更新・取り下げは `to_project_response` の写像を共有でき、`ETag`／`If-Match` の楽観ロックはチャット（`B`）と同じ規約を再利用する。通知設定は `NotificationStore` の拡張で閉じる |
| **D** | `PUT /projects/{projectId}/file`・`POST /projects/{projectId}/commit` | 所有者／協働者 | **保管基盤への書き込み**であり、他バッチと独立して危険度が高い（パス検証・原子性・競合時のリトライ）。読み取り系の `ContentPort` とは別のポート（書き込み系）を要するため最後に置く |
| **E**（保留） | `GET /projects/{projectId}/releases` | 匿名可 | **契約に存在しない**ため実装しない。判断 28(a) の再検討トリガー（novnow アプリが版を選択して取得する要件／作品ページに版履歴を出す仕様）に該当した場合のみ、契約追加とセットで着手する |

#### バッチ B（チャット）の実装方針（実装済み・判断 31）

チャットの**参照実装**（`REF:web/server/chat-port.mjs`・`REF:web/server/chat-api.mjs`）が既に存在し、`REF:web/src/components/pages/ChatPage.svelte` が 6 操作すべてをその参照実装の意味論で呼んでいる。ネイティブサーバー側は未配線のため、本番構成ではチャット画面が動かない。バッチ B はこの 6 操作を `build_router` に配線する。

- **意味論は参照実装に合わせる**（独自仕様を発明しない）: 論理削除の本文置換、`mentions` の抽出規則、`etag`（本文・編集日時・作成日時・削除状態から導出）による `If-Match` 照合、`unreadCount` は「自分以外の未削除メッセージのうち既読位置より後の件数」。
- **永続化はしない**（インメモリ）。参照実装は SQLite だが、ネイティブサーバーは登録簿・通知・リリース・利用者像と同じくインメモリであり、DB 導入時に差し替える方針（判断 2・30）。永続化の要否は別途の判断とする。
- 契約（`REF:api/openapi.yaml`）と `docs/specifications/` は変更しない。

#### バッチ C（プロジェクト更新・取り下げ・通知設定）の実装方針（実装済み・判断 32）

契約の残り 4 操作（`PATCH`/`DELETE /projects/{projectId}`、`GET`/`PATCH /notifications/settings`）を配線する。加えて、契約が **2xx 応答 59 件すべて**に要求している `X-Unread-Count` を本バッチで拾い、`DELETE` を成立させるために必要な**読み取り可視性ゲート**も同梱する（判断 32）。

- **C-5（可視性ゲート）を先に入れる**。`tree`／`file`／`reading`／`setup` は `resolve_shell`／`resolve_project` で存在しか見ておらず `visibility` を参照していなかったため、**非公開プロジェクトの本文も projectId を知っていれば匿名で取得できた**。`DELETE` の意味は仕様 §5.3「公開の取り下げ」であり、これが無いと「取り下げたのに読める」機能になる。判定は `REF:server/src/routes/chat.rs` の `ensure_project_visible` を `REF:server/src/routes/shared.rs` へ移し、チャットと読み取り 4 経路で共用する（重複実装を作らない）。
- **C-1 `etag` は hub 導出値へ統一する**。従来は作成時に保管基盤の ETag をコピーしていたため、タイトルだけ更新しても版が進まず `If-Match` が常に成功していた。内容（ID・タイトル・説明・タグ・公開範囲・ライセンス・派生方針・作成/更新時刻）から **FNV-1a 64bit** で導出する（判断 30(c)・31(e) と同じ方針）。`GET /projects/{projectId}` の `etag` の**値が変わる**（型・用途は不変）。保管基盤の ETag は `tree`／`file` のコンテンツ版として残る。
- **C-2 `DELETE` は保管基盤を消さない**。`ProjectStoragePort::delete_project_shell` は `DELETE /repos/{full_name}` を呼ぶ**実削除**であり、仕様 §5.3 の「GitHub リポジトリは削除しない」に反する。したがって `DELETE /projects/{projectId}` は登録簿の `visibility` を `archived` にするだけとし、**`delete_project_shell` は呼ばない**（ポートは残るが呼び出し元を作らない）。
- **C-3 通知設定は 27 件を既定値で返す**（9 kind × 3 channel）。既定は `in_app` のみ `true`、`email`／`web_push` は `false`（配信自体が `in_app` のみのため）。`PATCH` は**送られた組だけを upsert** し、送られなかった設定は据え置く。設定全体の `ETag` による `If-Match` 照合（不一致 409）。`NotificationStore::emit` の**先頭 1 か所**で `in_app` の `enabled` を見てスキップし、設定が実際に効くようにする。
- **C-4 `X-Unread-Count` はミドルウェア 1 か所**で付与する（認証済み・2xx のみ）。個別ハンドラで足すと「59 件中 6 件だけ一致」という中途半端な状態が残るため。**`RateLimit-*` は作らない**（レートリミット機構そのものが未実装で、値を返すと嘘になる。T3 へ送る）。**`Idempotency-Key` も本バッチでは見送る**（対象は `POST` 12 操作で、バッチ C の 4 操作はいずれも対象外。横断実装は独立バッチが妥当）。
- **UI は作らない**（`notifications/settings` を呼ぶ画面は存在せず、契約も UI を要求しない）。フロントエンドは変更しない。
- 契約（`REF:api/openapi.yaml`）と `docs/specifications/` は変更しない。

#### 進め方の制約

- **契約（`api/openapi.yaml`）を変更しない**。`docs/specifications/` も変更しない（記述ミスの修正を除く）。
- 各バッチで `REF:docs/designs/api.md` §5 の該当節の「状態:」行を実態に更新し、実装判断を `REF:docs/handoff.md` §4 に記録する。
- バッチごとに CI を緑にしてから次のバッチへ進む。

---

## 3. フェーズ別実行順序

1. **M2 → M3**: 契約とモックを先に固め、薄いスライス（公開と閲覧）を最短で本番に乗せる。M3 完了時点で「URL で開いて読める」という最小の価値が生まれる。
2. **M4 と M5**: M4 は M3 の認証・プロジェクト基盤の上にコラボレーションを載せる。M5 は M3 の検証基盤と M4 の提案フローに乗るため、M4 と並行しつつ順次投入する。
3. **M6 → M7**: マルチプラットフォーム化は Web が安定してから、運用・公開準備は最後に一括で行う。

依存関係の要点:

- バックエンド（別途開発）は API 契約にのみ準拠すればよく、M2 のフロントエンドはモックで先行開発できる。
- GitHub アダプターは M3 の最小 2 ポートから始め、M4 でコラボレーション系、M5 で派生・ジョブへと拡張する。
- 公開ページ（読者ビュー）は M3 で CDN キャッシュ前提の静的化を行い、M7 で実測と調整を行う。

---

## 4. 未実装・未計画の機能

大規模な機能追加で当面実装予定がないものはここに記録する。

<a id="unplanned"></a>
- Phase 2: hub 自前バックエンドへの移行（GitHub 依存の完全除去、二重書き検証期間を経て実施）
- 通知チャネルの追加（メール・Web Push・外部チャット連携）
- セルフホスト配布物（ワンクリックデプロイ・移行ツール）
- 高度な検索と類似作品レコメンド
- プラグイン機構（独自ライセンステンプレート・独自検証ルール）
- 出所証明（コミット署名・透明性ログ・SLSA プロベナンス）
- 通知の 90 日自動パージを含む保持ポリシーの精緻化

---

<a id="persistence"></a>
### 利用者像とチャットの永続化（方針提案・T2 バッチ B 時点で未実装）

利用者像（`REF:server/src/users.rs`、判断 30）・チャット（`REF:server/src/chat.rs`、判断 31）・**通知設定**（判断 32、`NotificationStore` 内）は、登録簿・通知・リリースと同じく**インメモリ**で持っている。したがって**プロセスの再起動でプロフィールの変更・ルーム・メッセージ・既読位置・通知設定がすべて消える**。読者は読めるが、投稿物は残らない。この状態は「フロントエンドが既に呼んでいる 6 操作が本番で動く」という T2 の目的は満たすが、**利用者が書いたものを失う**ため、公開運用の前提としては不足している。方針を以下に整理し、実装は別タスク（T3 相当）に送る。

**T2 の範囲で実装しない理由**: 永続化は 1 機能の追加ではなく、ストア層の差し替え（`UserPort`／`ChatPort` の実装追加）、スキーマのマイグレーション、複数インスタンス時の整合（既読位置の更新競合）、バックアップ・保持ポリシーまで含む横断的な変更になる。加えて設計 §6.1 の DB スキーマ（`chat_channels`・`chat_messages`・`chat_room_reads`・`users`）と、参照実装の SQLite スキーマ（`REF:web/server/chat-port.mjs`）の突き合わせという設計判断を伴うため、1 PR のバッチに混ぜない。

**推奨案（第 1 候補）: 参照実装のスキーマをそのまま正として SQLite に寄せる。**

- チャットは `REF:web/server/chat-port.mjs` が既に SQLite スキーマ（`chat_channels`／`chat_messages`／`chat_room_reads`）を持ち、`unreadCount` の SQL もそこにある。**サーバー側だけを同じ形に寄せれば、意味論の二重実装を解消できる**（現在は JS と Rust で同じ規則を 2 回書いており、片方だけ直る危険がある）。
- 利用者像は `users`（id・handle・display_name・avatar_url・bio・created_at・etag の導出元）を 1 表で足りる。`ensure_from_identity` の冪等登録は `INSERT ... ON CONFLICT DO NOTHING` にそのまま写像できる。
- 実装形態は `ports.rs` の trait を変えずに `SqliteUserStore`／`SqliteChatStore` を足し、`build_app_state` で差し替える（判断 2 の「DB 導入時に差し替えのみで移行」を実行する形）。**既存のインメモリ実装はテスト・開発用に残す**。
- 依存追加は `rusqlite`（bundled）1 つで足りる見込み。ただし本サンドボックスは crates.io に到達できないため、**依存追加は CI で確認する必要がある**（オフラインで完結する現状の `--locked --offline` 運用と衝突する点に注意）。

**代替案（第 2 候補）: マネージド DB（Postgres 互換）へ寄せる。** 複数インスタンス・読み書き分離・監査ログまで見据えるならこちらだが、VPS + Docker の小規模構成（判断 29）には過剰で、コスト制約にも反する。Phase 2（hub 自前バックエンドへの移行）で再検討する。

**最小案（第 3 候補）: チャットだけファイル追記（JSON Lines）で残す。** 依存追加なしで再起動をまたげるが、既読位置と `unreadCount` の整合、同時書き込み、編集・削除の反映を自前で持つことになり、**SQLite より実装量が増える**。長期運用には向かない。

**判断の分かれ目**: 「再起動で投稿が消えることを許容するか」。許容するなら現状維持で、T2 の範囲は閉じる。許容しないなら第 1 候補を T3 の最初のバッチとして切り出す。**いずれの場合も本タスクでは実装しない**（ユーザーの指示: 範囲を超えるなら方針提案のみ）。

**着手時の作業項目（第 1 候補を選んだ場合）**:

- [ ] `server/src/users.rs`・`server/src/chat.rs` のインメモリ実装を trait 越しに残したまま、SQLite 実装を追加する（`ChatPort`／`UserPort` のシグネチャは変えない）
- [ ] マイグレーション（`migrations/NNNN_*.sql`）を追加し、`chat_channels`・`chat_messages`・`chat_room_reads`・`users` を作る（設計 §6.1 と参照実装のスキーマを突き合わせる）
- [ ] `HUB_DATABASE_PATH` を設定に足し、未設定時は従来どおりインメモリ（開発・テストの既定を壊さない）
- [ ] 既読位置の更新競合（同一利用者の同時読み取り）を `INSERT ... ON CONFLICT ... DO UPDATE` で単文化する
- [ ] 再起動をまたぐ統合テスト（投稿 → 再起動 → 履歴と未読が保たれる）を追加する
- [ ] 保持ポリシー（通知の 90 日パージに相当するチャットの扱い）を決める

---


<a id="followups"></a>
### 依存更新の恒久対策（T1 の CI 修正で生じたフォローアップ・未着手）

T1（PR #64）の CI 修正で、`REF:.github/workflows/lockfile.yml` の `cargo generate-lockfile` が `REF:src-tauri/Cargo.toml` のキャレット制約（`tauri = "2"`）の範囲で常に最新へ再解決し、Rust クレートだけが上がって NPM 側（`@tauri-apps/api`）が取り残される問題が表面化した。T1 では NPM 側を 2.13 系へ追従させて CI を緑にしたが（`REF:docs/handoff.md` §4 判断 29(e)）、**発生自体を防ぐ恒久対策は未着手**。本タスク（T2）では実装せず、記録のみ行う。

- [ ] `lockfile.yml` の生成方法を `cargo generate-lockfile`（最新へ再解決）から `cargo update --workspace`（既存の解決を維持）へ変更し、意図しない一括更新を止める
- [ ] Rust クレートと NPM パッケージの minor 一致を CI で機械的に検査する（`tauri` クレートと `@tauri-apps/api` の minor を比較し、不一致なら失敗させる）
- [ ] `src-tauri/Cargo.toml` に実質的な上限（`~2.13` 等）を置くか、Renovate／Dependabot 相当の専用 PR で更新する運用へ切り替える
- [ ] 上記を実施したうえで、機能ブランチに `src-tauri/Cargo.lock` の更新が混入しないようにする（T1 の PR では分離できずに残った）
