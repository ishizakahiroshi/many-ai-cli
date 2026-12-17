# many-ai-cli リリース手順

## Rust 本線のリリース手順（現行）

本線は Rust 版です。現在の配布経路は [Release workflow](../.github/workflows/release.yml)、
[native 検証・ビルド](../scripts/rust-candidate-ci.py)、[四対象の梱包](../scripts/package-rust-candidates.py)、
[配布制御 helper](../scripts/rust-release-workflow.py)を正本とします。
GoReleaser と `GOOS` による旧アプリのビルドは現在の手順ではありません。
凍結した `go/` は互換性の固定資料であり、旧アプリのビルド・テストを再開しません。
以下は実装された配布契約の説明で、正式公開済み・実機受入済みの宣言ではありません。

### 候補検証・正式配布・チャネル再実行の区別

| 経路 | 入力と結果 | この結果だけでは証明しないこと |
|---|---|---|
| 手動の `rust-migration.yml` | 同じ source / run / attempt の Windows x64、Linux x64、macOS Intel、macOS Apple Silicon を検査し、両バイナリと receipt を候補梱包へ集約 | 正式 tag の stamp・Windows product resource、署名、公開、導入・更新・復帰、実機・音声・利用者受入 |
| `release.yml` の `full` | strict tag の同一 commit から四 native target を検証・ビルドし、ZIP → 安定版 Linux package → SBOM / checksum → 署名 → canonical GitHub Release の順に渡す | receipt の作成や job の成功だけによる実機・実データ受入、全 optional channel の完了 |
| `npm` / `homebrew` / `winget` の再実行 | 公開済みの四 canonical ZIP と署名済み checksum を検証し、指定チャネルだけを準備・公開する | native 再ビルドや canonical asset の差し替え、旧 Go リリースを Rust 配布として再公開すること |

候補の receipt は `release_ready: false` を保持します。候補の bytes 検収と正式配布完了を
同じ状態にしません。全手順と資材の境界は [Rust 梱包手順](../rust/packaging/README.md#formal-rust-release-orchestration)
にも記載しています。公式 Docker image・container build・自動更新は v0.10.0 の対象外です。
既知の container build 失敗は未修正で、Linux native / SSH 運用は対象に残ります。

### 正式ビルド前の gate

1. tag は `vMAJOR.MINOR.PATCH[-prerelease]`。`+build`、core と数値 prerelease の先頭ゼロ、空 segment は拒否します。full 実行では tag ref、event SHA、checkout HEAD、tag commit が一致する必要があります。
2. `node scripts/check-instrumentation.mjs --release` が登録された一時観測の残存を拒否します。debug でしか記録しない観測でも、台帳の撤去条件は別途満たします。検査を通すために調査完了や原因修正を捏造しません。
3. 公開済み tag の full 再ビルドは拒否します。チャネルの失敗は下の選択再実行で扱い、公開済み ZIP・checksum・tag を置き換える復旧はしません。
4. `CHANGELOG.md` に tag の版と一致する `## [<version>]` 節がちょうど一つあり、見出し・コメント以外の本文が必要です。stable の tag では、見出しが `## [<version>] - YYYY-MM-DD` の形で日付を持つことも、native build の前に確かめます（winget の ReleaseDate に使うため）。Unreleased や私的ドラフトだけでは通りません。版の節と実際の公開日はレビュー後に確定します。
5. 同一 source SHA の最新 `Validate` / `doxguard` / `secret-scan` が成功している必要があります。未出現・実行中は最大 10 分待ち、completed failure と API 失敗は拒否します。古い green は代用しません。plan job は 15 分、各 API request は 60 秒で区切ります。数えるのは、このリポジトリへの push（`main`・`develop`・`release/*`・`hotfix/*` の branch か、その tag）で動いた run だけです。誰でも tag の commit を head にした PR を開けるので、PR の run は止める理由にも、失敗した push の run の代わりにもなりません（監査 U42）。tag の push の run とは別に、branch の push の run も成功している必要があります。PR で確かめた commit も、main へ取り込んで main の push の run が green になってから tag を打ちます。

これは tag 作成・push・workflow dispatch の実行許可を与えるチェックリストではありません。
各操作はその版のレビューと公開承認の範囲で行います。

### native から canonical 公開まで

native runner の固定ツールは Rust 1.100.1、Go 1.26.8、Bun 1.4.5、Python 3.12 です。
Go は互換データ・合成 fixture のためのツールで、Go 製品のビルドを行いません。
Web 資材を先に生成し、packaging checks、Web check、Rust fmt / Clippy / all-target tests / doc tests
を実行した後、各 target で本体とランチャーの 2 本を一度ずつ release build します。
native helper の正式 mode は `--target <triple> --release-tag <tag>`、梱包 helper は
`--inputs <directory> --output <directory> --release-tag <tag>` です。これら自体は公開を行いません。

正式 mode は compile 前に tag commit を HEAD と照合し、tag 由来の版・commit・日時を
注入します。Windows では既存 SDK の `rc.exe` で version / icon resource を用意し、
生成した両 PE の version と group icon → icon resource の readback を検査します。
通常 candidate mode の成功を、これら正式 Windows 資材の受入と読み替えません。

梱包は同じ source / run / attempt の四 artifact だけを要求します。
一つでも native が失敗した後は四 native job を同じ新 attempt で再実行します。
前 attempt の成功三件と再試行一件を混ぜた集約は拒否されます。
runner の checkout は source bytes を LF に統一し、lockfile、launcher UI、生成 Web 資材の
identity 不一致も拒否します。ZIP に両バイナリ、license / notices、build receipt、
Cargo build-input 証拠を同梱し、後続チャネルへ同じ bytes を渡します。

安定版の deb / rpm は canonical Linux ZIP の内容からパッケージだけを作り、
再展開して本体・ランチャー・notices・証拠の bytes を比較します。
四 ZIP と deb / rpm ごとに Syft の SPDX を作り、checksum inventory に結び付けます。
Syft は署名する bytes を持つ job では動かしません（監査 U41）。package job は payload の digest を
job output に記録して payload を渡し、`sbom` job が SHA-256 を固定した Syft の release tarball を
照合してから SPDX を作り、`assemble` job が payload を記録と照合し、SPDX の root が payload に
結び付くものだけを組にして checksum を作ります。`sign` job も署名の前に payload の行を同じ記録と照合します。
Syft の版を上げるときは、`release.yml` の `SYFT_VERSION` と `SYFT_SHA256`（上流 release asset の SHA-256）を一緒に変えます。
Cargo build-input SPDX と配布資材の SPDX は別の証拠です。いずれも完全な runtime 分類や
ライセンス確認完了を自動的に証明するものではありません。

権限の境界は次のとおりです。

- native / package / sbom / assemble は npm token、別リポジトリの PAT、署名用 OIDC 権限を持ちません。checkout credential は保存しません。package の GitHub token は artifact metadata の読み取り用です。
- `sign` job だけが checksum 署名用の `id-token: write` を持ち、cosign keyless で `SHA256SUMS.txt` に署名し、tag ref に結び付く workflow identity を検証します。
- `publish` job は署名と全 asset を再検証してから、公開 step だけに GitHub token を渡し、human notes と canonical asset を GitHub Release へ公開します。ここで native build は行いません。
- canonical 公開の後で四 ZIP と署名済み checksum を再取得・検証して npm / pointer へ渡します。optional channel が skipped / failed なら、その状態を残し、canonical 公開の完了と区別します。

Windows Authenticode と macOS Developer ID / notarization は未有効です。
checksum の cosign 署名、package manager、`unblock-windows.cmd` は OS の code signing や
組織の許可リストの代わりになりません。秘密値は手順書・リポジトリ・ログへ書きません。

### npm と stable pointer

通常公開と npm-only 再実行はともに `stage-npm-from-release.mjs` を使います。
四 ZIP の checksum、正式 Rust receipt、source / tag / target、両 binary と build-input 証拠の
hash を全件確認してから staging します。npm は main binary だけを platform package へ置き、
別 launcher は含めません。root shim、package metadata、README、staging と公開の script は
release tag commit のものを使います。再実行も tag から起動するので（下の「部分失敗時の
workflow_dispatch」）、tag の後に直した script は次の tag で出します。

`sync-npm-version.mjs <tag>` が root / 四 platform package と exact optionalDependencies を揃えます。
`publish-npm.sh <tag>` は platform を先に、root を最後に、`--access public --provenance` 付きで
**段階公開**（`npm stage publish`）します。CI は npm の staging に置くだけで、作者が npmjs.com の
Staged Packages（https://www.npmjs.com/settings/<user>/staged-packages。アカウント設定の中）で 2 段階認証つきの承認を押したときに公開されます。承認の順番も platform 4 つが先、root が最後
（ログに順番と各 tarball の integrity が出る）。承認の後に `channel: npm` でもう一度動かすと、公開された中身が
手元で作った tarball と同じかだけを確かめます（同じなら公開はしない）。既存の同一 npm version は payload の
一致を確認し、不一致を上書きしません。prerelease は `next`、stable は `latest` です。npm へは Trusted
Publishing で置き、保存した npm の鍵は使いません（下の「npm の公開元の登録」）。段階公開に npm 11.15.0 以上が
要るため、`npm` の job だけ Node 24 を使います。

Homebrew / winget は canonical ZIP から manifest を作る stable 専用 pointer です。
`PUBLISH_GITHUB_TOKEN` は最終 pointer 公開 step だけで使い、未設定なら skipped とします。
prerelease は四 ZIP と npm `next` のみで、deb / rpm と stable pointer は明示的に skip します。
Docker の build / push / auto-update はこの流れに含みません。

`PUBLISH_GITHUB_TOKEN` は repository secret ではなく、environment `release`
（必須の承認者は作者本人）の secret に置きます。npm の鍵は持ちません。`npm` と `pointers` の job はこの environment を
使うので、job が始まる前に GitHub の画面で承認が要ります。2 つの job は `canonical` の後に
同時に待つので、承認は 1 回で両方が進みます。`v` で始まる tag の作成は ruleset で作者本人に
限ります（bot や AI 連携アプリが tag を作って公開を始められないようにするため。監査 U36）。
environment `release` に入れるのは `v*` の tag から起動した run だけです（Settings → Environments →
release の Deployment branches and tags。2026-11-12 設定）。branch から起動した run は、承認の画面まで
進めません。`PUBLISH_GITHUB_TOKEN` の scope（`repo` / `workflow`）は、`pointers` の job が token を使う
直前に確かめます（`repo` が無ければその channel の job が失敗、`workflow` が無ければ warning）。

既存の npm 注意点は現在も有効です。`npm publish` にディレクトリを渡す場合は `./npm/...`
のように相対 path を明示し、GitHub shorthand と誤解釈させません。package manager を使っても
OS の実行許可は別問題です。更新後は新しい版から `many-ai-cli setup` を再実行して shortcut を
更新し、実行中 Hub の再起動は利用中の AI 作業に合わせます。
`smoke-npm.mjs` は現在 OS で実バイナリを実行する検査なので、静的梱包検査の成功と混同しません。
未配置・空バイナリ・非対応 host は合格にしません。

### 部分失敗時の workflow_dispatch

| input | 選択される経路 |
|---|---|
| `tag` | 既存の厳格な Rust release tag。必須 |
| `channel: legacy`（既定）と `npm_only: true`（既定） | 公開済み canonical asset から npm だけ |
| `channel: legacy` と `npm_only: false` | full。選択する workflow ref も要求 tag であることが必須 |
| `channel: full` | 明示 full。選択 ref / event SHA / HEAD / tag commit の一致が必須 |
| `channel: npm` / `homebrew` / `winget` | 指定チャネルだけ。`npm_only` よりこちらの明示選択を優先 |

**手動の実行は、どの channel でも対象の tag から起動します**（Actions の「Run workflow」で
「Use workflow from」を Tags の対象の tag にする。`gh workflow run release.yml --ref <tag> -f tag=<tag> …`）。
branch から起動した run は最初の step で止まります。起動した ref の script が公開用の token と npm の
OIDC を受け取るので、tag の commit の script だけを使うためです（監査 N39）。

選択チャネルの再実行では native build をせず、公開済み tag-bound cosign 署名と四 canonical
ZIP の hash / source を検証します。古い Go ZIP や候補 receipt は正式 Rust npm の入力にしません。
署名・asset 検証の失敗を無視した手作業 publish や asset 差し替えで復旧しません。
再実行の成功だけで実機、導入・更新・復帰、音声、実データの受入を完了にしません。

## 旧 Go 配布の履歴（以下は現行手順ではない）

<details>
<summary>旧版の GoReleaser 手順・失敗記録を開く（参照専用）</summary>

以下は既存 anchor と失敗時の背景を残す履歴です。「現在」「修正済み」という語も当時の状態を
表します。Go build / test、WSL、タグ再利用、旧 GoReleaser publish のコマンドを Rust 本線の
作業指示として実行しないでください。現行契約は上の「Rust 本線のリリース手順」です。

> 最終更新: 2026-10-22(木) 17:11:55 — npm検収を4環境の非空バイナリ必須・専有temp方式へ追従。正式Rust配布への切替は公開準備計画で管理

この手順は GitHub Actions の `Release` workflow と GoReleaser で GitHub Releases を作成するための恒久運用メモ。
**特定バージョンの実行チェックリスト**は別途用意する（v0.3.0 は `docs/local/manual_release-v0-3-0_2026-06-13.md`）。本書は版に依らない方式・設計・注意点を扱う。

v0.1.0 は試験リリース扱いとし、初回正式リリースは v0.1.1 とする。プロジェクト名は v0.3.0 で `any-ai-cli` から `many-ai-cli` へリネーム済み（バイナリ・config・env・npm package 名すべて）。

## 落とし穴と再発防止（v0.3.0 公開で実際に踏んだ問題）

> v0.3.0 公開は下記の連鎖でタグ後に問題が次々露見し、3 時間級になった。**次回はこの節を最初に読み、タグ前に潰す**。各項目の「✅修正済み」は workflow/設定に反映済み、「⚠️未解決」は次回までの宿題。

### 最重要: タグ前に「全 OS の CI green」を作る

- `Release` workflow は **test を呼ばない**。**タグ push = 即ビルド・公開**。タグの中身が CI 未検証だと、ビルド/テスト/lint の失敗が**タグ後に**露見し、撤回し直しのループになる。
- `Validate` は **`push: main` と `pull_request` でしか走らない**。**develop への push では multi-OS Validate が走らない**。develop でローカル（Windows のみ）検証してタグや main 直マージをすると、**linux/macOS 固有の失敗が後から出る**。v0.3.0 で実際に出たもの:
  - `gosec` の G703（unix の `pty_unix.go` 等。Windows ローカルでは別ファイルなので未検出）
  - `staticcheck` の ST1018（`output_encoding_other_test.go` の不可視文字 U+00AD）
  - `go test` の OS 依存失敗（`open_browser_test.go` の WSL 判定、`whisper_manage_test.go` の platform 分岐）
  - `go mod tidy` 差分 → 連鎖で `THIRD_PARTY_NOTICES.md` も古くなる
- 対策（いずれか必須）:
  - リリース commit を **PR で main へ出し、`Validate`（ubuntu/windows/macOS）green を確認**してからタグ。これが本筋。（現行の Rust 版の gate が証拠にするのは main などへの push の run だけで、PR の run は数えない。冒頭の「正式ビルド前の gate」5 を参照）
  - 最低でもローカルで `GOOS=linux go build/vet ./...`（unix build tag のファイルをコンパイル）。可能なら WSL/Linux で `go test ./...` ＋ `staticcheck` ＋ `gosec` を**全 OS 分**。Windows ローカルだけでは unix 側が一切検証されない。
  - `go run github.com/rhysd/actionlint/cmd/actionlint@latest .github/workflows/*.yml` ＋ `goreleaser check` ＋ `goreleaser release --snapshot --clean`（before hook 込みでビルド段階まで）をタグ前に通す。

### goreleaser / workflow の地雷

- **frontend embed（go build 失敗）**: `web/web.go` の `//go:embed all:dist` は go build 前に `web/dist` が要る。`.goreleaser.yaml` の before hook で必ず frontend を build すること。⚠️ `bun --cwd web run build` は **goreleaser hook 内で no-op になり**（web/dist 空のまま build → `pattern all:dist: no matching files found`）使わない。✅ `sh -c 'cd web && bun install --frozen-lockfile && bun run build'` に修正済み（`before.hooks` は**文字列のみ**・`{cmd, dir}` の map 形式は v2.16 で不可。Release は ubuntu 実行なので `sh -c` 可）。
- **release.yml の startup_failure**: step の `if: ${{ secrets.X != '' }}` は**不可**（`secrets` は if コンテキストで使えず "Unrecognized named-value: 'secrets'" で workflow 全体が起動失敗）。✅ job 級 `env:` に昇格し `if: ${{ env.X != '' }}` に修正済み。`actionlint` で**タグ前に**検出できる。
- **リリースノートが読めない**: goreleaser の自動 changelog はコミットメッセージ（Git タブの自動生成「web を更新」「internalの変更を反映」等）の羅列になり、リリースノートとして無価値。✅ `changelog.disable: true` ＋ CHANGELOG.md の該当版節を抽出して `--release-notes` で渡す方針に変更済み。✅ また、`release.yml` に `Ensure release notes (gh release edit --notes-file)` ステップを追加したため、Release body が空にならず自動で CHANGELOG 抜粋が確実に反映される（解決済み）。
- 関連: goreleaser の `before.hooks` を変えたら `goreleaser release --snapshot --clean` で**実際に before hook が走るか**を確認する（snapshot は Windows だと `sh` 不在で hook が落ちることがあるので、最終的には CI か WSL で確認）。

### npm 配布の地雷

- **publish パスの誤解釈**: `npm publish "npm/<pkg>"` は npm が **GitHub shorthand（`owner/repo`）と誤解釈**し Git リモートの取得を試みて `Permission denied` で失敗する。✅ 必ず **`npm publish "./npm/<pkg>"`**（先頭 `./`）。
- **token は publish 権限必須**: read-only token だと publish が **`E429 "Could not publish, as user undefined: rate limited exceeded"`** で失敗する（権限不足を**紛らわしいレート制限文言**で返す。`npm whoami` は通っても publish 権限が無いと publish 不可）。granular token は **Permissions = Read and write / Packages = All packages**、または Classic の **Automation** token。CI は Trusted Publishing で公開し、鍵を使わない。手元から出すときの granular token は最長 90 日で失効し、Classic token は 2025-12-09 に npm 側で全廃された。
- **本物の E429（レート制限）**: 短時間に publish を連打すると npm がロックする。**連続試行は窓リセットで逆効果**。15〜20 分空けて 1 回ずつ。✅ 現在は `scripts/publish-npm.sh` に **指数バックオフ付きリトライ（E429 backoff）および idempotent skip** が実装済み。
- **Windows から platform package を publish しない**: Windows の `npm pack` は **unix 実行ビットを付けられない**（tarball 内が `-rw-r--r--` = 0644）。root shim が `spawnSync(binary)` で直接 exec するため、これだと **linux/macOS パッケージが起動失敗（EACCES）**する。**正道は CI(Linux) で publish**。手動復旧する場合は **WSL(ext4) で `chmod 0755` してから `npm pack`/`publish`**（/mnt/c 上だと chmod が効かないことがあるのでネイティブ fs で）。展開だけ Windows・pack/publish は WSL、という分担。

### その他

- **リポジトリ名の一致**: `.goreleaser.yaml` / docs / cosign の certificate-identity / winget / Homebrew が `ishizakahiroshi/many-ai-cli` を前提にする。**GitHub repo 名（rename 済みか）と一致しているか**をタグ前に `gh repo view` で確認（v0.3.0 直前まで repo 名が `any-ai-cli` のままで全 gh 系が 404 だった）。
- **タグは immutable**: 失敗してもタグ使い回しは「公開実績（asset download）ゼロ」のときだけ。download があれば次パッチへ。撤回は `gh release delete <tag> --cleanup-tag --yes`。winget を出し直すなら fork の該当 branch を消す（= PR が自動 close）→ 再 run で goreleaser が作り直す。

### v0.6.0 公開で踏んだもの（PAT のスコープ不足でリリース全滅）

- **`PUBLISH_GITHUB_TOKEN` に `workflow` スコープが無いまま 2 ヶ月運用していた**。`Sync winget-pkgs fork` が失敗し、goreleaser 以降が全 skip。GitHub Release も npm も一切公開されなかった。
- **なぜ 6 回も気づけなかったか**: `gh repo sync` が `workflow` スコープを要求するのは、**取り込む差分に `.github/workflows/**` の変更が含まれるときだけ**。`microsoft/winget-pkgs` は 2026-04-13 から 2026-08-03 まで該当ファイルを触らなかったため、その間の 6 回のリリースは素通りした。**「前回動いた」は正しさの証明にならない。**
- **対処は 2 つで、片方だけでは足りない**。
  1. PAT に `workflow` を足す（同期が失敗しないようにする）
  2. 同期の失敗でリリース全体を止めない（1 チャネルの都合を正本の発行から切り離す）
  当初この 2 つを「どちらか選ぶもの」として扱ってしまったが、直している問題が違う。**両方要る。**
- **再発防止**: Validate に `release-token-scopes` ジョブを追加し、PAT のスコープ（`repo` / `workflow`）を毎回検査する。**`release.yml` ではなく `validate.yml` に置く**のは、release 側で hard fail にすると「1 チャネルの都合でリリースが止まる」構造へ逆戻りするため。Validate は develop/main への push ごとに走るので、タグを打つずっと前に不足が分かる。
  - **2026-11-13 に置き場を変えた**: token を environment `release` の secret へ移した後、environment を宣言しない Validate の job からは token が空に見え、検査が毎回 skip されて成功していた（監査 N40）。検査は `release.yml` の `pointers` の job（environment の中、token を使う直前）へ移し、Validate の job は消した。Rust 版の release では GitHub Release と npm が `pointers` より前の別の job なので、ここで失敗しても公開済みの成果物は止まらない。代わりに、不足が分かるのは tag を打った後（承認の後）になる。token を作り直したときは、scope に `repo` と `workflow` があることを手で確かめる。
- fine-grained PAT はスコープを introspection できない（`X-OAuth-Scopes` を返さない）ので、その場合は warning 止まりにしてある。

### v0.6.0 公開で踏んだもの（調査用コードの残存・実行時配信リソースの検査漏れ）

- **調査用に仕込んだ観測コードが 3 回続けて出荷直前まで残った**。v0.5.1 の `/api/debug/batch-log`（v0.5.2 で撤去）、v0.5.x の入力トレース（リリース前監査 A-01 で指摘・v0.6.0 で撤去）、v0.6.0 の `/api/debug/ui-log` と `ui_input_trace`。「原因が確定したら消す」とコメントに書くだけでは消えない。`instrumentation.json` へ登録し `node scripts/check-instrumentation.mjs` で検査する（Validate の `instrumentation` ジョブ）。**とくに専用ファイルを持たない観測コードは危険**で、`ui_input_trace` は共有ファイル 3 つに分散していたため A-01 の撤去作業から取り残された。
- **入力由来のバイトを保存するものは `log.session_enabled` に従わせる**。マスクを掛けていても PTY 生バイトはマスク漏れが残り得る。撤去できない診断は opt-in 化して残す（`approval_corrupt_dump` がこの形）。
- **`resources/*` の内容更新にリリースは不要**。`main` の raw URL から実行時 fetch されるので、`main` へ push した時点で全ユーザーへ反映される。逆に `develop` に置いても届かない。**モデル一覧が 1 世代古いまま放置されていたのは、鮮度を見る仕組みが `slash-commands` にしか無かったため**。
- **スラッシュコマンド定義の形式違反は「壊れた」と分からない**。`slash_cmd_fetch.go` の `tableRowRe` はバッククオートを跨げないので、エイリアスを 1 行へまとめるとその行は 1 件もマッチせず、コマンドがピッカーから黙って消える（cursor-agent で 6 コマンドが該当）。`node scripts/check-slash-commands.mjs` が Go 側と同じ正規表現で「実際に何件拾えるか」を検査する。
- **公式 docs を実機の網羅リストとして扱わない**。docs に無い＝存在しない、と判定すると実在コマンドを大量に削除する（当初 claude で -27 / codex で -20 の誤判定が出た）。各 CLI の実行ファイルを直接 grep して照合する。ただし**この照合は「実在すること」しか証明できない**（偽陰性が多い）ので、docs との和集合で判断する。

### v0.3.2 公開で踏んだもの（develop で見えない main 着弾失敗 + 後片付け）

v0.3.2 はタグ前に `develop` だけ見て進めたため、main push で初露呈する CI 失敗を 3 段階で踏み、その都度 fixup commit が必要になった。次回は **develop で完結させずに main へ通すまでが「タグ前」**。

- **secret-scan / Validate のスキャン範囲が develop と main で違う**: secret-scan（gitleaks）は git push の base から HEAD までを走査する。develop には毎回 push しているので「前回 push 以降の差分」しか見ない一方、main は前回 release から数十 commit 分まとめてスキャンされ、**過去 commit の問題が main 着弾で初めて表面化**する。Validate も `push: main` と `pull_request` でしか走らない（既述）。⚠️ 対策（既述の最重要に再掲）: **リリース commit を PR で main へ出し、main 上の Validate + secret-scan green を確認してからタグ**。develop での green は当てにならない。
- **gitleaks が `_test.go` 内の偽秘密を generic-api-key で誤検出**: `MaskSecrets()` のテスト等で `PASSWORD=topsecretvalue` のような**故意の偽秘密**を入れると generic-api-key が反応する。最初は該当ファイルだけ allowlist したが、別の test ファイルでも次々踏みモグラ叩き化。✅ `.gitleaks.toml` の global allowlist に `_test\.go$` を追加済み（`_test.go` は本番ビルドに含まれず流出経路なし）。新規テストでも安心。
- **`filepath.ToSlash` は実行時 OS の PathSeparator しか変換しない**: Linux ランタイムでは `os.PathSeparator == '/'` なので `\` を含む Windows パスのテストデータが**変換されず素通り**し、POSIX シェル hook のテスト（`TestCodexStopHookBlock_QuotesSpaceyExePath` 等）が Linux CI で落ちる。✅ `internal/wrapper/usage_hooks.go` の `toShellPath` を `strings.ReplaceAll(p, "\\", "/")` に修正済み。**シェル / POSIX 用途の `\` → `/` 変換は `filepath.ToSlash` を使わない**を原則に。
- **broad-root 等の OS 横断判定を `os.UserHomeDir()` 動的解決に頼ると漏れる**: spawn の cwd 過広判定で `/home` を「全ユーザー親」として動的に拾っていたが、macOS CI では HOME=`/Users/runner` なので `filepath.Dir(home)` = `/Users` になり **`/home` が漏れる**。✅ `/home` `/Users` `C:\Users` を OS に依らず明示列挙する形に修正済み。動的解決と明示列挙の **両方** を持つこと。
- **リリース commit に「予定して未使用」の MVP 残骸を混入させない**: 新規追加した `internal/proxy/proxy.go` に **書きかけの定数・field・関数**（`hdrAuthorization` 等の const、`sinkMu` field、`stripAuthHeaders` func）がそのまま残っており staticcheck U1000 で複数件落ちた。⚠️ 対策: タグ前のローカル必須実行に `go run honnef.co/go/tools/cmd/staticcheck@latest ./...` を追加。`go build ./...` だけでは未使用は検出されない。
- **`THIRD_PARTY_NOTICES.md` と `CHANGELOG.md` の link refs は手動更新が必要**: 前者は `go.sum` が動いていれば必ず再生成（v0.3.2 では `golang-jwt/jwt/v5` が v5.2.1→v5.2.2 にズレて Validate で落ちた）。後者は `[Unreleased]: compare/vX.Y.Z...HEAD` の更新と `[NEW.VER]: compare/...` 行の追加が**毎回**要る（v0.3.2 では忘れて事後 patch commit が必要に）。⚠️ 対策: 既述の「タグを打つ前の確認」リストに「`scripts/local/gen-third-party-notices.ps1` を実行して `git status` clean」「CHANGELOG.md 末尾の link refs に `[NEW.VER]` を追加」を明示。
- **npm zombie 整理（試行 publish の残骸）**: 初回 publish 時に 0.0.1 を「枠取り」で出していると、本番版 publish 後も `npm view <pkg> versions` に 0.0.1 が居座る。`latest` tag は新版を指すので利用者には影響しないが、見栄え上は塞いでおく。**`npm deprecate <pkg>@0.0.1 "Use <pkg>@<NEW.VER> or later. ..."`** で塞ぐ。**2FA 有効アカウントでは `npm deprecate` ごとに毎回ブラウザ web auth が走る**（OTP 投入ではなく web 認可フロー）ので、URL を開いて Authorize → ターミナルで Enter、を**バージョン × パッケージの件数分**繰り返す。granular publish:write token を使えば省略可だが期限あり（90 日）。
- **winget は「公開済み」と書かない**: 過去 3 リリース分（v0.3.0 / v0.3.1 / v0.3.2）の PR がすべて **microsoft/winget-pkgs 側で OPEN のまま滞留**（New-Package モデレータ承認待ち）。GoReleaser が PR は作るが、merge は Microsoft 中の人の手動承認なのでこちらから動かせない。README / note / 配布告知では「winget で入る」と書くと**嘘になる**。「申請中」表記にするか、winget 行ごと省いて npm / Homebrew / GitHub Release 直 DL の 3 経路で案内するのが安全。merge されたら追記する運用に。

## ブランチ運用と hotfix の develop 戻し（自動化済み）

このプロジェクトは main / develop の 2 ブランチで運用する。

- **main** = 安定リリース版。タグ（`vX.Y.Z`）を打つのは常に main 上。
- **develop** = 次バージョンの開発場所。完成したら main へ merge してタグを打つ。
- **hotfix** = main に出ているバグの緊急修正。main から分岐し、直して main へ戻し、新パッチタグ（例 `v0.3.3`）を打つ。

### 自動 backport（v0.3.4 以降）

2026-12-15 から、公開リポは main だけで運用する（develop は無い）。そのため `.github/workflows/backport-to-develop.yml` は外した。この節と、下の develop への戻し方の節は、develop があった時期の記録。

当時は、タグ `v*.*.*` を push すると `.github/workflows/backport-to-develop.yml` が起動し、main を develop へ自動マージしていた:

- clean merge できれば develop に直接 push する
- 競合があれば issue を作って人間に通知する（competition の出る release はまれだが、CHANGELOG `## [Unreleased]` 節と新リリース節が同時編集された等で起きる）

過去事故: v0.3.3 で hotfix を develop に戻し忘れて develop のビルドが v0.3.2 表示になった。v0.3.4 では `git merge hotfix/v0.3.4` を develop で実行してしまい、内容は入ったが v0.3.4 タグ commit (`193f94f`) が develop の祖先にならず、再び古い v0.3.3 表示が出た。**自動化はこの 2 件の再発防止のために導入された**。

### やってはいけないこと

**hotfix を main にマージしたあと、hotfix branch を develop に**直接** merge してはいけない**（`git merge hotfix/*` を develop 上で実行しない）。内容は同じだが、v0.3.4 タグが付いている main 側の merge commit を develop の祖先に入れないため、`git describe` が新タグを認識せず、ローカルビルドの版数表示が古いまま固まる。develop 戻しは **必ず main を指定する**（`git merge main`）。自動 backport workflow も内部で `git merge origin/main` を使っているので、原則ここを触る必要はない。

### 自動 backport が動かなかった場合の手動 fallback

CI を一時的に止めている、または backport workflow が失敗した場合の手動手順:

```powershell
git switch develop
git merge main --no-edit   # CHANGELOG 等が競合したら、両方の節（Unreleased とリリース節）を残す形で解消
git push origin develop
```

戻せているかの確認（最新タグが develop の祖先になっていれば OK）:

```powershell
git merge-base --is-ancestor (git describe --tags --abbrev=0 main) develop
# 終了コード 0 = OK / 1 = develop が最新タグを取り込めていない
```

### ローカルビルドの版数表示で異常を検知する（二重の安全網）

`Makefile` は `make build` のたびに `git describe --tags --always --dirty` を `-X main.version` に注入する。develop が main の最新タグを取り込み損ねていると、Hub UI の表示が `0.3.3-21-g3664cac` のように "タグから距離が離れた形" になり、目視で気付ける。クリーンに backport が済んでいれば `0.3.4-N-g<sha>` のように直近タグからの形になる。**Hub UI 設定モーダルの版数が "古いメジャー" を指していたら、まず `git merge-base --is-ancestor v<latest> develop` を確認する**。

## 現在のリリース方式

> この節は旧 Go 配布時点の履歴です。現行は冒頭の [Rust 本線の手順](#rust-本線のリリース手順現行)を参照してください。

- タグ `v*.*.*` を push すると `.github/workflows/release.yml` が起動する
- workflow は Ubuntu 上で GoReleaser v2 系を実行する
- GoReleaser は `.goreleaser.yaml` に従ってリリース成果物を作る
- 現在のビルド対象は `windows/amd64`, `linux/amd64`, `darwin/amd64`, `darwin/arm64`。本体 `many-ai-cli` と統合ランチャー `many-ai-cli-launcher` の **2 本を全 OS で同梱**（v0.3.0 でランチャーをクロスプラットフォーム化。それ以前は launcher は windows のみ）
- checksum は `SHA256SUMS.txt` として生成される
- checksum ファイルは cosign keyless signing で署名される
- 各アーカイブの SBOM（SPDX JSON、syft）も生成・添付される

GoReleaser が同時に動かす配布チャネル（`.goreleaser.yaml`）:

| チャネル | 対象 | 必要 secret |
|---|---|---|
| GitHub Releases（zip / SHA256SUMS / cosign / SBOM） | 全 OS | `GITHUB_TOKEN` + `id-token: write` |
| npm registry（root + platform package 4 つ） | 全 OS（release.yml 後段） | なし（Trusted Publishing。`id-token: write` と environment `release`） |
| winget（`ishizakahiroshi/winget-pkgs` fork→upstream PR） | Windows x64 | `PUBLISH_GITHUB_TOKEN` |
| Homebrew cask（`ishizakahiroshi/homebrew-tap`） | macOS | `PUBLISH_GITHUB_TOKEN` |
| deb / rpm（nfpms、本体+ランチャー） | Linux x64 | なし |

### ネイティブ署名・notarization の有効化条件

Windows Authenticode と macOS notarization は、証明書・署名バックエンドを決定して CI に設定した後に有効化する。**現時点では未有効化**であり、package manager、checksum、cosign、`unblock-windows.cmd` は Authenticode / Gatekeeper の代替ではない。

有効化後の release workflow は次を守る。

1. Windows は両方の配布 `.exe` を Authenticode 署名・タイムスタンプ検証してから archive する。
2. macOS は Developer ID 署名（hardened runtime）→ `notarytool submit --wait` → `stapler` → `codesign` / `spctl` 検証を archive 前に完了する。
3. archive 後に `SHA256SUMS.txt` と cosign 署名を作る。npm の platform package は canonical GitHub Release archive から取り出し、同じ checksum で検証する。
4. 署名を有効にした release で検証に失敗した場合は fail closed とし、同じ tag へ unsigned asset を公開しない。

CI に入れるのは secret 名だけで、PFX/p12、パスワード、Apple private key、Apple ID はリポジトリ・release md・Actions log に書かない。証明書の提供元（OV/EV）・保管方式・Apple 認証情報の最終選定と投入は運用者の保留事項である。

リリース後には展開済み asset を次で確認する（CI でも同等の検証を必須にする）。

```powershell
Get-AuthenticodeSignature .\many-ai-cli.exe
Get-AuthenticodeSignature .\many-ai-cli-launcher.exe
```

```sh
codesign --verify --deep --strict many-ai-cli
spctl --assess --type execute --verbose=4 many-ai-cli
xcrun stapler validate many-ai-cli
```

prerelease タグ（`v0.3.0-rc.1` 等）は npm が dist-tag `next`、winget/homebrew は `skip_upload: auto` で push されない。

リリースに添付される想定の主要ファイル:

- `many-ai-cli-<version>-windows-x64.zip`（`many-ai-cli.exe` / `many-ai-cli-launcher.exe` / `unblock-windows.cmd`）
- `many-ai-cli-<version>-linux-x64.zip`
- `many-ai-cli-<version>-macos-intel.zip`
- `many-ai-cli-<version>-macos-apple-silicon.zip`
- `SHA256SUMS.txt`
- `SHA256SUMS.txt.sig`
- `SHA256SUMS.txt.pem`

## Windows 未署名バイナリと unblock helper

Windows 向け zip には `unblock-windows.cmd` を同梱する。zip 展開後、ユーザーが展開先フォルダで実行すると、同じフォルダの `many-ai-cli*.exe` に対して PowerShell `Unblock-File` を実行する。

この helper の対象と限界:

- 対象は同梱 exe（`many-ai-cli.exe` / `many-ai-cli-launcher.exe` など `many-ai-cli*.exe`）のみ
- 管理者権限は要求しない
- `Set-ExecutionPolicy` による永続的な実行ポリシー変更はしない
- app の自動起動はしない
- 主に Mark-of-the-Web 起因の警告・ブロックを外すための補助であり、SmartScreen の reputation 警告、Smart App Control の完全ブロック、AppLocker / WDAC / EDR / ウイルス対策ソフト等の組織ポリシーは回避しない

README では以下を区別して説明する:

- Mark-of-the-Web: `unblock-windows.cmd` で改善できる主対象
- SmartScreen: 未知の発行元・利用実績による警告。checksum / cosign 検証とは別物
- Smart App Control: Windows 11 の一部環境で未署名 exe を完全ブロックし得る。未署名配布のままではサポート済み回避策なし
- 組織管理 PC: AppLocker / WDAC / EDR 等の管理ポリシーに従う。セキュリティ機能を無効化する案内はしない

推奨する Windows zip 手順:

1. GitHub Releases から `many-ai-cli-<version>-windows-x64.zip` をダウンロードする
2. 必要に応じて `SHA256SUMS.txt` / cosign 署名を検証する
3. zip を展開する
4. `unblock-windows.cmd` を実行する
5. `many-ai-cli.exe` または `many-ai-cli-launcher.exe` を手動で起動する

## 無料配布経路の整理

短期の優先順位:

1. npm registry に developer install 用 package を用意し、README では `pnpm add -g many-ai-cli` を推奨コマンドにする
2. winget manifest を整備し、Windows ユーザーが標準ツールで見つけられるようにする
3. GitHub Releases zip + checksum / cosign + `unblock-windows.cmd` を手動導線として維持する
4. Scoop bucket は CLI 利用者向けの追加導線として検討する
5. Chocolatey は利用要望と保守コストを見て後回しにする

Windows では、ブラウザで zip / exe を直接ダウンロードするより、OS 標準または CLI 利用者向け package manager 経由の導線を優先する。理由は次の通り:

- ブラウザ経由で取得した zip / exe は Mark-of-the-Web が付きやすく、SmartScreen / Smart App Control / 組織ポリシーの判断対象になりやすい
- `pnpm add -g` / `bun install -g` / `npm install -g` 経由では、ブラウザで exe を直接取得する導線を避けられ、グローバルコマンドの shim はローカル生成される
- package manager 経由の取得はユーザーが標準ツールで明示的にインストールする導線になり、発見性・更新性・再現性が上がる
- ただし package manager は Authenticode コード署名の代替ではない。未知の発行元警告、Smart App Control の完全ブロック、AppLocker / WDAC / EDR 等の組織ポリシーは別問題として扱う
- `many-ai-cli` の Hub は `127.0.0.1` に bind するローカルサーバであり、外部公開用の Windows Firewall 例外を要求しない設計を維持する

他言語 ecosystem への登録方針:

- publish 先は npm registry とする。これは `npm` コマンドを推奨するという意味ではなく、pnpm / bun / yarn も同じ registry から取得するため
- README の推奨コマンドは `npm install -g many-ai-cli` ではなく `pnpm add -g many-ai-cli` にする。`npm install -g` は互換 fallback として小さく載せる程度に留める
- `bun install -g many-ai-cli` は Bun 利用者向けの選択肢として併記してよいが、Bun は本リポジトリでは引き続きフロントエンド開発・ビルド用の標準ツールでもある
- npm package は platform 別 optional package で Go バイナリを同梱する方式を優先する。install 時に GitHub Releases から exe を後段ダウンロードする wrapper は、責務・更新経路・セキュリティ説明が分散するため避ける
- 公式の Windows 標準導線は winget、developer primary は pnpm、手動取得は GitHub Releases と位置付ける

無料で改善できる範囲:

- 取得元と完全性の確認（GitHub Releases、SHA256SUMS、cosign）
- Mark-of-the-Web 起因の起動しづらさの軽減（`unblock-windows.cmd`）
- package manager 経由の発見性・更新導線（winget / Scoop）

無料配布だけでは解決できない範囲:

- Authenticode コード署名による発行元証明
- Smart App Control が未署名 exe を完全ブロックする環境
- 組織管理 PC の AppLocker / WDAC / EDR / ウイルス対策ポリシー

Smart App Control と組織ポリシーへの根本対策は、将来のコード署名導入または組織側の許可リスト登録であり、unblock helper や package manager manifest では代替できない。

## npm registry 配布（many-ai-cli package）

開発者向けの推奨導線は `pnpm add -g many-ai-cli`。npm registry に publish するだけで、ブラウザでの exe ダウンロード（MotW/SmartScreen 体験）を避けられる。standalone exe は作らず、各 OS/arch の Go バイナリを platform 別 optional dependency package（`many-ai-cli-<os>-<arch>`）に同梱する方式。

### 構成

- `npm/many-ai-cli/`: root shim package。`bin/many-ai-cli.mjs` が `process.platform`/`process.arch` から platform package を解決して同梱バイナリを exec（argv/stdio/exit code 透過）。`optionalDependencies` に4 つの platform package を **exact version** で pin。探すのは shim が入っているインストール先の中だけ（自分の `node_modules` から、パス上で一番外側の `node_modules` を持つフォルダまで）で、`package.json` の名前と版がこの pin と一致するものだけを起動する。`require.resolve` は使わない（ドライブ直下の `node_modules`・`NODE_PATH` まで探し、Windows では別の利用者が置いた exe を起動しうる。監査 U38・`scripts/npm-shim.test.mjs`）。
- `npm/many-ai-cli-<os>-<arch>/`: `os`/`cpu` 指定。`bin/` のバイナリは gitignore（release 時にステージング）。
- platform package 名は非スコープ（npm org 作成不要）。

### release workflow での自動 publish（`.github/workflows/release.yml`）

GoReleaser の `release --clean` 成功後に、同一 job 内で以下を実行していた（Go 版の頃の記述。Rust 版の release は npm の鍵を持たず、Trusted Publishing で公開する）:

1. `node scripts/stage-npm-binaries.mjs` — `dist/artifacts.json` から各 OS/arch の `many-ai-cli` バイナリを `npm/*/bin/` へ配置（非 Windows は実行ビット付与）。
2. `node scripts/sync-npm-version.mjs "<tag>"` — tag から全 `npm/*/package.json` の version と root の optionalDependencies を一括更新（drift 防止）。
3. `npm publish` — platform package を先に、root を最後に publish。`--access public --provenance` 付き。prerelease タグ（`-` を含む）は dist-tag `next`、stable は `latest`。

### ローカル検証

- `node scripts/sync-npm-version.mjs 0.3.0` でバージョンを揃える。
- 正式候補の4環境すべての非空バイナリと`artifacts.json`を用意し、`node scripts/stage-npm-binaries.mjs`で配置する。全入力を事前確認し、コピー前後のSHA256を照合する。失敗終了した配置物は公開しない。
- `node scripts/smoke-npm.mjs`で全4パッケージの内容（shim+binary+metadataのみ）を検証し、対応する現在OSのshim経由で`--version`/`version`を確認する。バイナリ未配置・空ファイル・非対応ホストは合格にしない。検査用レイアウトは専有tempに作り、既存の`node_modules`は変更しない。
- グローバル install smoke（`.cmd` shim 経路の確認）は global 状態を変えるためユーザー手動: `pnpm add -g ./npm/many-ai-cli/*.tgz` → `many-ai-cli --version`。

### ユーザー側の事前準備

- npm に `many-ai-cli` を publish できるアカウント（package 名は予約済み）。
- npm の公開元の登録（Trusted Publishing）。npmjs.com で 5 package それぞれの Settings → Trusted Publisher → GitHub Actions に、所有者 `ishizakahiroshi`・リポジトリ `many-ai-cli`・ワークフロー `release.yml`・environment `release` を入れ、Allowed actions の「Allow npm publish」と「Allow npm dist-tag」はチェックしない（段階公開だけを許す）。登録が無い・違うと、`npm` の job の段階公開だけが失敗する（GitHub Release は出る。npm だけ `channel: npm` で出し直す）。登録の直後は「Pending validation」で、表示された期限までに 1 回公開して確かめる。npm の鍵（`NPM_TOKEN`）は置かない。
- 既に v0.3.0 を公開済みで後追い npm publish する場合は、`workflow_dispatch` か exact tag から同一 version で publish し、既存 GitHub Release zip は差し替えない。checksum 不整合が出るなら v0.3.1 に回す。

## タグを打つ前の確認

**unix の clippy をタグの前に通す（2026-12-04 追加）**: 日々の CI は Windows だけなので、unix だけで出るエラーはリリースの native ビルドで初めて出て止まる。v0.11.0（tray の import）と v0.12.0（unused_mut）で 2 版連続これに当たり、両方とも版を繰り上げる羽目になった。タグの前に次のどちらかを必ず通すこと。

- rust-migration.yml（4 OS の候補 CI）を対象 SHA で動かして全緑を確かめる

手元（Windows）で linux target へ clippy を投げる近道は **使えない（2026-12-04 実測）**。rusqlite の bundled が SQLite の C を cc-rs でコンパイルし、clippy はリンクしなくても build script で `x86_64-linux-gnu-gcc` が無くて止まる。この方向で再調査しないこと。

リリース前に、作業ツリーを確認する。

```powershell
git status --short
```

未コミット変更がある場合は、リリースに含めるものだけをコミットする。意図しない変更が混ざっている状態でタグを打たない。

バージョン表記の確認：Go バイナリ本体と release archive 名は GoReleaser のタグ版数が **single source of truth**。詳細は次節「バージョン文字列の single source 設計」を参照。

ただし、リリースごとに人間が更新する公開文書・Windows resource template は残るため、タグを打つ前に確認すること。

「タグ → 自動追従」になっているもの：

- Go バイナリの内蔵バージョン文字列（`main.version`、ldflags 注入）
- Web UI 上のバージョン表示（`/api/info` 経由で runtime fetch）
- GitHub Releases 上の zip 名と SHA256SUMS（GoReleaser がタグから生成）
- GoReleaser before hook で生成する Windows `.syso` の FileVersion / ProductVersion

リリース前に手動確認・更新するもの：

- `CHANGELOG.md`（`[Unreleased]` を新バージョン節へ確定し、比較リンクを更新）
- `README.md` / `README.ja.md`（追加機能、検証状況、artifact 名、セキュリティ説明）
- `winres/winres.json` / `winres/winres-launcher.json`（アイコン・製品名・manifest identity。**版数は対象外**）
  - **`file_version` / `product_version` / `FileVersion` / `ProductVersion` は手で直さない。** `.goreleaser.yaml` の before hook が `go-winres make --product-version={{ .Version }} --file-version={{ .Version }}` でタグから焼くので、**JSON 内の版数が古いままなのは正常**（2026-08-15 時点で `0.3.1.0` のまま v0.7.0 を出しており、exe のプロパティはタグどおりになる）
  - 同じ理由で `npm/*/package.json` の `version` も手で直さない（`release.yml` が `scripts/sync-npm-version.mjs "${RELEASE_TAG}"` で上書きする）
- `THIRD_PARTY_NOTICES.md` / `web/src/vendor/THIRD_PARTY_LICENSES.txt`（依存・vendored license 表記）

- 調査用の観測コードを同梱しないこと: `node scripts/check-instrumentation.mjs` が green で、リリース成果物を `node scripts/check-artifact-clean.mjs dist` に渡した結果が `instrumentation: not-shipped` になることを確認する。Makefile の `GO_TAGS` と Web の `MAI_DEBUG` は、リリースではオプトインになっていなければならない。

Linux / macOS が未検証のまま出す場合は、README の検証状況と `.goreleaser.yaml` のビルド対象が矛盾していないことを確認する。

## バージョン文字列の single source 設計

現在の設計：

```
git tag v0.3.0  ── push ──┐
                          │
                  goreleaser がタグから "0.3.0" を取り出す
                          │
                          ├── ldflags: -X main.version=0.3.0
                          │      └─ Go バイナリ内蔵
                          │            └─ /api/info の "version" フィールド
                          │                  └─ Web UI が runtime fetch して表示
                          │
                          ├── archive 名: many-ai-cli-0.3.0-{os}-{arch}.zip
                          │      └─ SHA256SUMS と一緒に Release page へ
                          │
                          └── go-winres before hook
                                 └─ Windows .syso の FileVersion / ProductVersion
```

**実装場所**

- `cmd/many-ai-cli/main.go`: `var version = "dev"`（package-level、ldflags の注入先）
- `.goreleaser.yaml`: `builds.[].ldflags` に `-X main.version={{.Version}}` を追加
- `internal/hub/server.go`: `NewServer` のシグネチャに `version string` を追加し、`/api/info` JSON に含める
- `web/src/app.ts`: 起動時に `/api/info` を fetch、`.settings-app-version` と `.about-version` に値を流し込む
- `web/src/i18n/{ja,en}.json` の `about_version`: 版番号を含む文字列ではなく `"Version {0} [Hub UI]"` のような placeholder に
- `web/src/index.html`: 版番号を直接書かず、空 or skeleton（runtime で書き換え）

`go-winres` は `.goreleaser.yaml` の before hook で実行する。`.syso` は git 追跡外の生成物として扱い、タグ版数は hook の `--product-version={{ .Version }}` / `--file-version={{ .Version }}` で注入する。

## スラッシュコマンド等 runtime-served resources の差分確認

`resources/` 配下の以下は、リリースのタグやバイナリとは独立に、実行時に GitHub の `main` ブランチから raw fetch される（リビルド不要・トークン消費 0 で更新できる仕組み。実装は `internal/config/config.go` の `Default*Source` と `internal/hub/slash_cmd_fetch.go` 等を参照）。

- `resources/slash-commands/claude.md` / `codex.md` / `copilot.md` / `cursor-agent.md` / `opencode.md`
- `resources/approval-patterns/claude.md` / `codex.md` / `copilot.md` / `common.md`
- `resources/usage-links/defaults.json`
- `resources/models/defaults.json`

取得元はいずれも `https://raw.githubusercontent.com/ishizakahiroshi/many-ai-cli/main/resources/...`。つまり **`main` に push した瞬間、全ユーザーの取得元が切り替わる**（Hub 側 24h キャッシュ TTL の範囲で順次反映）。バイナリの version とは無関係に live に効くため、リリース commit を `main` に入れる前に、ローカル作業ツリーと GitHub `main` 公開分の差分を必ず確認する。

> **鮮度（freshness）と drift は別オペ**: 以下の差分確認は「ローカルと公開分が食い違っていないか（drift）」を見るもので、「`resources/slash-commands/*.md` そのものが各プロバイダー本家の最新コマンドに対して古くないか（freshness）」は別の話。
>
> freshness は `release` スキルの前提チェックに組み込み済み: `repo == many-ai-cli` のとき `slash-commands-update` の **preflight** が走り、最新 `docs/local/slash-command-freshness_YYYY-MM-DD.md` が期限内に存在し、**未判断差分（`decision = pending`）が残っていないこと**を確認する。pending が残るとタグを打たせない（採否＝`accepted` / `deferred: 理由` を release md に書くまでブロック）。`unknown`（source 取得不能・opencode 等）は既定で警告のみ。
>
> リリース前に本家コマンドの追加・削除を取り込みたい場合は、先に `slash-commands-update` の `report` モード（手順詳細は [manual_slash_commands_update.md](manual_slash_commands_update.md) の C1〜C2）で鮮度レポートを作り、差分の採否を決めて `apply` で `resources/slash-commands/*.md` に反映してから、下記の drift 差分確認に通すこと。freshness 結果は release md の `## 申し送り` に「Slash command freshness」表として残す。

スラッシュコマンドの差分確認（PowerShell）:

```powershell
foreach ($p in 'claude','codex','copilot','cursor-agent','opencode') {
  $remote = "https://raw.githubusercontent.com/ishizakahiroshi/many-ai-cli/main/resources/slash-commands/$p.md"
  $gh = (Invoke-WebRequest -UseBasicParsing $remote).Content
  $local = Get-Content -Raw "resources/slash-commands/$p.md"
  if ($gh -eq $local) { "$p : 差分なし" }
  else { "$p : 差分あり"; Compare-Object ($gh -split "`n") ($local -split "`n") }
}
```

bash の場合:

```bash
for p in claude codex copilot cursor-agent opencode; do
  curl -s "https://raw.githubusercontent.com/ishizakahiroshi/many-ai-cli/main/resources/slash-commands/$p.md" -o "/tmp/gh_$p.md"
  diff "/tmp/gh_$p.md" "resources/slash-commands/$p.md" && echo "$p: 差分なし"
done
```

判断:

- 差分が出た行が今回のリリースで意図して入れたものか確認する（新コマンドの追加 / 削除 / 説明文の更新など）。
- 意図した差分なら、リリース commit に含めて `main` を push すれば公開と同時に live 反映される。
- 意図しない差分（手元の編集ミス・revert 漏れ）なら、push 前に解消する。
- approval-patterns / usage-links / models も同じ仕組みなので、それらを変更した release では同じ要領で差分確認する。

なお develop 上で先行して編集している場合、ブランチ運用上は `main` への merge 時点で初めて公開されるため、develop の作業ツリーと `main` 公開分が食い違うのは正常（リリースで解消される）。

## ローカル検証

タグを打つ前に最低限これを通す。`go.mod` の `go` directive が v0.3.0 の release baseline（現在は `go 1.25.11`）になっていることも確認する。

```powershell
go test ./...
go vet ./...
go mod verify
go run golang.org/x/vuln/cmd/govulncheck@latest ./...
pushd web
bun run check
bun run test
popd
```

CGO と C compiler がある環境では race detector も通す。Windows ローカルで `gcc` がない場合は WSL/Linux/CI など別環境で実行し、結果を precheck 記録に残す。

```powershell
go test -race ./...
```

`goreleaser` がローカルに入っている場合は設定チェックも行う。

```powershell
goreleaser check
```

ローカルに `goreleaser` がない場合は、GitHub Actions 側で初めて検出される設定ミスが残る可能性がある。リリース直前だけでも入れて確認するのが望ましい。

`THIRD_PARTY_NOTICES.md` を更新する Go 依存変更があった場合は、`scripts/local/check-third-party.ps1` がローカルで通ることも確認する。CI 上で fail させてリリース工程をブロックさせない。

```powershell
.\scripts\local\check-third-party.ps1
```

vendored browser library は `npm audit` の対象外なので、更新した実体・`web/src/vendor/THIRD_PARTY_LICENSES.txt`・About 画面の版数を一致させる。v0.3.0 で更新を defer する場合は、既知脆弱性確認結果と defer 理由を `docs/local/bugfix_v0-3-0-release-precheck_YYYY-MM-DD.md` に残す。

Hub UI smoke では少なくとも spawn（Ollama Cloud route を含む）、reconnect、Files preview、path open、Git tab、approval action bar、settings save を確認し、同じ precheck 記録に結果を書く。

## CHANGELOG.md の更新

`CHANGELOG.md` はリリース毎に手動で 1 節を追記する。Keep a Changelog 形式に揃え、`[Unreleased]` セクションに溜めていた変更を新バージョンの節として確定させる。最低限のフォーマット：

```markdown
## [0.1.x] - YYYY-MM-DD

### Added
- 新機能 / 設計変更

### Fixed
- バグ修正

### Changed
- 既存挙動の変更（互換性に影響しうるもの）

### Removed
- 削除した機能 / API（あれば）
```

末尾の compare リンクも更新する：

```markdown
[Unreleased]: https://github.com/ishizakahiroshi/many-ai-cli/compare/v0.1.x...HEAD
[0.1.x]: https://github.com/ishizakahiroshi/many-ai-cli/releases/tag/v0.1.x
```

GoReleaser は別途 commit message から auto-generated changelog を Release ページに付ける（`.goreleaser.yaml` の `changelog` 設定）。`CHANGELOG.md` は人間が読むもの、auto-generated は forensics 用の commit list、と用途を分けて運用する。

## Validate workflow が green であることの事前確認

タグを打つ前に、`main` 上の最新コミットに対する `Validate` workflow が green であることを必ず確認する。Validate fail のままタグを打つと、`Release` workflow（goreleaser）は test を呼ばず通ってしまうため、test fail を抱えたバイナリが公開される事故になる。

```powershell
gh run list --repo ishizakahiroshi/many-ai-cli --workflow=Validate --limit 1
```

ステータスが `success` であることを確認してからタグを打つ。`failure` のままなら、まず Validate を直してから次に進むこと。

## コミットと push

リリース対象の変更をコミットして `main` に push する。

```powershell
git add .
git commit -m "chore: v0.1.1 リリース準備"
git push origin main
```

既にコミット済みなら `git status --short` が空であることだけ確認する。

## タグ作成

ローカルでタグを作成する。

```powershell
git tag v0.1.1
```

タグが指しているコミットを確認する。

```powershell
git show --stat v0.1.1
```

問題なければタグを push する。

```powershell
git push origin v0.1.1
```

この push により GitHub Actions の `Release` workflow が起動する。

## GitHub Actions 確認

GitHub の Actions タブで `Release` workflow を確認する。

成功条件:

- `actions/checkout` が成功する
- `actions/setup-go` が成功する
- `sigstore/cosign-installer` が成功する
- `goreleaser/goreleaser-action` が成功する

失敗した場合は、失敗ログを確認してから修正コミットを作る。タグは同じ名前を使い回さず、原則として修正後に `v0.1.2` など次のパッチバージョンで出す。

## リリース後確認

GitHub Releases に対象バージョンが作成されていることを確認する。

確認項目:

- release title / tag が意図したバージョンになっている
- zip が添付されている
- `SHA256SUMS.txt` が添付されている
- `SHA256SUMS.txt.sig` が添付されている
- `SHA256SUMS.txt.pem` が添付されている
- README の検証手順と実際の添付ファイル名が一致している

必要なら、ダウンロードした成果物を検証する。

```powershell
cosign verify-blob `
  --certificate SHA256SUMS.txt.pem `
  --signature SHA256SUMS.txt.sig `
  --certificate-identity-regexp "https://github.com/ishizakahiroshi/many-ai-cli/.github/workflows/release.yml@refs/tags/v.*" `
  --certificate-oidc-issuer "https://token.actions.githubusercontent.com" `
  SHA256SUMS.txt
```

Windows では `sha256sum` がない環境もあるため、PowerShell で個別に照合してよい。

```powershell
Get-FileHash .\many-ai-cli.exe -Algorithm SHA256
```

## 失敗時の扱い

タグ push 後に workflow が失敗した場合:

- まだ公開リリースが作成されていないなら、原因を直して次のタグで出す
- GitHub Release が作成済みで成果物が不完全なら、その Release を draft に戻すか削除して、次のタグで出す
- 公開後に利用者が取得した可能性がある場合は、同じタグを差し替えず、次のパッチバージョンを作る

原則として、公開済みタグの force push や成果物差し替えは避ける。

### 同一タグを使い回せる条件と手順

利用者にまだ取得されていない、かつ Release が draft / 撤回直後である場合に限り、同じタグを使い回して出し直す手段が取れる。判断材料は次の通り。

- リポジトリの star / fork / clone traffic が 0
- Release が `draft: true` のまま、または `gh release delete` 直後で公開実績がない
- リリース直後で時間が経っていない（数十分以内）

上記が満たされない場合は、同じタグの再利用はせず、原因を直したうえで `v0.1.2` 等の次のパッチで出すこと。

#### 撤回 + 出し直しの実コマンド

進行中の Release run があればキャンセルする。

```powershell
gh run list --repo ishizakahiroshi/many-ai-cli --workflow=Release --status=in_progress --limit 5
gh run cancel <run-id> --repo ishizakahiroshi/many-ai-cli
```

draft / 公開直後の Release を削除する（`--cleanup-tag` でリモートタグも一緒に消える）。

```powershell
gh release delete v0.1.1 --repo ishizakahiroshi/many-ai-cli --yes --cleanup-tag
```

`--cleanup-tag` で消えなかった場合や、Release が無くてタグだけ残っている場合はタグを個別に削除する。

```powershell
git push origin :refs/tags/v0.1.1
git tag -d v0.1.1
```

原因コミットを追加 → Validate green を確認 → 同タグを再付与 → push、で再度 Release workflow が起動する。

## Line ending（CRLF / LF）の運用注意

`.gitattributes` で `THIRD_PARTY_NOTICES.md` と `web/src/vendor/THIRD_PARTY_LICENSES.txt` は `eol=lf` 固定にしてある。Windows ローカルでは Git for Windows の `core.autocrlf=true` が一般的なため、何もしないと worktree が CRLF 化されて、`scripts/local/gen-third-party-notices.ps1` の LF 出力と byte-level で一致せず CI が fail する。

新たに「自動生成」で repo 配下に置くテキストを追加するときは、次のいずれかを必ず満たす。

- 生成器側で改行を LF に正規化して書き出す（`scripts/local/gen-third-party-notices.ps1` の `WriteAllText` + LF 結合パターンを参照）
- `.gitattributes` で `<path> text eol=lf` を追記する

PowerShell スクリプト（`*.ps1`）は逆に CRLF に固定している。Windows 上で読みやすさを保つため。

## CI で使っている Actions の更新

GitHub の `windows-latest` / `ubuntu-latest` runner は、Node.js 20 ベースの actions に対して deprecation 警告を出している（2026-06-02 以降は Node.js 24 強制、2026-09-16 で Node.js 20 削除）。リリース workflow が触る次の actions は、上限期限までに新メジャーへ更新するか、`FORCE_JAVASCRIPT_ACTIONS_TO_NODE24=true` を環境変数で付ける。

- `actions/checkout@v4`
- `actions/setup-go@v5`
- `goreleaser/goreleaser-action@v6`
- `sigstore/cosign-installer@v3`

更新時は `Validate` workflow を先に当て、test と third-party チェックが green であることを確認してから `Release` workflow も追従させる。

## 配布対象を変更する場合

現在の `.goreleaser.yaml` は以下をビルドする。

現在の対象:

- `windows/amd64`（本体 + ランチャーの 2 本）
- `linux/amd64`（本体 + ランチャーの 2 本）
- `darwin/amd64`（本体 + ランチャーの 2 本）
- `darwin/arm64`（本体 + ランチャーの 2 本）

統合ランチャー `many-ai-cli-launcher` は v0.3.0 から本体と同じマトリクスでビルドし、全 OS アーカイブ・deb/rpm・Homebrew cask に同梱する（`wsl` プロファイルのみ Windows 専用。他 OS では明示エラー）。`windows/arm64` と `linux/arm64` は本体・ランチャーとも `ignore` 済み。

Linux / macOS を未検証のまま添付する場合は、README と release note に未検証であることを明記する。Linux arm64 や Windows arm64 を追加する場合は、GoReleaser の `ignore` 設定（本体・ランチャー両方）も見直す。

</details>
