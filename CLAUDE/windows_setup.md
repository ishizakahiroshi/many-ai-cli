# many-ai-cli Windows 開発環境

> 最終更新: 2026-12-20(日) 19:12:20 — 稼働中 exe ロック回避の CARGO_TARGET_DIR 手順を CLAUDE/development.md と統一（CARGO_INCREMENTAL=0・D: 回避・完了後削除）
> 2026-10-19(月) 23:29:43 — 本線を Rust 版へ移したことを冒頭に注記（本文の Go 前提の記述は未改訂）
>
> **2026-10-19 から本線は Rust 版（develop）で、Go 版のソースは `go/` に凍結した。** 本書の Go 固有の記述（gofmt・go build・goreleaser・`internal/` のパス等）は凍結した Go 版の記録として読む。Rust 版のビルド・構文確認は `CLAUDE.md` の「AI 作業共通ルール」と `rust/README.md` を正とする。本書の Rust 版への書き換えは `docs/local/pending_rust-design-index-remap.md`。
> 2026-09-30(水) 10:00:04 — Go の版と改行コードの記述を実物に合わせ、設計書を正本とする行を直した
> 2026-07-05(日) 10:50:11 — 旧パス cli-popup・Vue 拡張・Vite/旧環境変数の陳腐化記述を修正

開発端末は Windows 11。`many-ai-cli` 自体はクロスプラットフォーム（Win/Mac/Linux）だが、本ドキュメントは作者の環境固有の手順をまとめる。

## 開発ツール

| ツール | 用途 | 備考 |
|---|---|---|
| Go 1.26.8+（`go.mod` が正本） | 本体ビルド | `winget install GoLang.Go` または公式インストーラ |
| Node.js 22+ | フロント (`web/`) ビルドスクリプト実行 | `winget install OpenJS.NodeJS.LTS` |
| Bun 1.3+ | フロント (`web/`) 依存取得・スクリプト起動 | `winget install Oven-sh.Bun` |
| Git | バージョン管理 | Git Bash (MSYS2) 同梱 |
| VS Code | エディタ | Go・ESLint 拡張 |
| PowerShell 7+ (`pwsh`) | スクリプト・タイムスタンプ取得 | 本リポジトリのコマンドはすべて `pwsh` 想定 |
| Git Bash (MSYS2) | bash 互換シェル | `deployment.md` のクロスコンパイルコマンド実行用 |

## ローカル開発フロー

### 初回セットアップ

```bash
# Git Bash で（リポジトリルートにて）
go mod download
cd web
bun install             # npm / pnpm は使わない（bun.lock が正）
```

### 反復開発（実装着手後）

```bash
# 1. フロントを変更したらビルド
cd web && bun run build && cd ..

# 2. Go 側を変更したら go build / go test
go build ./...
go test ./...

# 3. 起動確認
./many-ai-cli.exe serve

# 4. 別ターミナルでラッパー起動
./many-ai-cli.exe wrap claude
```

### ホットリロード（フロント開発時）

未整備（Vite は不採用・esbuild のみ）。フロント変更時は `cd web && bun run build` で都度ビルドする（`deployment.md` 参照）。

## PowerShell でのタイムスタンプ取得

`docs/` 配下や `CLAUDE/*.md` の `> 最終更新: ...` 行を更新するときに使用：

```powershell
$d = Get-Date; "{0}({1}) {2}" -f $d.ToString("yyyy-MM-dd"), "日月火水木金土"[$d.DayOfWeek.value__], $d.ToString("HH:mm:ss")
```

出力例: `2026-05-06(水) 10:38:55`

## Windows 固有の注意点

### パス区切り

- Go コードでは `filepath.Join` を必ず使う（`/` ハードコード禁止）
- ドキュメント・README では `/` で書いて構わない（人間が読むため）
- `os.UserHomeDir()` は Windows で `C:\Users\<name>` を返す。`~/.many-ai-cli/` 表記は Windows でも `C:\Users\<name>\.many-ai-cli\` の意味で扱う <!-- doxguard: allow C:\Users\ -->

### 改行コード

- `.gitattributes` は `* text=auto` で、Windows の working tree では CRLF になる（`gofmt` との比べ方は `coding.md` の「`gofmt -l` はこのリポジトリでは使えない」）
- 改行を固定しているのは `.gitattributes` に個別に書いたものだけ（`*.sh`・`.githooks/*` は `eol=lf`、`*.ps1` は `eol=crlf` など）

### 稼働中の exe ロック（`cargo test` が失敗するとき）

`many-ai-cli` を実機で動かしたまま `cargo test` すると、`target\debug\many-ai-cli.exe` がロックされて `failed to remove file`（os error 5）で止まる。`--lib` は bin を作らず回避できるが、`--test <名>` や `--all-targets` は `CARGO_BIN_EXE_*` 用に全 bin をビルドするため同じく止まる。

回避手順は [`CLAUDE/development.md`（検証のために別の置き場でビルドするとき）](development.md#検証のために別の置き場でビルドするとき) と統一する:

- `$env:CARGO_INCREMENTAL = '0'` を付ける（途中データを作らず容量を約半分に抑える）
- `CARGO_TARGET_DIR` は `F:\build\cargo-target\<作業名>`（無い環境では `%TEMP%\many-ai-cli-target` など `D:` 以外の書き込み可能な一時フォルダ）へ向ける
- テストが終わったら、その一時ターゲットフォルダごと消す

### Windows Defender / SmartScreen

- 自前ビルドの `many-ai-cli.exe` は署名なしのため初回起動時に警告が出る可能性
- `127.0.0.1` バインドのため Defender Firewall の警告は出ない見込み（出たら `localhost のみ` で許可）
- 配布導線の原則（npm / winget / Scoop / GitHub Releases zip）は `deployment.md` の「Windows 配布導線の原則」を参照。Authenticode 署名は未導入

### ConPTY（Windows 10 1809+）

- Windows での PTY は ConPTY 経由（Win10 1809+ 必須）
- 古い Windows 7/8 はサポート対象外（README に明記する）

## VS Code 推奨設定

`.vscode/settings.json`（実装時に整備）：

```jsonc
{
  "go.formatTool": "gofmt",
  "go.lintTool": "golangci-lint",
  "[go]": { "editor.defaultFormatter": "golang.go" },
  "files.eol": "\n"
}
```

## 4 ペイン手動テスト手順

Hub UI の動作確認用：

1. Windows Terminal で 4 ペイン分割
2. 各ペインで `cd D:\dev\project-X` してから `many-ai-cli.exe wrap <provider>` を起動（または `MANY_AI_CLI_AUTO=1` + `eval "$(many-ai-cli.exe shell-init)"` 経由） <!-- doxguard: allow D:\dev\ -->
3. 別ウィンドウでブラウザを開き `http://127.0.0.1:47777/?token=<起動時に表示>` を表示
4. ブラウザを画面下部または右側に常時固定し、4 ペインが上に並ぶレイアウトで動作確認
