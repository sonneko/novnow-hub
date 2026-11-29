# VPS + Docker 構成のエッジ nginx イメージ（M7 §2.1）。
#
# 役割: TLS 終端の外側で「静的公開ページ（web/dist）」を配信し、
# API（/api/）と内部 Webhook（/internal/）だけを hub サーバーへ逆プロキシする。
# サーバーは API のみを配信する不変条件を保つため、静的配信はこのイメージが担う
# （判断: `REF:docs/handoff.md` §4 判断 29）。
#
# ビルドは `REF:deploy/vps-docker/docker-compose.yml` がリポジトリのルートを
# コンテキストにして行う（`web/` を参照するため）。
#
# 秘密は焼き込まない。TLS 証明書はアカウント側で取得し、ボリュームでマウントする。

# ---- ステージ1: web の静的成果物を構築 ----
FROM node:22-alpine AS web-build
WORKDIR /app
COPY web/package.json web/package-lock.json* ./
# `npm ci` は lockfile 必須。lockfile が無い場合に備えて `npm install` に退避する。
RUN if [ -f package-lock.json ]; then npm ci; else npm install; fi
COPY web/ ./
RUN npm run build

# ---- ステージ2: nginx 本体 ----
FROM nginx:1.27-alpine AS edge

# 静的公開ページを配置する（nginx 設定の `root` と一致させる）。
COPY --from=web-build /app/dist /usr/share/nginx/html

# サーバー設定と共通スニペットを配置する。既定の `default.conf` は無効化する。
RUN rm -f /etc/nginx/conf.d/default.conf
COPY deploy/vps-docker/nginx/novnow-hub.conf /etc/nginx/conf.d/novnow-hub.conf
COPY deploy/vps-docker/nginx/snippets/ /etc/nginx/snippets/

# 待受ポート（HTTP は HTTPS へリダイレクトするため 80 も開ける）。
EXPOSE 80 443

# nginx 公式イメージの既定 CMD（`nginx -g 'daemon off;'`）をそのまま使う。
