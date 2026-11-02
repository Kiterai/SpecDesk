# 開発・運用ガイド

## ローカル開発

Rust（edition 2024対応の安定版）、Node.js 24、C/C++ビルド環境が必要です。WindowsではVisual Studio Build Toolsの「C++によるデスクトップ開発」を導入してください。

```sh
cd frontend
npm ci
npm run build
cd ../backend
# 環境変数を設定してから起動（.env はローカル実行では自動読込しません）
INITIAL_ADMIN_EMAIL=admin@example.com \
INITIAL_ADMIN_PASSWORD=development-only-password \
PUBLIC_URL=http://localhost:8080 \
cargo run
```

上記はBashの例です。PowerShellでは `$env:変数名="値"` で設定してください。起動後は http://localhost:8080 を開きます。

画面のホットリロードを使う場合は、バックエンドの `PUBLIC_URL=http://localhost:5173` に設定し、別ターミナルで `cd frontend && npm run dev` を実行して http://localhost:5173 を開きます。APIとWebSocketはVite経由で8080番に接続されます。

## 検証

```sh
cargo fmt --manifest-path backend/Cargo.toml -- --check
cargo test --manifest-path backend/Cargo.toml --locked
cd frontend
npm run build
npm test
npm run format:check
```

結合テストは専用の空データベースで起動したサーバに対して実行します。既存データのある環境や本番には実行しないでください。

```sh
# リポジトリ直下、テスト用サーバ（先に cargo build を実行）
INITIAL_ADMIN_EMAIL=admin@example.test \
INITIAL_ADMIN_PASSWORD=Test-only-password-2026 \
PUBLIC_URL=http://localhost:18080 BIND_ADDRESS=127.0.0.1:18080 \
DATABASE_PATH=.cache/integration.db STATIC_PATH=frontend/dist \
SMTP_HOST=127.0.0.1 SMTP_PORT=1025 backend/target/debug/specdesk

# 別ターミナル
cd frontend
npm run test:smoke
```

結合テストは1025番にテスト用SMTP受信サーバを立て、招待・メール変更・リセットまで確認します。Mailpitなどが同じポートを使用していないことを確認してください。接続先の変更は `SMOKE_URL`、初期アカウントの変更は `SMOKE_ADMIN_EMAIL` / `SMOKE_ADMIN_PASSWORD` で指定できます。SMTP通信を許可しないサンドボックスでは `SMOKE_SKIP_MAIL=1` でメール関連の検証だけ明示的に除外できます。GitHub Actionsにはメールを含めた結合テストを設定しています（実際のCI結果は別途確認が必要です）。

## 環境変数

| 変数 | 用途・既定値 |
| --- | --- |
| INITIAL_ADMIN_EMAIL / INITIAL_ADMIN_PASSWORD | データベースが空の場合の初期管理者。必須 |
| INITIAL_ADMIN_NAME | 初期表示名。既定は「管理者」 |
| PUBLIC_URL | ブラウザからアクセスする正規URL。メールのリンク・Origin検査に使用。既定 `http://localhost:8080` |
| COOKIE_SECURE | HTTPS公開時は `true`。既定 `false` |
| DATABASE_PATH | SQLite保存先。ローカルは `data/specdesk.db`、コンテナは `/data/specdesk.db` |
| BIND_ADDRESS | 待受アドレス。ローカルは `127.0.0.1:8080` |
| STATIC_PATH | ビルド済み画面の場所。ローカルは `../frontend/dist`（backendから起動する場合） |
| SMTP_HOST / SMTP_PORT | SMTP接続先。ComposeではMailpitの1025番 |
| SMTP_FROM | 送信元アドレス |
| SMTP_USERNAME / SMTP_PASSWORD | SMTP認証情報。認証不要の場合は空 |

SMTPの465番はTLS、587番はSTARTTLSです。それ以外は開発用の平文接続です。外部SMTPで平文接続は使用しないでください。

## 利用の流れ

1. 初期管理者でログインし、右上メニューの「システム管理」からメンバーを招待します。
2. 招待先は48時間以内にメールのURLから登録します。
3. ホームでプロジェクトを作成し、メンバーを追加します。
4. 仕様書一覧の＋からMarkdownを編集します。変更は自動保存されます。
5. 開発を作成して仕様書を選択します。未反映の仕様書は赤く表示されます。
6. 実際の開発に反映後、「仕様の適用」で現在の仕様を反映済みにします。

「仕様の適用」は実装コードを変更する操作ではありません。反映状況を記録する操作です。

## 改名・削除・参照解除

- プロジェクト画面の仕様書・開発カードを右クリックすると「名前を変更」「削除」を選べます。キーボードではカードにフォーカスしてShift+F10でも表示できます。
- 改名はポップアップのOKで確定し、最終更新日時や仕様の反映状態は変えません。開発画面では開発名の右隣のボタンからも変更できます。
- 参照されている仕様書は削除できず、確認画面に参照元の開発名が表示されます。
- 開発画面の仕様書カードから「参照を削除」を選ぶと、仕様書本体を残して参照だけを削除できます。開発に必要な最後の1件は削除できません。
- 開発自体を削除した場合も仕様書本体は残ります。仕様書の削除では編集履歴・添付画像も削除されます。
- ナビゲーションは上部ヘッダのパンくずに統一しています。上位項目からプロジェクトや一覧に移動できます。

## 永続化と共同編集

- SQLiteにユーザ、セッション、仕様、Loroスナップショット、履歴、画像を保存します。
- 仕様書本文はLoroの `content` テキストをWebSocketで同期します。サーバは受信データをLoroで取り込み、永続化後に配信します。
- 切断中の編集はページ内に保持され、再接続時に再送します。未保存のまま画面を離れると確認が出ます。ブラウザ終了後のオフライン復元は未対応です。
- 本文の履歴はサーバが受信した変更単位です。タイトル変更も記録します。
- 編集者の表示はエディタ内ではWebSocket、プロジェクト画面では4秒間隔で更新します。
- 単一アプリプロセスで運用してください。複数レプリカ間での共同編集配信は未対応です。

## セキュリティと運用

- パスワードはArgon2、セッション・確認用トークンはSHA-256ハッシュで保存します。
- 招待は48時間、メール変更とパスワードリセットは15分間有効です。確認用トークンは使い捨てです。
- セッションは7日間。パスワード変更・リセットで既存セッションを失効します。
- プロジェクトへのアクセスはメンバーに限定されます。管理者も未参加プロジェクトにはアクセスできません。
- 画像はPNGに変換して保存し、最大8MB、読み込み時8192px四方までに制限します。アイコンは128px四方に調整します。
- MarkdownプレビューはDOMPurifyでサニタイズします。外部画像はCSPにより読み込みません。
- 認証APIには送信元IPあたりのリクエスト制限、メール送信にはアドレス単位の制限があります。公開時はリバースプロキシ側にもレート制限を設けてください。
- 自分自身の削除・管理者権限剥奪、プロジェクト唯一のメンバーの削除は禁止しています。
- バックアップはアプリを停止してからデータボリューム全体をコピーしてください。SQLiteのWALファイルも含めて保存します。`docker compose down -v` はデータも削除するため実行に注意してください。
- 招待・リセットURLには秘密のトークンが含まれます。アクセスログや共有先に残さないでください。

## 仕様の解釈

プロジェクトサイドバーの「リポジトリの数」は、データモデルにリポジトリが定義されていないため「開発の数」として表示しています。仕様の適用は開発に含まれる全仕様書が対象です。登録メールアドレスは招待先を使用します。
