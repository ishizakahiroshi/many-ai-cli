# many-ai-cli コーディング規約

> 最終更新: 2026-12-23(水) 09:42:56 — テスト方針の Web を、単体・見本・型の 3 本に書き直した（単体の命令が抜けていて、6 件の失敗が 5 日残った）
> 2026-12-20(日) 19:12:03 — Rust 版の build.rs 資産整合（web/src 新規 .ts 不可）・新規 HTTP ルート登録・API スキーマ照合の注意を追記
> 2026-10-19(月) 23:29:43 — 本線を Rust 版へ移したことを冒頭に注記（本文の Go 前提の記述は未改訂）
>
> **2026-10-19 から本線は Rust 版（develop）で、Go 版のソースは `go/` に凍結した。** 本書の Go 固有の記述（gofmt・go build・goreleaser・`internal/` のパス等）は凍結した Go 版の記録として読む。Rust 版のビルド・構文確認は `CLAUDE.md` の「AI 作業共通ルール」と `rust/README.md` を正とする。本書の Rust 版への書き換えは `docs/local/pending_rust-design-index-remap.md`。
> 2026-10-09(金) 19:36:22 — 全修正の普段のビルド元への反映を明文化
> 2026-09-27 05:23:16 — 調査用のログ・追跡・監視機能全般を purge で分離し、リリースへ混ぜない方針を明文化
> 2026-09-21(月) 21:31:33 — v0.3.x 設計書の退避先へリンクを付け替えた

`many-ai-cli` は単一 Go バイナリ（Hub 常駐 + ラッパー）+ 静的 TypeScript フロント（`web/dist/` を `go:embed`）。v0.3.x 設計書（非公開・履歴）: [../docs/local/archive/v0.3.x/v0.3.x-many-ai-cli-design.md](../docs/local/archive/v0.3.x/v0.3.x-many-ai-cli-design.md)

## 調査用機能の分離と purge

修正着手・完了報告時は [修正と利用者のビルド元を一つにする](development.md#修正と利用者のビルド元を一つにする) を適用する。別作業場の成果も普段の修正元へ反映して検査するまでを実装に含める。

調査のために仕込むログ収集・追跡・監視・計測機能は、種類や案件を問わずリリースへ混ぜない。実装時から、既存の `debug-purge` で一式を外し、必要なら `debug-restore` で戻せる構造にする。通常の製品機能として提供する運用ログとは区別する。

- 記録点は共有の `probe` を経由し、収集・タイマー・Worker・保存 API・専用 UI・付随テストは専用ファイルへ分離する。専用部分を消した後、共有の記録点は no-op になり、通信・保存・監視を起こさないこと。
- 調査用 Go は `maidebug`、Web は `web/src/debug/` と `MAI_DEBUG` で同梱を制限する。通常ビルドに入れて設定だけで OFF にする方式は使わない。
- `instrumentation.json` に専用 `files`、共有 `sharedFiles`、`channels`、`endpoints`、`artifactNeedles`、期限と理由を登録する。収集した内容を削除するだけでは機能の purge にならない。
- リリース前に全 active 項目を既存の `make debug-purge id=<id>` で1件ずつパージし、登録解除と台帳更新をまとめて行う。手作業でファイルを消す運用へ戻さない。単独の撤去コミットを残す既存ルールに従い、再調査時は `debug-restore` を使う。
- `node scripts/check-instrumentation.mjs --release` は未パージの項目が1件でもあれば失敗する。期限内・ビルドタグ付きでも例外にしない。通常の検査は調査中の active を許可し、成果物は既存 `check-artifact-clean.mjs` でも照合する。台帳の具体的なルールと機械検査を正本とする。

## 言語別コーディング規約

### Go

- **文字コード:** UTF-8（BOM なし）
- **インデント:** タブ（`gofmt` 準拠）
- **ファイル名:** スネークケース（例: `session.go`, `pty_unix.go`, `pty_windows.go`）
- **識別子:** Go 慣習（パブリック=パスカルケース、プライベート=キャメルケース）
- **OS固有コードは build tag で分離:**
  ```go
  //go:build unix
  // +build unix
  ```
  - ファイル名 suffix（`_unix.go` / `_windows.go` / `_darwin.go` / `_linux.go`）でも分離可
- **パス操作:** `filepath.Join` / `os.UserHomeDir()` / `os.UserConfigDir()` を使う。`/` ハードコード禁止
- **エラー:** `fmt.Errorf("...: %w", err)` で wrap。生 `err.Error()` を文字列結合で返さない
- **ログ:** `log/slog`（Go 1.21+ 標準）。構造化フィールドで出す（`slog.Info("session registered", "session_id", id, "provider", p)`）
- **同時実行:** Hub 内のセッション管理・承認キューは `sync.Mutex` または `chan` で保護。グローバル可変状態は避ける
- **PTY 出力バッファ:** ANSI エスケープを除去してから承認パターンマッチ（生ログは別途保存）

### Web TypeScript

- **構成:** `web/src/` が静的 HTML/CSS/TypeScript ソース。`bun run build` が esbuild でファイル単位に `web/dist/` へ出力し、Go は `web/dist/` を `go:embed` で取り込む。
- **パッケージマネージャ (C8):** **`web/` 以下は bun のみを使う。npm / pnpm / yarn は使わない。** 依存の追加・更新は必ず `bun add` / `bun install` 経由で行い、`bun.lock` を唯一の真実として扱う。`web/package-lock.json` は削除済みで、`web/.gitignore` が追跡を止めている（誤って `npm install` で作られて PR に入ると、`validate.yml` の CI job が warning を出す）。
- **モジュール:** app コードは native ESM。import パスは出力後に有効な `.js` 拡張子を維持する（例: `import './state.js'`）。
- **vendor:** xterm / marked / DOMPurify / highlight は `web/src/vendor/` の classic script を維持し、型は `web/src/types/vendor.d.ts` で補う。バージョンと upstream URL は `web/src/vendor/THIRD_PARTY_LICENSES.txt` に集約（CVE 手動照合用）。
- **型安全:** `tsconfig.json` は `strict: true` / `allowJs: false`。難所の動的 DOM・window 互換は明示 `any` と `TODO(ts)` で棚卸しし、無断で `// @ts-nocheck` に逃がさない。
- **WS メッセージ型:** `web/src/types/proto.ts` は `internal/proto/messages.go` の手書きミラー。Go 側 Message フィールドを追加・改名したら同時に追従する。

## ディレクトリ責務

| ディレクトリ | 役割 |
|---|---|
| `cmd/many-ai-cli/` | サブコマンドの振り分けのみ（一覧は `CLAUDE.md` の用語表）。ロジックは `internal/` |
| `internal/hub/` | HTTP サーバ・WebSocket・セッション管理・承認キュー |
| `internal/wrapper/` | PTY ラップ・出力監視・承認検出・Hub への送信 |
| `internal/shell/` | `shell-init` 出力（bash/zsh/PowerShell 用シェル関数） |
| `internal/proto/` | WebSocket メッセージの Go 構造体定義（`type:"register"` 等） |
| `internal/config/` | YAML 読み込み・デフォルト生成（`~/.many-ai-cli/config.yaml`） |
| `internal/log/` | 構造化ログ（JSONL）+ PTY 生ログの書き出し |
| `web/` | 静的 TypeScript フロント。`web/src/` がソース、`web/dist/` がビルド成果物（`go:embed` 対象） |

## 共通実装の使い方

新規実装前に既存共通化を確認すること。以下は主な置き場（全ファイルの索引は `.omitnix/index.json`）。

| リソース | 置き場所 | 用途 |
|---|---|---|
| WS メッセージ型 | `internal/proto/messages.go` | ラッパー ⇄ Hub ⇄ ブラウザ で共有 |
| 設定読み込み | `internal/config/config.go` | デフォルトマージ・YAML パース |
| PTY 抽象 | `internal/wrapper/pty_unix.go` / `pty_windows.go` | OS 差異吸収 |
| 承認の記録・同一性 | `internal/hub/approval_record.go` / `internal/hub/approval_identity.go` | 承認の表示と重複の抑止（`CLAUDE.md` の設計原則の索引） |
| ログ出力 | `internal/log/log.go` | JSONL + 生 PTY ログ |

## 設計上の制約（実装時に守る）

- **バインドは `127.0.0.1` 固定。`0.0.0.0` / 外部 IP へバインドしない**
- **トークンなしのリクエストは 401 で弾く**（`?token=` または `Authorization: Bearer` どちらか）
- **永続シェル設定（`.bashrc` / `.zshrc` / PowerShell プロファイル）を改変しない**。透過化は `MANY_AI_CLI_AUTO=1` + `eval "$(many-ai-cli shell-init)"` のオプトインのみ
- **CLI プロセスを孤児化しない**（ラッパー終了時は子 CLI にもシグナル伝播）
- **PTY の生バイト列を WS の JSON にそのまま入れない**（base64 エンコード）
- **`config.yaml` に手書きされうるセクションを足すときは、寛容な `UnmarshalYAML` を持たせる。** `yaml.v3` は 1 項目の型不一致で `Unmarshal` 全体を失敗させ、`config.LoadOrCreate` はそれを破損とみなして `config.yaml` を `.bak` へ退避し既定を再生成する。**token も作り直されるので Hub URL が変わる。** 解釈できない要素だけ捨てて残りを活かす（前例: `SessionOrderIDs`・`SubscriptionProfiles`）。あわせて、任意機能の設定不備は `Validate()`（＝起動を止める）ではなく `Warnings()` へ入れる

## 承認検出の実装方針

設計の決まりは `CLAUDE.md` の設計原則の索引（承認の同一性・承認の表示）と、そこから指す正本のファイルにある。

- PTY 出力は ANSI エスケープを除去してから照合する
- 照合パターンは `resources/approval-patterns/<provider>.md` に置き、Hub が取り込む（`internal/config/config.go` の `ApprovalPatternSources`。`resources/` は `main` へ push した時点で全利用者へ配信される）

## 日付・時刻表示

標準形式: `2026-05-06(水) 10:38:55`（曜日は日本語）

ログ・UI 表示は ISO 8601（`2026-05-06T10:38:55+09:00`）を内部保持し、UI 表示時のみ日本語形式に変換。`Date.toLocaleString()` はブラウザロケール依存のため使用禁止。

## セキュリティ規約

- **入力サニタイズ:** PTY からの出力は ANSI 除去後にパターンマッチ。コマンドパス文字列はバリデーション
- **トークン生成:** `crypto/rand` で 32 byte 以上の乱数を base64 化
- **CSRF:** WebSocket は同一オリジン制限 + トークン検証で保護
- **設定ファイル権限:** `~/.many-ai-cli/config.yaml` は本人読み書きのみ（Unix: `0600`）
- **ログ書き込み:** PII やシークレットを含む承認内容は `risk:high` のときマスクする方針（実装時に詳細決定）

## テスト方針

- **Go:** `go test ./...` で単体テスト。PTY 関連は OS 別 build tag で分岐したテストファイル（`_unix_test.go` / `_windows_test.go`）
- **Web:** 3 本ある。`web` ディレクトリで、単体が `bun test ./tests/`、見本（fixture）が `node scripts/run-fixtures.mjs --source`、型が `bun run check`。どれもビルドしない。**1 本の成功を、画面のテスト全部の成功と報告しない**（2026-12-18 に見本だけを回して、単体 6 件の失敗が 5 日残った）。Hub 起動 → モックラッパー → UI 操作の E2E は未整備のため、フロント大変更後は手動ブラウザ確認が必要。
  - **AI の確認では `bun run test` も `bun --cwd web test` も使わない。** package の `test` は先頭で `bun run build` を実行して `web/dist` を書き換える（ビルドはユーザーが行う決まり）。1 ファイルだけ走らせるには、`web` ディレクトリで `bun test ./tests/<name>.test.ts`、fixture なら `bun test ./src/app/<name>-fixtures.ts` を使う（2026-09-23 と 2026-09-24 に同じ取り違えが 2 回）
- **手動検証:** 4 ペイン（Claude × 2 / Codex × 2）並列起動 + Hub UI を別画面で常時表示して動作を確認する（画面の仕様は README とソースが正本）

### Rust 版の実装時の注意（build.rs・HTTP ルート・API 突き合わせ）

- **AI 作業中に `web/src/` 配下へ新規 `.ts` ファイルを作らない。** `rust/build.rs` の `asset_contract::validate_web_assets` は `web/src/` と `web/dist/` の 1 対 1 整合を検査する。AI は `bun run build` を実行しない決まりのため、`web/src/` に新規ファイルを増やすと直後の `cargo check` / `cargo test` が `missing generated Web asset` で止まる。新しい純粋関数やロジックは既存の `web/src/app/*.ts` へ追記し、新規テストは `web/src/` 外の `web/tests/*.test.ts` へ置く
- **新規 HTTP ルートを Rust へ足すときは 2 点を同時に更新する。** `rust/src/hub/router.rs` の `needs_owned_request`（owned handler の場合）と、`rust/src/hub/route_coverage.json`（エントリ追加と `http_registrations` / `http_source_bound` 件数）。片方でも抜けると `hub::tests::current_route_ledger_matches_router` が落ちる（既存プレフィックス配下のサブルートは件数増なし）
- **Web から既存 API を叩く前にハンドラ実コードと既存ラッパーを確認する。** たとえば `POST /api/path-exists` は `{ paths: [...] }` → `{ results: { path: bool } }` であり、エンドポイント名からの推測で `{ path }` を送ると素通りする。新規 `apiFetch` を書く前に `rust/src/hub/*_routes.rs` のスキーマと、同一ファイル内の既存ヘルパ（例: `checkPathsExist`）を照合して再利用する

### proto / wire 構造体にフィールドを足したら Go oracle fixture を 3 点更新する

`rust/src/proto/` の DTO（`CapabilitySummary` 等）は Go 版が出した正確なバイト列を fixture で固定している。フィールドを足すと次が赤くなる:

- `rust/tests/fixtures/foundation/provider/wire.json` — `expected` と `expected_json`（中身は compact JSON 文字列。summary 形オブジェクト全て）
- `rust/tests/fixtures/services/registry.json` — `list` の `capabilities` と `definitions` の `capabilities_summary`
- `rust/tests/provider_contracts.rs` 等の件数 assert（`capabilities_summary` のキー数）

エスケープは `to_go_json`（`rust/src/proto/provider.rs`。`<` `>` `&`・U+2028/U+2029 → `\uXXXX`）が正本。`JSON.stringify` は素通りするので、fixture を機械更新するスクリプトは同じ置換を掛けること。

### `go test ./...` の赤は、切り分けてから自分の変更を疑う

**このリポジトリの `internal/hub` は重い。** 全体実行では並列に走る他パッケージと CPU を奪い合い、hub だけで 148〜181 秒かかる。時間予算を持つテスト（`TestSubmitEnterSettleWaitsForOutputToStop` / `TestHandleAgentChatUsesBoundedBackwardCursorPages` 等）は**そこで落ちる**。個別パッケージで回すと通る。**実行するたびに落ちるテストが変わるのが目印。**

疑わしいときは **HEAD の worktree で同じコマンドを回して比較する**。変更の有無で結果が変わらなければ、原因は自分の変更ではない。

```powershell
git worktree add --detach <tmp> HEAD
Copy-Item -Recurse -Force web\dist <tmp>\web\dist   # 忘れると go:embed が解決できず [setup failed]
cd <tmp>; go test -count=1 -p 1 ./internal/hub/...
git worktree remove --force <tmp>
```

**`web/dist` のコピーを忘れない。** gitignore されているので clean な worktree には存在せず、`internal/hub` は `go:embed` で参照するため、テストではなくパッケージの setup が落ちる（`FAIL ... [setup failed]`）。

**Rust の `cargo test` は、古い `web/dist` の写しでは通らない。** `rust/build.rs` は、`web/dist/index.html` が無いと止まり、続けて `asset_contract::validate_web_assets` で、今の `web/src` から期待する成果物が `web/dist` に全部あるか・主なファイルが空でないか・`.src-hash` が 12 桁の 16 進か、を確かめる（ハッシュの値を今の `web/src` と突き合わせはしない）。そのため、別の作業ツリーの `web/dist` を写しても、`web/src` に足されたファイルの分が欠けていれば `generated Web asset validation failed` で止まる。新しい worktree で `cargo test` を回すには、その worktree の `web` で `bun install --frozen-lockfile` と `bun run build` を先に行う。画面のビルドはユーザーが行う決まりなので、AI はビルドしてよいかを先に聞く（2026-12-18、秘密のパスの判定を直したとき、写した `web/dist` で止まり、試験を回す前に聞き直した）。

2026-09-08、引き継ぎ看板の実装後に `go test ./...` が落ち、実行ごとに違うテストが落ちた。HEAD の worktree で同じコマンドを回したところ同じテストが落ちたため、変更起因ではないと確定できた。

### build tag で OS を分けたコードを足したら、staticcheck を GOOS 別に走らせる

**staticcheck の結果は GOOS で変わる。** build tag で分離したファイルは、解析対象になっている OS のものしかコンパイルされないため、**別 OS 側でだけ未使用（U1000）になるコードを手元で検出できない**。Windows で開発していると `!windows` 側が丸ごと見えない。

```
go install honnef.co/go/tools/cmd/staticcheck@v0.7.0
for os in linux darwin windows; do
  echo "== GOOS=$os"; GOOS=$os "$(go env GOPATH)/bin/staticcheck" ./...
done
```

**`GOOS=linux go run honnef.co/go/tools/cmd/staticcheck@v0.7.0 ./...` は動かない。** ツール自体まで cross-compile され、Windows 上で linux バイナリを実行しようとして落ちる。先に `go install` してから `GOOS` を付ける。

ビルドも同様に 3 OS で通す（`CGO_ENABLED=0` は goreleaser の全ターゲットの前提）:

```
for os in windows linux darwin; do GOOS=$os GOARCH=amd64 CGO_ENABLED=0 go build ./...; done
```

2026-08-15、`internal/tray/` を足したときに手元（Windows）では通ったが CI（ubuntu）で U1000 が 6 件出た。Windows からしか呼ばないヘルパーを全 OS 共通ファイルに置いていたため。

### `gofmt -l` はこのリポジトリでは使えない（working tree が CRLF）

`.gitattributes` が `* text=auto` なので、Windows の working tree では Go ファイルが CRLF になる。**`gofmt -l ./internal` は全ファイルを列挙する**ため、「全部整形が崩れている」という誤った結論に直結する（実際に 1 度誤認した）。

改行を正規化して `gofmt` の出力と比較する:

```powershell
$orig = ((Get-Content $f -Raw) -replace "`r`n","`n").TrimEnd("`n")
$fmt  = ((gofmt $f | Out-String) -replace "`r`n","`n").TrimEnd("`n")
if ($orig -ne $fmt) { "DIFF $f" }
```

**新規ファイルは最初から `gofmt -w` を掛ける**（LF で書かれ、git は `text=auto` で正規化するので問題ない）。既存ファイルへの追記だけ上の比較で確かめる。手で桁を合わせようとすると外す: gofmt の構造体・map リテラル整列にはグループ分割のヒューリスティックがあり、**空行を挟むとそこで整列グループが切れ、キー長が外れ値だと自動で別グループになる**。

### 子プロセスへ渡す env を足したら、受け取った側で実測する

`spawn` 経路の env は Hub → `wrap` → 実 CLI と 2 段継承される。組み立て側の単体テストだけだと「渡したつもり」で終わるので、**テストバイナリ自身を偽 CLI として起動し、子プロセスが実際に受け取った env を assert する**。

```go
cmd := exec.Command(os.Args[0], "-test.run=^TestXxxHelper$")
cmd.Env = append(env, "MY_FAKE_PROVIDER=1")
```

helper 側は専用 env で分岐し、値を print したら**テストフレームワークの出力より前に `os.Exit(0)`** する（忘れると PASS 行が混ざって親のパースが壊れる）。手本は `internal/hub/subscription_integration_test.go`（profile A/B の同時起動で env が混ざらないことを実プロセスで確認している）。

## many-ai-cli 固有の禁止事項

- 既存の `claude` / `codex` バイナリを PATH 上で乗っ取らない（`gemini` は wrap 対象外につき関与しない）
- グローバルな環境変数（システム環境）を書き換えない
- 外部ネットワーク通信は、ユーザー操作・公式ドキュメント取得・CLI 本来の通信など必要な用途に限定し、意図しない自動送信やテレメトリを追加しない
- 設定ファイル・ログ以外をユーザーホーム外に書き込まない
