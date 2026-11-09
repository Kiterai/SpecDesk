# SpecDesk

チームでMarkdown仕様書を共同編集し、開発ごとの仕様反映状況を管理するWebアプリです。

## セットアップ

DockerとDocker Composeを用意してください。

```sh
cp .env.example .env
# .env の INITIAL_ADMIN_EMAIL / INITIAL_ADMIN_PASSWORD を必ず変更
docker compose up --build -d
```

- アプリ: http://localhost:8080
- 開発用メール受信箱（Mailpit）: http://localhost:8025
- 初期管理者はデータベースが空の場合のみ作成されます。パスワードは12バイト以上必要です。
- データと画像は `specdesk-data` ボリュームに永続化されます。
- 公開時はHTTPSを使用し、`PUBLIC_URL`・`COOKIE_SECURE=true`・外部SMTPを設定してください。Mailpitは開発用です。
- 誰でも登録できるようにする場合は `.env` の `ALLOW_SIGNUP=true` を設定してください（既定は招待制）。確認メールのリンクは15分間有効です。

詳しくは [運用・開発ガイド](docs/development.md) を参照してください。

## ファイル構成

```text
backend/             Rust/Axum API・SQLite・WebSocket
frontend/            Vue 3/TypeScript の画面
cli/                 Node.js 24以降の常駐ワーカー連携CLI（追加依存なし）
agent/               エージェント向け仕様・実装状況
docs/                人間向けの開発・運用ドキュメント
docker-compose.yml   アプリと開発用メールサーバ
```

## 主な依存ライブラリ

- バックエンド: Axum、Tokio、rusqlite（SQLite同梱）、Loro、Argon2、lettre、image
- フロントエンド: Vue 3、Vue Router、Loro CRDT、CodeMirror 6、marked、DOMPurify、diff
- 検証・ビルド: TypeScript、Vite、Vitest、Prettier、Cargo

## 機能

招待制／公開ユーザ登録、ログイン・パスワードリセット、管理メンバーによるプロジェクトのメンバー管理、Markdown共同編集・画像添付・編集履歴、開発への仕様書参照と反映管理、プロフィール設定、管理者によるユーザ管理を提供します。

ワーカーキーは `review`・`complete` を個別設定できます。[常駐CLI](docs/worker-cli.md) は複数キーを監視し、実装開始・新しいレビュー回答時に設定したローカルコマンドを実行します。

開発専用の暫定仕様書はユーザーとワーカーが編集でき、実装中はユーザーにはプレビューのみを表示します。実装画面では通常仕様書と合わせた開始間diffと、暫定仕様書の開始→完了diffを確認できます。対応するHTTP API・MCPは [開発ドキュメント](docs/development.md#暫定仕様書) に記載しています。
