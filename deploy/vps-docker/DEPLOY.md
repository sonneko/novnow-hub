# VPS + Docker デプロイ手順（代替構成、M7 §2.1）

本手順は novnow-hub を **VPS 上の Docker** に本番デプロイする代替構成の手順。既定構成（Workers+D1）と比べ、既存の VPS 運用を流用できる利点がある。

## 前提（アカウント側の操作）

以下の設定は **VPS のアカウント側で操作が必要**。本リポジトリでは行えない。

1. **VPS の用意**（クラウドプロバイダ等）と、ドメインの取得・DNS 設定。
2. **Docker と nginx のインストール**（VPS 側で実行）。
3. **TLS 証明書の取得**（Let's Encrypt 等、アカウント側で操作）。
4. **秘密の設定**（リポジトリには載せない）：
   - `deploy/vps-docker/.env` を `.env.example` を参考に作成（`REF:.gitignore` で除外）。
   - `HUB_GITHUB_OAUTH_CLIENT_ID` / `HUB_GITHUB_OAUTH_CLIENT_SECRET` / `HUB_GITHUB_OAUTH_REDIRECT_URI`
   - `HUB_WEBHOOK_SECRET`

## デプロイの流れ

1. **リポジトリを VPS にクローン**。
2. **環境変数を設定**: `deploy/vps-docker/.env` を作成し、アカウント側で値を入力。
3. **TLS 証明書を配置**: `deploy/vps-docker/certs/`（既定。`HUB_CERT_DIR` で変更可）に
   `novnow.example.com.fullchain.pem` と `novnow.example.com.key` を置き、
   `REF:deploy/vps-docker/nginx/novnow-hub.conf` の `ssl_certificate` を実際の名前に合わせる。
   証明書はリポジトリに置かない（`REF:.gitignore` で除外）。
4. **イメージをビルド・起動**: `edge`（nginx）と `hub`（API）の 2 サービスが起動する。
   ```sh
   cd deploy/vps-docker
   docker compose up -d --build
   ```
   - `edge` … ホストの `80`／`443` を公開。静的公開ページ（`web/dist`）を配信し、
     `/api/` と `/internal/` だけを `hub:8080` へ逆プロキシする。
   - `hub` … API のみを配信。ホストへは公開しない（`expose` のみ）。
5. **検証**: 公開ドメインの `/`・`/reading/?projectId=…`・`/api/v1/meta` が 200 で応答することを確認
   （`REF:deploy/monitoring/healthcheck.sh` で自動化）。TLS 証明書が未配置の間は
   `http://<host>/healthz` だけが 200 を返すので、その状態でも外形監視の生死を確認できる。

## ロールバック

- Docker イメージはタグで管理するため、**直前の正常なイメージタグに戻す**ことでロールバックできる。
- データ永続化は `hub-data` ボリュームを用いる。破損時は `REF:deploy/backup/BACKUP.md` のバックアップから復元。

## 補足（判断記録）

- **nginx 逆プロキシ**: VPS 構成では nginx で TLS 終端と反向代理を行い、サーバーは HTTP で待受する。判断は `REF:docs/handoff.md` §4 判断 22 に記録。
- **静的配信の分担**: 静的公開ページはサーバーではなくエッジ nginx が配信する（`location /` は `try_files`）。
  サーバーに静的な配信コードを足さないのは「サーバーは API のみ」という不変条件を守るため。
  証明書未配置でも外形監視が通るよう `/healthz` を用意し、HTTP は `/healthz` 以外を HTTPS へ 301 する。
  判断は `REF:docs/handoff.md` §4 判断 29 に記録。
- ドメイン・証明書・秘密の設定はアカウント側の操作。本リポジトリは手順と設定のみを整える。
