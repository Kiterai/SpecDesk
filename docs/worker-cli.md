# ローカル常駐ワーカーCLI

Node.js 24以降で動く `specdesk-worker` です。追加ライブラリは不要です。SpecDeskのイベントAPIを定期取得し、実装の開始とレビュー回答を検出して、設定されたローカルコマンドを実行します。

## 起動

```sh
cp cli/specdesk-worker.example.json cli/specdesk-worker.json
# 設定のserver_url・cwd・コマンドを自分の環境に合わせて変更
export SPECDESK_BACKEND_KEY='発行されたAPIキー'
export SPECDESK_FRONTEND_KEY='別のAPIキー'
node cli/src/cli.mjs --config cli/specdesk-worker.json --check
node cli/src/cli.mjs --config cli/specdesk-worker.json
```

PowerShellでは `$env:SPECDESK_BACKEND_KEY='...'` のように設定します。必要なら `npm install -g ./cli` で `specdesk-worker` コマンドとしてインストールできます。停止はCtrl+Cです。LinuxのsystemdやWindowsのタスクスケジューラから上記のNodeコマンドを起動することもできます。対話操作を必要としないコマンドを設定してください。

- `--check`: 設定の検査のみ。APIアクセス・コマンド実行・状態変更はしません。
- `--once`: 各キーについて1回処理し、終了します。いずれかのキーで処理に失敗すると終了コード1です。
- `--reset`: 保存した処理位置を初期化して起動します。進行中の実装のコマンドが再実行され得るため、意図した場合だけ指定してください。
- `--help`: 引数の説明を表示します。

## 設定ファイル

JSON形式です。複数のキーを指定でき、それぞれのコマンド・作業ディレクトリ・シェルを独立して設定できます。[設定例](../cli/specdesk-worker.example.json)を参照してください。設定変更はCLIの再起動で反映されます。

```json
{
  "poll_interval_seconds": 5,
  "request_timeout_seconds": 30,
  "state_file": ".specdesk-worker-state.json",
  "workers": [
    {
      "name": "backend",
      "server_url": "https://specdesk.example.com",
      "api_key_env": "SPECDESK_BACKEND_KEY",
      "cwd": "../backend-project",
      "on_implementation": "my-implementation-tool",
      "on_review_comment": "my-review-tool",
      "command_timeout_seconds": 3600
    }
  ]
}
```

| 項目 | 意味 |
| --- | --- |
| `name` | ローカル設定内で一意な名前。英数字・`_`・`-` |
| `server_url` | SpecDeskの公開URL。末尾に`/api`は付けない。サブパスで公開した場合はそのパスを含める |
| `api_key_env` | キーを読み取る環境変数名。推奨 |
| `api_key` | キーそのもの。`api_key_env`と同時には指定できない |
| `cwd` | コマンドの作業ディレクトリ。設定ファイルの場所からの相対パス、または絶対パス。省略時は設定ファイルのディレクトリ |
| `on_implementation` | 新しく検出した進行中の実装に対する固定のシェルコマンド |
| `on_review_comment` | 新しく検出したレビュー回答に対する固定のシェルコマンド |
| `shell` | シェル実行ファイルと引数の配列。例: `["bash", "-lc"]`。省略時はUnixが`/bin/sh -c`、Windowsが`powershell.exe -NoProfile -NonInteractive -Command` |
| `poll_interval_seconds` | 取得間隔。ルート設定の既定は5秒。ワーカーごとに上書き可能 |
| `command_timeout_seconds` | コマンドの制限時間。既定3600秒。0.1秒〜7日 |
| `request_timeout_seconds` | APIの制限時間。ルート設定のみ。既定30秒 |
| `state_file` | 処理位置の保存先。ルート設定のみ。設定ファイルからの相対パス、または絶対パス |
| `allow_insecure_http` | HTTPS以外を明示的に許可する場合だけ`true`。localhost・ループバック宛てのHTTPには不要 |

各キーには少なくとも1つのコマンドが必要です。設定は最大32キーです。状態ファイルと作業ディレクトリには書き込み権限が必要です。秘密を含む設定ファイルをGitに登録しないでください。リポジトリ内の `cli/specdesk-worker.json` と既定の状態ファイルはGitの無視対象です。

## コマンドへの入力

サーバーからの本文をコマンド文字列に埋め込む機能はありません。CLIは**設定ファイルに書いた固定のコマンド**だけを実行します。イベントのJSONを標準入力に渡し、次の環境変数を設定します。

| 環境変数 | 値 |
| --- | --- |
| `SPECDESK_URL` | 設定したSpecDesk URL |
| `SPECDESK_API_KEY` | そのコマンドを実行するキー |
| `SPECDESK_WORKER_NAME` | 設定の`name` |
| `SPECDESK_EVENT_TYPE` | `implementation_started` または `review_comment_created` |
| `SPECDESK_EVENT_ID` | サーバーのイベント連番 |
| `SPECDESK_DEVELOPMENT_ID` | 対象の開発ID |
| `SPECDESK_IMPLEMENTATION_ID` | 対象の実装ID |
| `SPECDESK_REVIEW_ID` / `SPECDESK_COMMENT_ID` | レビュー／回答ID。実装開始時は空文字 |
| `SPECDESK_REVIEW_DECISION` | レビュー結果。承認は `approved`、差し戻しは `changes_requested`。実装開始時・結果不明時は空文字 |

レビューイベントは承認／差し戻しの判定 `decision` もJSONに含みます。本文や添付はイベントに含めません。必要に応じてコマンド側から `GET /api/reviews/{review_id}`、`GET /api/implementations/{implementation_id}`、`GET /api/implementations/{implementation_id}/diff` をそのキーで取得してください。実装対象は実装開始時に保存した仕様です。

コマンドはCLIと同じローカル権限で動き、APIキーや親プロセスの環境変数を利用できます。信頼できる設定・スクリプトだけを使い、入力JSON・APIから読んだ本文・IDを`eval`や文字列連結したシェルコマンドとして実行しないでください。子コマンドの標準出力・標準エラーはそのまま表示されるため、コマンド自身でもキーを出力しないでください。

## 実行順序・再起動

- 初回接続では、その時点で進行中の実装があれば実装用コマンドを実行します。過去のレビュー回答は実行せず、その時点を基準に新しい回答を監視します。
- 以後はDBに保存されたイベント連番で追跡します。同時刻に複数のイベントがあっても取りこぼしません。取得時点で既に完了した実装の開始イベントは実行しません。実装完了でレビューが閉じただけの場合も、回答イベントは発生しません。
- 同じキーのイベントは順番に処理します。実装用コマンドが実行中の場合、そのキーのレビュー用コマンドは待機します。異なる設定エントリは並列に動き、1キーの失効・失敗で他キーを止めません。
- コマンドが終了コード0で終わった後に処理位置を保存します。失敗・タイムアウトはそのイベントから再試行し、後続イベントは追い越しません。再試行の待機は最大60秒まで増加します。ハンドラ未指定の種類はスキップして記録します。
- 保存先は全キーで共有できますが、同じ状態ファイルを使ったCLIの同時起動はロックにより拒否します。通常終了ではロックを解除します。強制終了・電源断で`.lock`が残った場合は、記録されたホストとPIDのプロセスが停止していることを確認してから、そのロックだけを削除してください。
- 保存済み状態がある再起動では、成功済みのイベントを原則再実行しません。ただし**コマンドの副作用完了と処理位置保存の間のクラッシュでは重複実行があり得ます**。厳密な1回だけの実行ではありません。コマンド側でも実装ID・コメントIDなどを使って冪等に処理してください。
- `name`・URL・キーを変えると別の監視設定として扱われます。キーの入れ替えや`--reset`でも初回接続の挙動になります。サーバーDBを古いバックアップへ戻してカーソルが先行した場合は自動リセットせず停止位置の確認を求めます。

## APIキーの権限

監視・読み取り・暫定仕様書の編集には `review`・`complete` は不要です。コマンドがレビューを要求する場合だけ `review`、実装を完了にする場合だけ `complete` を付与してください。開発画面から後で変更でき、HTTP APIとMCPの両方に反映されます。未選択でも登録先の開発の仕様・実装・レビュー・イベントは読めます。通常仕様書の編集や別の開発への権限は付与されません。暫定仕様書の操作は [開発ドキュメント](development.md#暫定仕様書) を参照してください。

## 検証

```sh
cd cli
npm test
# 専用DBのSpecDeskテストサーバーに対してのみ実行
npm run test:smoke
```

単体テストはNode.jsの標準テスト機能で、設定・排他保存・カーソル・再試行・常駐ループ・シェル入力・停止を検証します。結合テストは専用サーバーにプロジェクト等を作り、複数キーの実行・再起動・新しい回答・権限変更を確認します。本番DBに対して実行しないでください。
