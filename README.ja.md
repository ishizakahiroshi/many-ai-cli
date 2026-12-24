# many-ai-cli

Many Iris向けの[実行契約](docs/manual_iris-execution-contract.md)は、別資格での能力照会と永続要求照会を提供します。既定では無効です。実providerの起動と、停止・成果の確認済み証拠はまだ有効にしていません。

![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20%7C%20macOS-lightgrey)
![License](https://img.shields.io/badge/license-MIT-green)
![Rust](https://img.shields.io/badge/rust-1.100.1-blue)

https://github.com/user-attachments/assets/5b330094-9609-40ec-b059-c3dae964684f

*20 秒でわかる many-ai-cli · 日本語・音楽あり · 画面はデモ用の再現です。*

<details>
<summary>動画のクレジット</summary>

音楽: [Happy Beats & Business Moves Vol. 1](https://ende.app/en/song/12866-happy-beats-business-moves-vol-1) — Sascha Ende、[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)。20 秒への短縮、音量調整、フェード、効果音の追加を行っています。効果音: Kenney、CC0。制作: [brag](https://github.com/latent-spaces/brag) / Hyperframes。

</details>

<details>
<summary>承認操作のデモを見る</summary>

![many-ai-cli デモ: 指揮者 AI が子 AI を 2 本立ち上げていいか聞き、承認すると子が動き、1 本が質問で止まり、1 クリックで答えると 2 本とも完了報告を出す](https://raw.githubusercontent.com/ishizakahiroshi/many-ai-cli/main/assets/demo-approval.gif)

</details>

**7 つの AI コーディング CLI を 1 画面に。契約を増やせるものは増やす。** `Claude Code` / `Codex CLI` / `GitHub Copilot CLI` / `Cursor Agent CLI` / `Grok Build CLI` / `opencode` / `Command Code` を並列実行できます。`many-ai-cli` は各 CLI を PTY でラップし、承認待ち・タスク完了・エラーで止まった瞬間をデスクトップ／スマホへ知らせます。積んだ契約の残量は、同じ 設定 → Usageに出ます。

[English README](README.md) · [README tiếng Việt](README.vi.md)

---

## 概要

複数のターミナルで AI コーディング CLI を並列実行していると、どのセッションが止まっているか気づけず、ターミナルを何度も見にいくことになります。`many-ai-cli` は各 CLI を PTY でラップし、承認待ち・タスク完了・エラーを検出した瞬間にデスクトップ／スマホへ通知します。さらにブラウザの Hub UI で承認操作・進捗監視を一元的に行えます。CLI 本体の機能はそのままで、通知と承認 GUI を追加する設計です。

> **v0.9.0 から更新する場合:** v0.10.0 では配布物の中身が Go 版から Rust 版（`rust/`）に替わります。コマンド名、設定ファイル（`~/.many-ai-cli/config.yaml`）、データの置き場（`~/.many-ai-cli/`）は変わりません。手順は「[0.10（Rust 版）への更新](#010rust-版への更新)」を参照してください。

**承認の自動化が進んでも、この役割は残ります。** Claude Code の auto mode のように危険な操作だけを止める方式が広がると、承認プロンプトの頻度は下がります。ただし止まらなくなるわけではなく、セッションが長く黙って走ったあとに突然 1 回だけ止まる形に変わります。並列運用では、この「たまに止まる」ほうが気づきにくくなります。加えて承認モデルは CLI ごとに異なり、同時に自動化されるわけでもないため、複数ベンダーを並べて使うなら状態を 1 か所へ集める層が必要になります。`many-ai-cli` は承認ボタンを代行する道具ではなく、**止まっている事実を検知して届ける**道具として設計しています。

```
Terminal pane #1              Terminal pane #2
┌────────────────────┐        ┌────────────────────┐
│ many-ai-cli claude  │        │ many-ai-cli codex   │
│  (PTY 素通し)       │        │  (PTY 素通し)       │
└────────┬───────────┘        └────────┬───────────┘
         │ WebSocket                   │ WebSocket
         └─────────────┬───────────────┘
                       ▼
            ┌──────────────────┐
            │ many-ai-cli serve │  http://127.0.0.1:47777
            │  (Hub 常駐)       │
            └────────┬─────────┘
                     │
                     ▼
            ┌──────────────────┐
            │  ブラウザ Hub UI  │
            │  承認ポップオーバー│
            │  セッション一覧  │
            └──────────────────┘
```

各ペインでは対応プロバイダーのいずれか（`claude` / `codex` / `copilot` / `cursor-agent` / `grok` / `opencode` / `command-code`）を実行できます。図では例として2つを示しています。

---

## 対応プロバイダー

`many-ai-cli` は以下の AI コーディング CLI を PTY でラップします（使うものは別途インストールしてください）:

| プロバイダー | サブコマンド | 備考 |
|---|---|---|
| Claude Code | `claude` | Anthropic |
| Codex CLI | `codex` | OpenAI |
| GitHub Copilot CLI | `copilot` | 公式 CLI。OAuth token / PAT / 認証情報は読み取り・保存・代理利用しません |
| Cursor Agent CLI | `cursor-agent` | 公式 CLI。事前にサインインが必要 |
| Grok Build CLI | `grok` | xAI 公式のターミナル型コーディングエージェント。事前にサインインが必要（**SuperGrok** または **X Premium+** のサブスクリプションが必要。base の X Premium では使えません） |
| opencode | `opencode` | コミュニティ CLI。事前にサインインが必要。承認プロンプトのスクレイプではなく、Hub が `opencode.json` の `permission` を書き換えて制御します（通常セッションは `ask` で Hub UI へ、オーケストレーション子セッションは `allow` でバイパス）。元の `opencode.json` はセッション終了時に復元します |
| Command Code | `command-code` | **ターミナルと spawn は対応済み。承認統合は fixture 検証待ち。** セッションは起動し承認モードの選択も各フラグへ対応しますが、承認検出は実機プロンプトの採取と突き合わせがまだで、アクションバーが拾わないときはターミナル側で答えてください。複数サブスクリプションは未対応です。OS 側のエイリアス `cmd` / `cmdc` はサブコマンドに使いません（Windows の cmd.exe と衝突するため） |

**Ollama** は独立したラッパーではありません。`claude` または `codex` のラッパー経由で Ollama のモデルを使います（spawn フォームのモデルピッカーで **Ollama Cloud / Ollama Local** を選ぶと、Hub が Anthropic / OpenAI 互換エンドポイントを Ollama に向けます。「主な機能」の「モデルピッカー + Ollama route 自動切替」参照）。

Gemini CLI は意図的に対象外です。

導入状況一覧（初回画面、および 設定 → AI CLI 連携）では、各 CLI のバージョンを確認し、その場で更新できます。実行するのはボタンを押したときだけで、Hub 起動時や定期実行では走りません。更新は各 provider の「バージョンと更新」設定に書かれたコマンドを実行し、実行前に確認ダイアログで実際のコマンドを見せます。実行中セッションがある CLI は、セッションが終わるまで更新できません。同梱の 7 本は既定の更新コマンドつきですが、Cursor Agent CLI と Command Code だけは既定で更新 OFF です（更新時に再ログインを求められることがあるため）。更新コマンドの変更や、追加した AI での更新の有効化は、設定 → AI CLI 連携 → 編集 → 「バージョンと更新」で行います。この機能が見えるのは Hub 自身が起動した、または `PATH` 上で見つけた CLI だけです。自分でターミナルを開いて動かしている CLI は対象外です。

---

## 主な機能

- **承認パネル統合**: Claude Code / Codex CLI / GitHub Copilot CLI / Cursor Agent CLI / Grok Build CLI / opencode の承認待ちをブラウザ上のアクションバーで処理
- **複数質問の一括承認**: 1つの承認ブロック内の番号付き質問を選択し、まとめて PTY へ送信
- **全部承認**: 机の前にいる間、選んだセッション（または全セッション）の承認の確認に、Hub が「1回だけ許可」を返す。カードの右クリックメニューか、設定 → 承認ボタン機能 →「全部承認（全セッション）」でオンにする。各 AI の確認を飛ばすモード（Claude の bypassPermissions など）と同じ働きで、各社は壊れても困らない環境での利用を勧めている。危険度が high の確認（`rm -rf`・強制 push・`sudo` など）は止まり、承認パネルに残る。Claude Code と Codex では、CLI 自身の記録（transcript）に答えを待つ呼び出しがあるときだけ返し、画面にだけ出ている確認（番号の並び、起動時のフォルダの信頼など）は人が答えるまで待つ。危険度は画面に出ている文字で決めるため、中身を確かめられない確認では危ない操作を見逃すことがある。オンにできるのは、画面が開いているときの画面の操作だけで、セッションの中の AI が持つセッション用の資格はこの切り替えに届かない。ただしこの画面の証明は厳密な壁ではなく、Hub の token を持つ手元のプログラムなら作れる（その token は、もともとどのセッションにも文字を打てる）。開いている画面が 1 分なくなるか、Hub を起動し直すとオフになる。どこかで画面を開いたままにしていると（スマホなど）、席を離れてもオフにならない。「今後は聞かない」の選択肢は選ばない。ACP の provider（Antigravity）は対象外
- **リアルタイム PTY 表示**: xterm.js + WebSocket で CLI 出力を表示
- **チャット / マルチペイン表示**: 会話ログを吹き出し形式で読み、検索・フィルタし、マルチのペインでライブターミナルと並べて表示
- **マルチタブ**: 複数の実行中セッションをグリッドで同時監視
- **Detached Session Grid**: AI / Shell セッションを別ブラウザウィンドウのグリッドビューに切り出す。承認・セッション管理は Hub が引き続き担当
- **タブの別窓表示**: タブ（チャット / Files / Git / Review / 履歴 / 承認 / サブエージェント / マルチ）や作業メモのボタンを右クリックして「別窓で開く」を選ぶと、その画面だけを別ウィンドウに出せる。サブモニターに置いておける。セッションごとの画面は、本体で選んだセッションに追従させるか、固定するかを切り替えられる。ファイルのプレビューも、プレビュー画面の 🗗 かパスのメニューの「別窓で開く」で別ウィンドウに出せ、次に開いたファイルも同じウィンドウに表示される
- **Shell セッション**: PowerShell / bash / sh などの通常シェルを AI セッションと並べて Hub 管理下のセッションとして起動できる。承認 injection・Chat・トークンバーなど AI 固有機能は Shell セッションでは自動的に無効化される
- **Files タブ**: プロジェクトファイルをツリー表示し、Markdown / コードのプレビュー、パスコピー、フォルダ作成、競合検出付き保存、リネーム、移動、空フォルダ削除を実行
- **Git ビュー**: ブランチ履歴、commit 詳細、変更ファイル、diff、fetch、`git pull --ff-only` を checkout なしで実行
- **Commit all**: 明示的な Review 後に working tree 全体を `git add -A` してローカル commit（push は実行しません）
- **軽量オーケストレーション API**: 指揮者セッションが子 AI セッションを spawn し、`~/.many-ai-cli/orchestration/<id>/board.md` を共有、既定で git worktree に隔離して並行作業させる
- **ファイル / 画像添付**: ファイルや画像の paste / D&D からローカル保存し、セッションへパスを inject
- **生ログの参照ショートカット**: セッションの生ログ画面から、フルパスをコピーしたり、保存フォルダを OS のファイルマネージャで開いたりできる
- **音声入力**: ブラウザ内蔵認識でプロンプトを入力
- **PWA + opt-in Web Push**: スマホ・タブレットでは Hub をホーム画面に追加して（後述の「スマホから使う」）、Settings で明示的に有効化した場合だけ承認待ち通知を受け取る。Hub を動かしている PC では毎回 many-ai-cli から開く。その PC で `127.0.0.1` のブックマークやインストールしたアプリから開くと「サインインしていません」と出る（「セキュリティ」の節）
- **作業終了通知**: デスクトップ通知と通知音は、承認待ちだけでなくセッションが作業を終えて入力待ちに戻ったときにも鳴る。セッションカードのベルで個別にミュートでき、Settings で全体を OFF にもできる
- **承認検出パターン profile**: GitHub から同期する公式 trigger phrase と、ユーザー編集用 custom profile を分離
- **サーバ側ユーザー設定**: 音声、通知音、お気に入り、セッション順、spawn 既定、アバター設定を `config.yaml` に保存
- **UI からの新規セッション spawn**（`/api/spawn`）。新規セッションパネルの「最初に渡す指示（任意）」欄に文面を入れておくと、起動直後の CLI へそのまま届く
- **OpenCode を承認なしで起動** — spawn パネルから全許可の OpenCode セッションを起動できる。無人で走る構成になるため、確定前の spawn リスク表示にもその旨が出る
- **古いビルドの警告** — Hub の稼働中に実行ファイルを差し替えると、ダッシュボードが「まだ古いビルドで動いている」と知らせる。修正が効かない理由を探し回らずに済む
- **Workflow の進捗表示** — 完了エージェント数・経過時間・エージェントツリーを Hub 側で算出し、セッションカードと Workflow 画面に表示する。完了時の Web Push は任意で有効化できる
- **モデルピッカー + Ollama route 自動切替**: spawn フォームから Anthropic / OpenAI / Ollama Cloud / Ollama Local のモデルを選択でき、Hub が必要な `ANTHROPIC_*` / `OPENAI_*` 環境変数をセッションごとに自動注入（shell での事前設定不要）。Ollama daemon が別ホストにある場合は `config.yaml` の `ollama.base_url` で接続先を変更可能（Hyper-V ゲストからホストの Ollama を使う手順は [docs/manual_local-llm-hyperv-host.md](docs/manual_local-llm-hyperv-host.md) を参照）
- **作業メモ**: サイドバーのボタンから、次にやることを自分用に書き留められる。メモはプロジェクトごとにまとまり、完了のチェック、その場での編集、メモの本文を最初の指示にした新規セッションの起動ができる。パスのメニューの「作業メモに保存」で、ファイルのパスを 1 回の操作でメモにできる

## 軽量オーケストレーション

`POST /api/sessions/:id/spawn-child` により、指揮者セッションはロール・provider・モデル・初期プロンプト・任意の cwd を指定して子セッションを spawn できます。Hub は `~/.many-ai-cli/orchestration/<orchestration_id>/board.md` を作成し、そのパスを子プロンプトへ注入して、追記される進捗と `## DONE <role> session=<child_id>` マーカーを監視します。

親 cwd が git リポジトリのとき、子セッションは既定で `.many-ai-cli/worktrees/<orchestration_id>/<role>` の独立した git worktree で動作します。Hub は子ブランチを自動 merge しません。指揮者またはユーザーが board とブランチを確認したうえで、何を merge するかを決めます。

Claude Code と Codex の子は、最初の指示を起動時の引数で受け取ります。Hub は中身を読めない画面へ打ち込みません。CLI は起動時の確認（フォルダの信頼・更新のお知らせ）のあいだ指示を持っていて、答えが出たあとに自分で始めます。「オーケストレーション」ボタンで起動した指揮者と、最初の指示付きで起動したセッション（引き継ぎなど）も同じです。それ以外の CLI は、入力欄が出てから Hub が打ち込みます。その前に承認の確認（フォルダの信頼など）が出ていれば、Hub は何も打ち込まず、指示が届いていないことを看板（と指揮者）に知らせます。子のセッションであなたが答えたあと、指揮者が `many-ai-cli orchestrate send` で送り直します。Windows で CLI が `cmd.exe` を通って起動するとき（`cmd.exe` は引数を最初の改行で切ります）と、指示がとても長いときは、`~/.many-ai-cli/tmp` の非公開のファイルに本文を置き、それを指す 1 行を引数にします。このファイルはセッションの終了時に消えます。headless のセッションと同じく、CLI の動作中は、指示をこのマシンのプロセス一覧から読めます。

Claude Code と Codex の子では、spawn 確認ダイアログに **「このフォルダを 〈CLI 名〉 の信頼済みとして登録する」**（既定でチェックあり）が出ます。チェックを入れたまま承認すると、Hub は子を起動する直前に、その CLI が信頼の確認に Yes と答えたときに書くのと同じファイル・同じ対象・同じ形で信頼を記録します。Claude Code は `.claude.json` の `projects` に `hasTrustDialogAccepted: true` の項目を、Codex は `config.toml` に `trust_level = "trusted"` の `[projects.'<フォルダ>']` 表を書きます（subscription profile で動く子は profile 側の設定へ書きます）。これで子は確認を出さずに始まります。記録する対象は CLI と同じく、子のフォルダが属するリポジトリ（git worktree なら元のリポジトリ）で、git の外ならそのフォルダです。そのため、リポジトリの下のフォルダで子を承認すると、リポジトリ全体が信頼済みになります。CLI がそのフォルダの判定に使う項目を既に持っているときと、Codex で、そのフォルダ・リポジトリ・それより上のどれかのフォルダが「信頼しない」と記録されているとき（大文字小文字が違っても）は、何も書きません。書き換えるのは、Claude Code のまだ誰も答えていない項目（`hasTrustDialogAccepted: false`。Claude Code が新しい項目に入れる既定値）だけで、`true` にします。記録する対象がホームフォルダかドライブの根になるときと、子のフォルダがネットワークパス（UNC）のときは、登録しません。これを指定できるのはダイアログでのあなたの承認だけで、AI の spawn 要求からは指定できません。書き込みに失敗しても子は起動し、子のセッションで確認が出ます。チェックを外したときと、ダイアログが出ない起動では、子は信頼の確認で待ちます。待っていることは board（指揮者がいれば指揮者にも）へ 1 回だけ知らせ（信頼の確認以外の起動画面で待つときも同じです）、子のセッションで答えればすぐ指示が始まります。それまで Hub は子へ何も打ち込みません。`many-ai-cli orchestrate send` は打ち込まずにエラーを返し、待っている時間は子の timeout に数えません。

起動した後も、子が承認の画面を出している間は、Hub は子へ何も打ち込みません。そのとき打ち込んだ文字は、あなたの代わりに承認へ答えてしまうためです。`many-ai-cli orchestrate send` は打ち込まずにエラー（`session_waiting_approval`）を返し、指揮者はあなたが答えた後に送り直します。

指揮者は `many-ai-cli orchestrate close --role <role> [--id <child session id>]` で、自分の子だけを作業中でも閉じられます（`--id` を省略すると、そのロールの最新の子を閉じます）。ダッシュボードの ✕ と同じ経路で子の枠を解放し、指揮者が閉じたことと閉じる前の状態を board に記録します。

子の権限は 3 段あり、起動要求の `permission_preset`（および spawn 確認ダイアログ）で選びます。`attended` は Hub が何も足さないので、子の承認プロンプトは Hub の承認パネルへ来てあなたが答えます。`bounded` は聞きませんが、許可した操作しか通しません（Claude は `--permission-mode dontAsk` + `--allowedTools`、Codex は `--ask-for-approval never --sandbox workspace-write`、Copilot は `--allow-tool` の列挙（Copilot には自動拒否が無いので、列挙外の tool は従来どおり確認プロンプトになり、それは承認パネルへ届きます））。`full` は全許可です。許可の一覧だけでは、許可したコマンドが中で動かすもの（子が書き換えたテストや package の script、Git の hook）までは縛れないため、`bounded` の内蔵許可一覧は、子のコマンドが sandbox の中で動くかどうかで変わります。macOS・Linux・WSL2 では、`bounded` の Claude の子はシェルのコマンドを Claude Code の sandbox の中で動かします。コマンドが書けるのは子の作業フォルダの中だけで、ネットワークにも出られません。Go のビルドはそのセッション専用のビルドキャッシュを使います。一覧は、読み取り・編集・`go test` / `go vet` / `gofmt` / `bun run check`・`git status` / `git diff` / `git log` / `git add` / `git commit -m` です（コミットのメッセージはコマンドラインの `-m` か `-am` だけで渡し、`git add` / `git commit` に `--pathspec-from-file` は使えません）。Claude Code は repo 側の sandbox の一覧をセッションの一覧に足し合わせるため、作業フォルダから Git の root までにある `.claude/settings.json` か `.claude/settings.local.json` が sandbox を広げている（`sandbox.excludedCommands`、または `sandbox.filesystem`・`sandbox.network` の `allow…` の項目がある）ときは、`bounded` の Claude の子を起動せず、理由を出します。別の段を選ぶか、その設定を外してください。Linux と WSL2 の sandbox には bubblewrap と socat が要り、無ければ Claude Code は sandbox なしで動かさずに子の起動を断ります。ネットワークや作業フォルダの外のキャッシュを使うテストは、sandbox の中では失敗します。sandbox の無い環境（ネイティブの Windows の Claude と、Copilot）では、一覧は読み取りと編集だけになり（Claude には `git add` / `git commit -m` も残ります。Copilot は `git add` と `git commit` を毎回承認パネルで聞きます）、子の Git のコマンドは repo の hook を動かしません。Claude は `git status` / `git diff` / `git log` の読み取りだけの形は今までどおり動かせ、Copilot はそれ以外を承認パネルで聞きます。どの環境でも、Claude のファイルの道具（Write・Edit）は作業フォルダの中だけに書きます。`bounded` の Codex の子は、作業フォルダの外のファイル（Hub の置き場を含む）を読めます。sandbox がネットワークを止めるので、読んだ値で Hub に問い合わせることはできません。`git push` / `git reset` / `git clean` / `rm` は意図的に入れていません（`orchestration.bounded_allowed_tools` に provider ごとの一覧を書けば内蔵の一覧の代わりになります。一覧が空でなければ、Claude には sandbox とファイルの道具の制限がそのまま付きます）。無人の子（指揮者の `orchestrate spawn` と relay の子）は、要求に段の指定が無ければ `orchestration.child_permission_default` に従います。この既定は今のところ `full` で、`bounded` にすると無人の子が範囲を限った段で動きます。Grok・Cursor Agent・OpenCode には範囲を限って無人で動かす設定が無いため（OpenCode の無人の動かし方 `--auto` は、deny 規則に無いコマンドを何でも動かします）、`bounded` を選んでも全許可で起動し、確認ダイアログにその旨が出ます。

セッションは端末を持たずに動かすこともできます。`execution_mode` は `interactive`（PTY 上で CLI の TUI を起動する＝既定）、`headless`（CLI 自身の非対話モード。`claude -p` / `grok -p` / `cursor-agent -p` / `opencode run` / `copilot -p` / `command-code -p`）、`auto`（誰も見ていない起動で、その CLI が対応していれば headless、そうでなければ対話）の 3 つです。headless のセッションは最初の指示を起動時に受け取り、入力欄を持たず（CLI が起動直後に stdin を閉じるため）、プロセスの終了で完了します（終了コード 0 が完了、それ以外は失敗）。`claude-stream-json` の形式（同梱の Claude の定義）では、最後の result が失敗を報告した実行も、終了コード 0 でも失敗として扱います。止めるときはカードを閉じます（プロセスツリーごと終了します）。**非対話モードを持たない CLI へ `headless` を明示した起動はエラー**で、黙って対話へ倒して「誰も打たないまま待ち続けるセッション」を作ることはしません。**Codex は対象外です**（`codex exec` は無人の Codex の子に必ず付く承認フラグを受け付けないため、定義を書いても必ず起動に失敗します）。print モードを持つ他の CLI は、ビルドし直さずに、`many-ai-cli provider add` の `--headless-arg` で登録するか、`config.yaml` の `custom_providers:` に `headless:` を書くだけで無人の worker にできます（[独自の AI CLI を足す](#独自の-ai-cli-を足す上級者向け)参照）。

```yaml
custom_providers:
  - id: my-cli
    command: my-cli
    headless:
      args: ["--print", "--output-format", "text"]  # print モードを選ぶフラグ
      format: text        # "text" = 出力をそのまま見せ、終了コードで結果を決める
      prompt_via: arg     # "arg"（args の直後の位置引数）か "stdin"
```

モデル・effort・権限のフラグはここには書きません。対話の起動とまったく同じコードが後ろへ足すので、2 つのモードで食い違いません。

子は画面からも立てられます。AI セッションのカードにある 🌱 ボタンで派生ダイアログが開くので、種別に「子」を選び、役割・CLI・subscription profile・モデル・effort・実行モード・権限の段を選んで、最初の指示を直してから起動します。この経路で立てた子には**確認ダイアログが出ません**（ボタンを押したことがそのまま承認です）。権限は `attended` なので、子の承認プロンプトは自分で立てた普通のセッションと同じく Hub の承認パネルへ来ます。深さと本数の上限は指揮者からの spawn とまったく同じに効きます。ダイアログにはその子が実際に持つ権限が出るので、CLI や段を切り替えると何が変わるかを起動前に読めます。**「この役割では次回もこの段を使う」**にチェックを入れると、選んだ段がその役割に記憶されます。次に同じ役割を選んだときは派生ダイアログがその段で開き、AI がその役割の子を要求したときは確認ダイアログがその段で開きます。記憶を書けるのはこのチェックボックスだけで（AI の spawn 要求からは書けません）、外せばその役割の記憶は消えます。同じダイアログのもう 1 つの種別「引き継ぎ」は[セッション引き継ぎ記録（handoff）](#セッション引き継ぎ記録handoff)節にあります。

既知の制約: 意図的に軽量な仕組みです。board の変更は 2 秒ポーリングで検知され、通知は `orchestration.board_notify_mode` に従います（既定はバッジのみの `soft-notify`、セッションが空くまで待たせるのは `queue-until-idle`、即時 Enter 付き inject は `interrupt`）。子セッションは自走のため既定で全許可バイパスします（`orchestration.child_full_bypass`、既定 `true`）。具体的には codex の子が `--sandbox danger-full-access --ask-for-approval never` で、それ以外は各 CLI の全許可指定に変換されて起動します。指揮者からの spawn は人間の確認を待ちます（`orchestration.spawn_confirm_mode`、既定 `on`）が、relay の子は、承認した relay の中ではこの確認を通りません（下の relay の節）。`child_full_bypass` を `false` にすると高リスク権限の自動確認は避けられますが、relay の子は答える人のいない承認プロンプトで止まります。完了判定は子が `## DONE <role> session=<child_id>` を書き込むことに依存し、job DAG・retry キュー・自動 merge はありません。

spawn の確認には、子が動く場所が出ます（新しい worktree とその元のリポジトリ、またはフォルダのままとその理由（worktree を切っている・Git のリポジトリでない・同じ木を求められた））。指揮者は `--cwd` で自分のフォルダの外を求められます。確認には要求が実際に指すフォルダが出て、承認すればそこで起動するので、home で動く指揮者もプロジェクトのフォルダに子を作れます。承認しても、資格や道具の設定のフォルダ（`.ssh`・`.claude`・`.aws`・ブラウザのプロファイル・gcloud など）とその上のフォルダ、home そのもの、ドライブの直下、ネットワークやデバイスのパス、home やドライブの直下にあるリポジトリからの worktree は断ります。確認を出さない設定では、子は親のフォルダの中だけで動きます。全許可・bypass・headless の子の承認は、token で開いた画面からしかできません（[セキュリティ](#セキュリティ)）。それ以外では確認が待ったままになります。

### Orchestration relay loop

relay loop は 1 つの plan を implementation → review → fix の順で、C を 1 件ずつ Hub の管理下で進めます。指揮者 AI が子セッションの spawn や review の判定をするのではなく、Hub が子の進捗・review ファイル・verdict を読み、次の指示または停止を決めます。

入口は 2 つです。

- 指揮者 CLI: `many-ai-cli orchestrate relay --plan docs/local/plan_example.md`（role mapping が無いときは `--impl provider[/model][@effort]` と `--review provider[/model][@effort]` を渡す。`--strong provider[/model][@effort]` は任意）。`@effort` は子の思考の深さで省略可。`--execution-mode` と `--permission`（権限の段）は全 role 共通で 1 つ。子 1 つだけを起こす `many-ai-cli orchestrate spawn` には `--effort` / `--execution-mode` / `--permission` がある。受理値は `--help` が正典。画面なしの Claude の子の払い方はプランのログインが既定で、`--billing-mode api-key --billing-profile <id> --max-budget-usd <金額>` を付けたその 1 回だけ API キーの課金を求められる。API キーの課金は、本人だけが読める `~/.many-ai-cli/headless-billing.json` に利用者が設定を作ったときだけ使える。設定ごとに、取り出し方（「キーを取り出すいつものコマンド」）と、1 回の実行で使ってよい金額の上限（`max_budget_usd`。必須）を書く。Hub はそのコマンドを実行せず、キーも保存しない。実行ごとの金額は 0 より大きく、その上限以下でなければならず、Claude Code に `--max-budget-usd` として渡すので、CLI がその金額で止める（CLI の見込みで止めるため、少し超えることがある）。この求めは確認の設定にかかわらず、必ず起動確認の画面で承認を待ち、承認には画面の操作の証明（署名付きの cookie と同じ画面からの送信であることを示すヘッダー）が要る。Hub token だけの承認は断る。ただしこの証明は厳密な壁ではなく、Hub token を持つ手元のプログラムなら同じ証明を作れるので、使う金額を限るのは、利用者が書いた設定があるときだけキーの課金ができることと、そこに書いた上限である。この上限は 1 回の実行ごとの金額で、合計の金額ではない。Hub token を持つプログラムは、上限までの実行を何度でも起動できる。プランのログインの実行（環境と利用者自身の Claude の設定の `env` から決まる `ANTHROPIC_BASE_URL` が、無いか空のもの）は API キーを使わない。環境に空でない `ANTHROPIC_API_KEY` があればその実行の環境から外し、その実行だけの `--settings` で毎回 `apiKeyHelper` と `env.ANTHROPIC_API_KEY` を空にするので、利用者やプロジェクトの Claude の設定にあるキーは使われない（利用者の設定ファイルは書き換えない。管理ポリシーの設定は `--settings` より強く、打ち消せない）。プランにログインせず API キーだけで画面なしの子を使っていた人は、プランにログインするか、設定を作って実行ごとに API キーの課金を承認する。relay の子は API キーの課金を使えない。その実行の引数に別の `--settings` が既にあるプランのログインの実行は、起動前に止まり、カードに理由が出る。環境、続いて利用者自身の Claude の設定（`CLAUDE_CONFIG_DIR` か `~/.claude` の `settings.json`、その次に `settings.local.json`。後から書いた空の値も上書きとして数える）の順に見て、最後に空でない `ANTHROPIC_BASE_URL` が残る実行（ローカルのモデルへの経路や利用者自身のゲートウェイ）は、キーも設定も今までどおり。読めない利用者の設定は、ゲートウェイが無いものとして扱う。プロジェクトの `.claude/settings.json`・`.claude/settings.local.json` にだけ書いたゲートウェイは数えない（リポジトリにはだれでも書けるため）ので、その実行のキーは外れる。ゲートウェイは環境か利用者自身の Claude の設定に書く。
- `orchestrate` のサブコマンドは `spawn` / `send` / `close` / `relay` の 4 つ。名前を間違えると使える名前を並べて返す。
- Hub UI: 指揮者セッションカードまたは orchestration dashboard の relay dialog を開く。役割表で CLI・モデル・subscription profile・権限の段を役割ごとに選べ、次の relay まで記憶される。

指揮者が `orchestrate relay` で始める relay は、始める前に 1 回確認が出ます。確認には役割ごとの CLI・権限の段・フォルダが並び、全許可には危険の印が付きます。拒否するか、10 分答えなければ何も始まらず、看板のカードと枠は元に戻ります。承認したあとは、承認した範囲の中で、子が確認なしで起動します。Hub を起動し直したあとに再開するときは、もう一度確認が出ます。Hub UI から始める relay は聞きません。

既定では専用 git worktree を作り、branch `many-ai-cli/relay/<orchestration_id>` で動かします。各 C の commit はその branch に積まれます。Hub は自動 merge しないので、branch を確認してから利用者の branch へ自分で merge してください。1 つの親から複数 relay を走らせられますが、自動生成の上限 `orchestration.max_children_per_parent` が適用されます（初期値10、通常の relay なら5本分。設定画面で1〜256に変更可能）。個別に人が承認した子や画面から直接起動した子は、自動生成の上限や全体セッション枠とは独立して、親ごとに256まで起動できます。枠には開いたままの子（完了済みで未終了の子を含む）と起動予約を数えます。ただし、画面なし（headless）で完了した子は、最後の進みを見せるためにカードを残しますが、プロセスは終わっているので枠には数えません（失敗・切断で終わった headless の子は、閉じるまで数えます）。既存の保存済み設定値は維持します。2 本の relay が同じファイルを編集した場合、その競合は merge 時に解決します。

通常は cheap な implementation model と、任意の strong implementation model の二段構えです。既定では review に 2 回続けて失敗した C、または plan の C に `[strong]` を付けた C を、空き枠があれば strong role へ渡します。2 本を同時に strong へ上げる想定なら上限 6 以上を用意してください。`--same-tree` は明示的な例外で、子が利用者の working tree を直接編集するため、同じ tree を別の AI や利用者が並行編集してはいけません。

relay の役割も headless で回せます。この経路は「1 指示 = 1 プロセス」で、Hub がその指示を初期プロンプトに持つ worker を立て、プロセスの終了がその指示の完了を意味し、次の指示はまた新しい worker を立てます。`## DONE <role>` 行は必須ではなくなり（終了が代わりになります）、review の `verdict:` 行は relay が判断に使うので今までどおり必要です。対話の worker が起動時に 1 度だけ受け取っていた常設の前提は、指示のたびに一緒に渡します。役割が実行モードを指定しないときの既定は `orchestration.relay_execution_mode`（`auto` / `interactive` / `headless`、未設定＝対話）で、1 回だけ変えるなら `--execution-mode` です。非対話モードが無い CLI の役割は relay の開始時に弾かれ、黙って対話で立つことはありません。Hub を再起動すると headless の worker には再接続できないので、その relay は `hub_restart` で止まります（再開可能な停止理由なので、resume すると新しい worker が git の履歴から続きを引き継ぎます）。

停止理由は round 上限、timeout、verdict / review file の欠落、blocked verdict、子の終了、Stop ボタンです。Hub 再起動後は `relay.json` から状態を復元し、再開可能な停止理由なら resume できます。完了・停止は relay 通知になります。作業ファイルは `~/.many-ai-cli/orchestration/<orchestration_id>/` 配下の `board.md`、`child-<id>.md`、`review-c<k>-r<r>.md`、`relay.json` です。これは一般的な job DAG ではなく、1 つの plan の C を順番に処理する軽量な sequential runner です。
- **統合ランチャー（Windows / Linux / macOS）**: `many-ai-cli-launcher` で接続プロファイルから Hub へ接続し既定ブラウザで操作。SSH `serve` / `tunnel` プロファイルは全 OS、WSL プロファイルは Windows で WSL 内に Hub を起動
- **SSH によるリモートサーバー運用**: Linux バイナリと SSH リモート接続は v0.10.0 の対象。公式 Docker image・コンテナビルド・自動更新は v0.10.0 ではサポート対象外
- **クリーン transcript 生成**: 人間が読める `.txt` を自動生成し、`log-clean` で手動再生成も可能
- **言語切替**（英語 / 日本語 / ベトナム語）
- **ローカル限定**: Hub は `127.0.0.1` のみに bind。`many-ai-cli` 自身はテレメトリを送信しません
- **リモートアクセス保護**: 設定の「リモートアクセス保護」から、token と認証 cookie を一括再生成する**全アクセス失効**（紛失時のキルスイッチ）、Hub 自身が開いた画面とこの PC の many-ai-cli のコマンド・launcher 以外のすべての接続に求める**任意 PIN**（既定 OFF・ロックアウト付き。socat やリバースプロキシなどの中継を通しても外れない）、**新規デバイスの接続と、PIN の連続ミスでロックがかかったときの通知**が使えます
  - PIN の期限切れ・ログアウトでは、その PIN セッションを使う遠隔画面を切断します。PIN の変更・有効化・解除では既存の遠隔画面を切断するため、接続し直して必要な認証を行ってください。実行中の AI・端末セッションとローカル画面は維持します。Hub が受理済みの入力は完了を待ってから画面を閉じ、失効後の新しい入力と画面データの送信を拒否します。
- **1 つの CLI に複数のサブスクリプション**: 7 つの CLI を 1 つの Hub に。Claude / Codex / Grok / opencode は契約を足して同時に使えます。設定 → Usageには Claude / Codex / Grok のプロファイル別残量が出ます（下記参照）

## 1 つの CLI に複数のサブスクリプション

7 つの AI コーディング CLI が 1 つのダッシュボードを共有します。そのうち 4 つ — Claude Code / Codex CLI / Grok Build CLI / opencode — は、同じ CLI の契約を複数付けて、セッションごとに使い分けられます。Copilot と Cursor はログイン 1 つのままです（認証の置き場が環境変数で移りません）。公式 CLI の「既定の記憶」は今も 1 ログインで、Hub がセッションごとに設定ディレクトリを指します。

**これは API キーのルーターではありません。** 従量課金の API キーを束ねて安く回すためのものではなく、既に払っている月額契約の枠へ、既に走らせているセッションを割り振るための機能です。**プランの利用上限を回避する手段でもありません。** 同じベンダーのアカウントを複数積んで使う前に、「セキュリティ」節の注意書きを読んでください。

**残量**はその掛け算の内訳であって、単独の機能ではありません。設定 → Usageにプロファイルが並び、Claude（5h / 7d）/ Codex / Grok は数字が出ます。Copilot / Cursor / OpenCode はベンダーページへのリンクのままです。とくに Cursor Agent CLI は残量を返すローカルファイルもコマンドも無く（Free tier で確認済み）、検知できません。数字は Usage を開いたときに読み、定期ポーリングはしません。Claude は走行中の報告が無いとき、1 ターンの probe で取りにいきます。ログインを確認できないプロファイルでは、最後に取得できた値を、最新ではない旨と取得時刻を添えて表示します。

**仕組み**: 対応 CLI はどれも、設定ディレクトリを環境変数で選びます。`many-ai-cli` は profile ごとに `~/.many-ai-cli/subscriptions/<provider>/<dir>` を作り（フォルダ名は ID と別の `p1` `p2` … の短い名前。CLI によってはこの中に長さ制限のあるソケットのパスを作るため。これより前に足した profile は ID のままのフォルダを使い続けます）、セッション起動時にその変数を渡すだけです。ログインは公式 CLI が行い、認証情報はそのディレクトリの中で公式 CLI が持ちます。プロフィール管理では公式 CLI のログインファイルを同期対象から除いています。`config.yaml` のプロフィール欄に入るのは profile の ID・表示名・フォルダ名・プラン名・有効フラグと、後述の手書き専用の項目（`profile_dir` / `settings_sync` / `profile_owned_keys` / `default_wins_keys`）だけです。

| プロバイダー | 使う環境変数 | 対応 |
|---|---|---|
| Claude Code | `CLAUDE_CONFIG_DIR` | 対応 |
| Codex CLI | `CODEX_HOME` | 対応 |
| Grok Build CLI | `GROK_HOME` | 対応 |
| opencode | `XDG_DATA_HOME`（OpenCode 2 は `XDG_CONFIG_HOME`・`OPENCODE_CONFIG_DIR`・`XDG_STATE_HOME` も） | 対応（下記の注記あり） |
| GitHub Copilot CLI | — | **未対応**: token が OS の資格情報ストアにあり、`COPILOT_HOME` は設定は移せてもログインは移せません |
| Cursor Agent CLI | — | **未対応**: token が `~/.cursor/cli-config.json` にあり、これを移す環境変数がありません |
| Command Code | — | **未対応**: profile ディレクトリの配線が無く、残量の読み取りもありません |
| あなたが足した AI CLI | あなたが入れた環境変数 | 入れれば対応（下を参照） |

**あなたが足した AI CLI。** アカウントを複数使ってよいかは会社や契約ごとに違うので、自分で登録した CLI はあなたが決めます。**設定 → AI CLI 連携** で、その CLI の設定フォルダを切り替える環境変数を **設定フォルダの環境変数** に入れてください（定義ファイルでは `launch.config_dir_env`）。入れると **サブスクリプション** にその CLI が並び、複数のアカウントはあなたの責任で使う、という注意が出ます。仕組みは同梱の CLI と同じで、切り替えるのはフォルダだけ、ログインの情報は読みも写しもしません。違いは 3 つです。新しい契約にあなたの設定は写しません。**ログイン** は CLI をそのまま（定義に `login.args` があればそれを付けて）起動するので、その中でログインしてください。many-ai-cli はその CLI のログイン状態を調べるコマンドを知らないので **確認** はありません。アカウントが分かれるのは、ログインそのものがそのフォルダに保存される CLI だけです。ログインを OS の資格情報置き場に持つ CLI は、どの変数を入れても 1 つのアカウントのままなので、先にその CLI の資料で確かめてください。その CLI にそういう環境変数が無ければ空のままにします。Hub 自身が使う変数（`PATH`・`HOME`・`USERPROFILE` など）は断ります。

**使い方**

1. 設定 →**サブスクリプション**→ 表示名を入れて**追加**。この時点では空のディレクトリができるだけで、まだ何もログインしていません
2. **ログイン**を押します。使い捨てのセッションが開き、そのディレクトリを指定した状態で公式 CLI 自身のログインコマンド（`claude auth login` / `codex login` など）が走ります。あとは公式のログイン手順どおりに進めてください
3. **確認**を押すとログイン済みかどうかが分かります。CLI がプラン名を返す場合はそれも表示します。アカウントのメールアドレスは取得も表示もしません
4. profile が 2 件以上ある provider では、起動フォームに**サブスクリプション**の選択欄が出ます。先頭の `CLI 既定のログイン` は従来どおりの挙動で、`自動` は有効な profile を順番に使います（セッションには「自動」ではなく**実際に選ばれた profile の ID** が記録されます）

**profile が切り替えるもの**: Claude Code / Codex / Grok では、この環境変数が CLI の**設定ディレクトリ全体**を切り替えます。ログインだけでなく、その CLI の設定・グローバル指示ファイル・スキル・コマンド・会話履歴も profile ごとに分かれます。opencode だけは例外です。OpenCode 1 では認証と会話の置き場だけが移り、設定やスキルは共有のままです。OpenCode 2 では、それに加えて profile の中に自分の設定と状態のフォルダ（profile の中の `config` と `state`。OpenCode 2 は `OPENCODE_CONFIG_DIR` があると設定をそちらから読むので、この変数も同じ `config/opencode` に向けます。自分の環境でこの変数を入れていても、profile どうしで共有しません）と、自分の背景のサーバーの口を持ちます。口は Hub が 1 度だけ、28895 から順に profile ごとに 1 つ割り当てるので、profile のセッションと自分で起動した OpenCode が同じ口を取り合いません。Hub でモデルを選んだ OpenCode 2 の対話のセッションは、背景のサーバーの代わりに `--standalone`（そのセッションの設定を読む、そのセッションだけのサーバー）で起動します。すでに動いている背景のサーバーは立てたときの設定のままなので、こうすることで、選んだモデルと下の「**自分の skill と全体の指示を渡さない**」がそのセッションに確実に効きます。モデルを選ばないセッションは今までどおり背景のサーバーを使います（下の「渡さない」を入れた profile を除く）。あなたの `~/.config/opencode` は profile へ写しません。OpenCode 1 と 2 のどちらとして扱うかは `opencode --version` で決め、版を読めないときは OpenCode 1 として扱います。

**自分の skill と指示をモデルへ渡さない（OpenCode）**: OpenCode は `~/.agents/skills`・`~/.claude/skills` と、作業のフォルダから上の `.agents`・`.claude` から skill を探し、Claude Code の全体の `CLAUDE.md` も読み、skill の名前と説明をモデルへ送ります。設定 →**サブスクリプション**の OpenCode の各 profile に「**自分の skill と全体の指示を渡さない**」の切り替えがあり、新しく作る profile では入った状態、前からある profile では切れた状態です。入れた profile のセッションは、OpenCode 2 を `OPENCODE_DISABLE_CLAUDE_CODE=1` と、すべての skill を隠す決まりを `OPENCODE_CONFIG_CONTENT` の後ろに足した状態で起動します（その変数に入れてあるあなたの JSON は残します）。作業のフォルダの `AGENTS.md`・`CLAUDE.md` と、Hub の承認の決まりは読まれます。入れた profile のセッション（対話も画面なしも）は `--standalone`（そのセッションだけのサーバー）でも起動するので、切り替える前から開いている別のセッションが立てた背景のサーバーにはつながりません。切り替えると、その profile の背景のサーバーを次の起動の前に止め直します（`opencode service stop`）。切り替える前から開いているセッションは、閉じるまで前の設定のままです。入れた profile は、OpenCode 1・版を読めないとき・`OPENCODE_CONFIG_CONTENT` が JSON のオブジェクトでないときは、渡してしまう代わりに起動しません。

**新しいプロフィールに引き継ぐ設定**　Claude・Codex・Grok は既定の設定ファイルから対応する項目だけを引き継ぎます。ルールファイル、スキル、コマンド、プロンプトは後述の方法で共有します。

- **名前と値を確認できる設定だけを同期します。** 対応モデルの選択、Claude のテーマと返答の言語、Codex の承認方針などが対象です。返答の言語（`language`）は、`Japanese` や `pt-BR` のような短い言語名のときだけ引き継ぎます。MCP サーバー、HTTP ヘッダー、環境変数、鍵を取得するコマンド、独自フック、信頼するフォルダはプロフィールごとに設定してください。旧版では、これらに直書きした鍵も複製される場合がありました。既存プロフィールは個別に確認し、意図しないアカウントと共有された鍵は発行元で更新してください。
- 設定ファイルは値を解析してから同期します。既定ファイルに書いたコメントは同期の対象外です。
- 既定の権限制限、サンドボックス設定、環境変数の指定などは自動では引き継ぎません。足りないプロフィールは「安全設定が未設定」と表示し、**普段の設定から写す**を押すと、写す項目の名前（値は出しません）を確認してから写します。揃うまでセッションは起動しません。**ログイン**はこの確認の対象外です。あとから既定側を変えた場合も同じ表示になり、同じボタンで合わせ直せます。`settings_sync: false` の場合も、起動前にこの確認が入ります。
- `~/.many-ai-cli/config.yaml` の `settings_sync: false` は、初回だけ同じ基準で設定を取り込み、以後の同期を止めます。`profile_owned_keys` は対応項目をプロフィール側で管理する指定、`default_wins_keys` は対応項目を既定側に合わせる指定です。どちらも同期できる項目の範囲内で効きます。画面でプロフィールを編集しても、これらの手書き設定は保持されます。

  ```yaml
  subscriptions:
    claude:
      - id: work
        name: 仕事用
        profile_owned_keys: [effortLevel]
        default_wins_keys: [theme]
      - id: personal
        name: 個人用
        settings_sync: false
  ```

- Claude のブラウザ設定2項目は、プロフィールに状態ファイルがない場合に初期値を取り込みます。Grok の信頼するフォルダはプロフィールごとの設定です。
- **フォルダはリンク**（Windows では junction）で繋ぐので、あとからスキルを 1 つ足せば全 profile に届きます。ファイルはコピーです（CLI 自身が書き換えるため、リンクにすると profile の編集が既定側へ逆流します）
- **ただし rule ファイルだけは例外です**: 既定側の `CLAUDE.md`（Codex / Grok は `AGENTS.md`）自体が symlink のときは、profile 側もコピーではなく同じ実体へのリンクにします。既定側を編集すれば再 seed なしで全 profile に届きます。リンクを張れない環境（Windows で開発者モード未設定など）ではコピーへ自動でフォールバックし、`many-ai-cli doctor` が知らせます。profile ごとに rule を変えたい場合はリンクを消して実ファイルに置き換えれば、そのまま上書きされずに残ります
- **認証ファイルは運びません。** `.credentials.json` や `auth.json` は対象外です。Claude の `.claude.json` はアカウント識別と好みが同居しているため、ファイルごとではなく名指しした 2 キー（ブラウザ操作の既定）だけを移します <!-- secrets-scan: allow .credentials.json -->
- 書き込み先は `~/.many-ai-cli/subscriptions/` の中だけで、あなたの `~/.claude` / `~/.codex` / `~/.grok` は読むだけです。`many-ai-cli uninstall` で全部消えます。例外は子セッションのフォルダの信頼だけです（[軽量オーケストレーション](#軽量オーケストレーション)）。「このフォルダを 〈CLI 名〉 の信頼済みとして登録する」にチェックを入れて子を承認すると、その CLI 自身の設定ファイル（既定のログインなら `~/.claude.json` か `~/.codex/config.toml`、profile ならその profile 側のファイル）に 1 項目書きます。既定のログインのファイルに書いた項目は `many-ai-cli uninstall` では消えません（書き込みの途中で止まって `.claude.json` の隣に残った一時ファイルは、Hub の次の起動で回収します）
- 上記の設定ファイル以外は、あとから既定側を変えた分を自動では追いません。`many-ai-cli doctor` が「既定にあって profile に無いもの」を教え、同期する設定ファイルについては既定と食い違う鍵の名前を教えます（値は出しません）

**ブラウザ連携も設定ディレクトリに付いてきます**: Claude in Chrome は有効化の状態を設定ディレクトリの中に持ちます。この「既定で有効にするか」の設定は上記の持ち込みの対象なので新しい profile にも引き継がれますが、実際にブラウザと繋がるかは別の話です。有効化のときに書かれる native messaging host の登録は Windows ユーザー単位で 1 枠しかなく、Chrome の全ブラウザプロファイルと Edge がそれを共有します。そのため最後に有効化した設定ディレクトリだけがブラウザと繋がり、別の profile で有効化すると枠が増えるのではなく移動します。加えて、ブラウザ拡張がセッションと同じ Claude アカウントでログインしている必要があります。結果として、ブラウザを持てる設定ディレクトリは同時に 1 つだけで、2 アカウントの並行利用はできません。Hub は登録先を読み取って照合します。登録の変更は Claude Code が行います。

**切り替え後に Chrome が使えないとき** は、同じ profile の端末で `/chrome` を開き、拡張のアカウントと接続状態を確認してください。Windows・macOS・Linux の Chrome の登録先が違う、見つからない、または判定できない場合、Hub はセッションに案内を表示します。`many-ai-cli doctor` でも確認できます。登録先の一致だけでは接続を保証できません。

会話 ID が分かる待機中のセッションでは「Chrome 付きで開き直す」を押すと、同じ profile と作業フォルダで会話の続きを開きます。元のセッションは残り、以後の履歴は分かれます。ボタンが出ない場合や同じ履歴に追記したい場合は、作業を終えて元の Claude Code を終了し、同じ設定ディレクトリと作業フォルダで `claude --chrome --resume` を実行して会話を選びます。別の profile の連携が切り替わる場合があります。拡張が見つからなければ Chrome を再起動し、`/chrome` で再接続してください。

`XDG_DATA_HOME`（OpenCode 2 では `XDG_CONFIG_HOME`・`XDG_STATE_HOME` も）は opencode 専用ではなく汎用の変数なので、**そのセッションの中で**エージェントが実行する他の XDG 対応ツールも profile ディレクトリ配下を読み書きします。利用者のシェルには影響しません。opencode に専用の変数ができたら、そちらへ切り替えます。

**profile の削除**は `many-ai-cli` の登録解除だけを行い、公式 CLI の認証は残します。認証も消すかどうかは別の明示的な確認になっており、`profile_dir` で自分で指定した外部ディレクトリには適用されません。

この欄を一度も開かなければ、動作は今までと変わりません。セッションは従来と 1 バイトも変わらない環境で起動します。

---

## 独自の AI CLI を足す（上級者向け）

[同梱の 7 本](#対応プロバイダー)のほかに、自分の AI CLI を登録できます。方法は 2 つです。AI に頼んで `many-ai-cli provider add` で足してもらうか、Hub の画面から自分で足します。

**AI に頼んで足す。** many-ai-cli のセッションで、足したい CLI を AI に伝えます。AI は `many-ai-cli provider add --help` を読み、その CLI 自身のフラグと利用規約を調べ、調べた内容をあなたに見せてから登録します。コマンドは 4 つです。

```
many-ai-cli provider add --id my-agent --command <ホームフォルダ>/bin/my-agent-wrapper --label "My Agent" \
  --arg --interactive --headless-arg -p --approval-option "Allow once"
many-ai-cli provider add --definition my-agent.json    # 定義ファイルを丸ごと渡す。上のオプションはファイルの値を置き換える
many-ai-cli provider list
many-ai-cli provider test my-agent
many-ai-cli provider remove my-agent
```

`--id` は小文字・数字・`.`・`-`・`_`（同梱の id と `shell`・`common`・`declarations`・`confirmations` は不可。この決まりの前に `confirmations` で登録したものは動きますが、画面からは読み直せません）、`--command` は PATH 上の実行ファイルか絶対パスです（CLI のホームを切り替える小さなラッパースクリプトなどを指定できます）。`--arg` は対話起動の引数（繰り返し可）、`--headless-arg` は非対話モードの引数、`--approval-option` はその CLI が承認プロンプトに出す選択肢の文言を表示のとおりに書いたものです（繰り返し可）。`--definition <ファイル>` は JSON の定義を丸ごと登録します（AI が調べた内容をまとめて渡すにはこれが一番楽です）。`--model`・`--letter`・`--color`・`--usage-url`・`--slash-source`・`--permission-mode <名前>=<引数>,...` でよく使う項目を 1 つずつ指定することもできます。`provider test` は headless を 1 回動かして終了コード・所要秒数・出力の先頭を表示し、続けてその CLI の「できること」を **使える** / **未設定で使えない**（宣言がない。理由に足すものが書かれます）/ **未対応**（下記）に分けて並べます。試せるものは実際に試します（スラッシュコマンドの取得元が読めるか、宣言した会話フォルダがあるか、モデル一覧のコマンドが動くか）。many-ai-cli のセッションの中では、これらのコマンドを持つ実行ファイルは環境変数 `MANY_AI_CLI_BIN` が指すものです。PATH 上に別途入れた古い `many-ai-cli`（たとえば npm の 0.9.x）には `provider add` / `list` / `remove` / `test` がありません。

登録した CLI でできること:

- 定義に書いたものは、同梱の 7 本と同じ形で働きます。スラッシュコマンドの候補、モデルの一覧と選んだモデルの受け渡し、許可モード、使用量ページへのリンク、ログインの開始、会話ファイルの場所とチャット表示、承認の文言、定期実行からの利用です。**設定 → AI CLI 連携** の各行に、これらのうちいくつが使え、どれが使えないかが出ます。書いていない項目は、ほかの CLI の動きを借りずに「未設定で使えない」と表示します。
- **+ 新しいセッション** から、新しいセッションとして起動できます（同梱の CLI と同じく PTY 経由）。
- `many-ai-cli orchestrate spawn --provider <id>` の子や relay の役割に使えます。headless の子には headless の定義（`--headless-arg` / `--headless-format` / `--prompt-via` のどれか）が要ります。登録した子には同梱の CLI 向けの権限の段やサブスクリプションの扱いは付かず、子の確認ダイアログは表示名を出して権限・モデルの欄を隠します。
- 承認の検出は同梱の CLI と同じ仕組みです。Yes/No/Allow/Deny などの一般的な文言は登録した全 CLI で検出し、`--approval-option` でその CLI 固有の文言を足せます。
- Hub が動いていれば `provider add` / `remove` は Hub 経由で行われ、画面での承認を 120 秒まで待ちます。画面には変わる中身（id・実行しうるコマンド・引数・環境変数）が出て、自動許可の引数や許可モードには危険の印が付き、見えない制御文字は `U+XXXX` の形で出ます。拒否するか、時間内に答えなければ何も変わりません。確認待ちは 8 件までです。承認すると、Hub が定義を検査し、控えを残し、読み直し、開いている全ての画面へ知らせるので、画面を再読み込みしなくても新しいセッションの一覧が更新されます。ほかの開いている画面には「<名前> を足しました（command: ...）」と**取り消す**ボタンが出ます（足した画面自身には出ません）。Hub が動いていなければ定義ファイルを直接書き、Hub は次の起動で読みます。
- `provider remove` が消せるのは `provider add` か画面で登録した CLI だけです（同梱のものと `config.yaml` に書いたものは消せません）。削除前の控え（`before-delete`）は版の履歴に残ります（`many-ai-cli provider backup list <id>`）が、削除した CLI をそこから復元することには対応していません。戻したいときは `provider add` で入れ直します。

**登録した CLI で未対応のもの。** 残量の表示とサブエージェントの木の 2 つは各社専用の処理が要るため、定義では足せず「未対応」と表示します。契約（サブスクリプション）の切り替えは、その CLI の設定フォルダの環境変数を入れれば使えます（[1 つの CLI に複数のサブスクリプション](#1-つの-cli-に複数のサブスクリプション)）。ACP（端末ではなく CLI 自身の通信方式）で動く CLI は人が直接操作するものとして扱い、自動の経路（子・リレー・定期実行・看板など）はすべて断ります。

**画面から足す。** **設定 → AI CLI 連携**、または **+ 新しいセッション** の一覧で端末の AI の後ろにある **AI CLI を追加** を開き、表示名と実行ファイルを入力して検証し、保存します。失敗しても入力は残ります。

**旧来の方法: `config.yaml` の `custom_providers:`。** 引き続き読み込みます（many-ai-cli はこの項目を書き換えません。`provider remove` でも消せず、消すにはファイルを編集します）。書いた CLI は同梱の CLI と同じく PTY 経由で起動し、承認検出の対象になります。

```yaml
custom_providers:
  - id: my-cli              # 小文字・数字・./_/- のみ。同梱の id と予約 id "shell" は不可
    label: My CLI            # 省略可。spawn の一覧に id の代わりに表示される
    command: my-cli --agent  # many-ai-cli が実行するコマンドライン
    approval_pattern_source: <.many-ai-cli 設定ディレクトリ配下の絶対パス>/my-cli-approval-patterns.md  # 省略可（"~" は展開されない）
```

`command` はシェルを通さず、many-ai-cli 自身が実行ファイルと引数に分けます。ASCII の空白とタブが区切りで、`"..."` で 1 つの引数（または一部）をくくれ（引用符は取り除かれ、引用の中の `""` は文字としての `"`）、`\` は常にそのままの文字です。環境変数・`~`・グロブ・`|` や `&&` などは展開も解釈もされません。引用符が閉じていない・空のコマンドは起動前に拒否します。同梱の CLI 向けの `--model`・権限フラグ・環境変数のプリセット・サブスクリプションの選択は、独自の CLI には付きません。`approval_pattern_source` は、絶対パス（`~/.many-ai-cli/` 配下）か `https://raw.githubusercontent.com/...` の URL だけが使えます。実行ファイルが PATH に無ければ、同梱の CLI が無いときと同じく `... not found in PATH` で終わります。`many-ai-cli doctor` は設定済みの独自の CLI が PATH にあるかを、実行せずに確認します。

**同梱の CLI のような審査は入っていません。** [セキュリティ](#セキュリティ)で説明している利用規約の判断（Gemini CLI を対象外とする理由を含む）は、同梱の一覧だけの話です。`command` に何を指定するかはあなたの選択で、その CLI の利用規約を先に確認するのもあなたの責任です。

### Antigravity を ACP で使う: できることとできないこと

Antigravity は同梱の 7 本には**入っていません**。定義のサンプルを [`docs/samples/acp-agent-sample.json`](docs/samples/acp-agent-sample.json) に置いてあり、自分で `many-ai-cli provider add --definition docs/samples/acp-agent-sample.json` として足します（実行ファイル `agy` が PATH にあること。ログインは Antigravity 自身の手順で行います）。`"connection": "acp"` の定義は、端末ではなく公式の `agy acp` と ACP（標準入出力の JSON-RPC）で話し、Hub は**自動の経路をすべてサーバー側で拒否します**。子の起動・relay・定期実行・看板からの引き渡し・自動承認・自動再試行が対象です。ボタンを隠すことが境界ではなく、拒否が境界です。

**会話の始め方。** **+ 新しいセッション** の一覧で選びます。ACP の CLI は端末の AI の後ろに、「エージェントセッションの画面で開く（端末は起動しません）」の区切りを挟んで並び、↗ の印が付きます。選んでも端末は起動せず、**エージェントセッション** の画面が、その CLI を選び（起動の欄にフォルダがあればそれも入れ）た状態で開きます。会話は、その画面で **開始** を押したときにだけ始まります。サイドバーの **エージェントセッション** のボタンからも同じ画面を開けます。一覧が示すのは定義があることだけで、この PC で起動できるか・ログインが要るかは、開始したときに分かります。

| できること（本人が操作する） | できないこと（意図して対象外） |
|---|---|
| 本人が始め、本人のプロンプトで進む 1 人の対話 | 無人のバックグラウンド実行・タスクキュー・定期実行・Antigravity/Gemini の作業者プール |
| 公式ランタイム自身の手順でのログイン（Hub はトークンを読まず、更新も中継もしない） | OAuth トークンの抽出・再利用・プロキシ、認証コールバックの中継、アカウントの共有・ローテーション |
| Gemini のモデルだけ（本人のプランで使えるもの） | 対応 IDE を装って他社のモデルを使うこと |
| 応答のストリーミング・ツールの実行状況・ファイルの差分・許可と拒否・質問・中断 | 完了や失敗を受けて、人がプロンプトを送らずに自動で返事をする指揮者 |
| 会話の一覧・読み込み・再開・終了 | 別のエージェント自身の処理ループのモデル提供元として ACP を埋め込むこと |
| 本人が手で始める複数のセッション（作業コピーを分けて） | `/usage` を一定間隔で送り続けて残量を見張ること（自分で求めたときか設定画面を開いたときだけ） |

この表は、Google が開発者フォーラムと ACP の文書で示した回答に沿っています（2026-11-16 確認。規約と FAQ は発効日を確認できていません）。**認定ではありません。** Google が many-ai-cli を個別に承認したわけではなく、規約は変わりえます。使う前に、Antigravity の最新の規約を自分で確かめてください。まだ決めていないので提供しないもの: スマホや別のマシンからの操作・許可要求への自動の一括返答・Antigravity 自身の `/swarm` / `/teamwork` をこのツール経由で使うこと。**未検証:** 実際の `agy acp` の応答・ログインエラーの文言・入れた版が対応する会話管理の呼び出し。

### Antigravity を端末で使う: 動かすのは本人だけ

Antigravity の公式の CLI `agy` は、ACP ではなく、Claude Code や Codex と同じ端末のセッションでも使えます。こちらも同梱の 7 本には**入っていません**。定義のサンプルを [`docs/samples/antigravity-terminal-sample.json`](docs/samples/antigravity-terminal-sample.json) に置いてあり（id は `antigravity-cli`。ACP のサンプルと並べて登録できます）、自分で `many-ai-cli provider add --definition docs/samples/antigravity-terminal-sample.json` として足します。実行ファイル `agy` が PATH にあること。ログインは Antigravity 自身の手順で行います。`agy` はログインの情報を OS の資格情報の置き場に持ち、Hub はそれに触れません。サブスクリプションのプロファイルは使えません。

サンプルには `"human_only": true` を書いてあります。こう宣言した端末の AI は、ACP の物と同じ線で扱われ、Hub がサーバー側で守ります。

- 起動できるのは、ログインしたダッシュボードからだけです。Hub の鍵だけを持つ要求（`many-ai-cli orchestrate spawn` など）と、端末で `many-ai-cli wrap` を直接打つことは断ります。子・relay・定期実行・看板・引き継ぎの相手にはならず、画面なしでも動かず、それらの選択肢にも出ません。
- セッションが受ける入力は、ダッシュボードからの入力（本人の打鍵と承認への答え）と、起動のときに本人が渡した最初の指示だけです。Hub が自分で書く入力（指揮・relay・定期の作業・git・看板）は断ります。
- 端末版の初期設定は「更新の対象」が OFF です。ON にすると、画面の「バージョン確認」で `agy --version`、「更新」「全部更新」で `agy update` を使えます。ON にしただけで更新や会話が始まることはありません。ACP 版は対象外です。`many-ai-cli doctor` は PATH にあるかだけを調べ、`provider test` も起動しません。
- `human_only` の定義には、画面なしの起動や定期実行を書けません（検証で止まります）。本人がダッシュボードから起動するときに選ぶ対話用の許可モード（`permissions.modes` / `permissions.choices`）は書けます。

新しいセッションの画面で、モデル名を入れ（名前は `agy models` で見られます。サンプルは候補を挙げていないので、どの名前も通ります）、考える量と許可モードを選びます。サンプルは、それを `--model {model}`、`--effort {effort}`（`low`〜`max`）、`--mode`（`plan` / `accept-edits` / `auto`）または `--dangerously-skip-permissions`（`bypassPermissions`）で渡し、決まりのファイルに `AGENTS.md` を指定しています（`agy` は作業のフォルダの `AGENTS.md` を読みます。[共有のルールの手順書](docs/manual_shared-skills-and-rules.md)）。承認の画面の文言はまだ宣言していないので、検出されるのは一般的な承認の言い回しだけです。`agy` 自身の承認のボタンと会話の画面は、本物の `agy` で画面を確かめてから足します。「生ログ」のボタンでは、`agy` が会話を置くフォルダ（`~/.gemini/antigravity-cli/brain`。会話ごとにフォルダがあり、記録は `.system_generated/logs/transcript.jsonl`）を開きます。どの会話がどのセッションの物かを `agy` が示さないので、1 つのファイルではなくフォルダを開きます。

規約は 2026-12-11 に確かめました。今の Antigravity の規約は、未改変の本体を対応したインターフェースから動かすことを認め、その例として第三者の画面で包むこと（例は ACP）を挙げています。端末の名前は出てきません。Google の開発者フォーラムの 2026-09-16 の回答は、1 人の利用で、トークンを取り出さずに未改変の `agy` を端末の子として動かすことを問題なしとしていますが、その後の回答（2026-11-02）は、ACP の実行環境を使わない連携には Enterprise のプランか API キーを求める、とも読めます。そのため端末の形は、ACP より根拠が弱い使い方です。**認定ではありません。** 使う前に、Antigravity の最新の規約を自分で確かめてください。**未検証:** 本物の `agy` でのセッション（対話のときにも `--model` と `--effort` が効くか。Antigravity の文書では画面なしの例にだけ出てきます）。

### 看板の仕事を人がいなくても開く: 本人が付ける ACP の例外 1 つ

ACP の CLI は自動の経路をすべて拒否する、という決まりには、自分で足した ACP の定義にだけ付けられる例外が 1 つあります。定義に `"unattended_board_runs": true` の印を付けると、看板の持ち主が 1 つの担当に任せ、その担当の picker（Many Iris）が引き受けた仕事について、Hub が人のいない間にその CLI の会話を開けるようになります。サンプルを [`docs/samples/board-agent-acp-sample.json`](docs/samples/board-agent-acp-sample.json) に置いてあります。

- 同梱の CLI・端末の CLI・`human_only` の定義には付けられません。印を足す・変えるときは、ダッシュボードで本人の確認を待ち、確認には危険の印が付きます。
- 例外は、会話を開くことと最初の頼みだけです。最初の頼みは、看板にある仕事の言葉（依頼の件名とカードの参照）から Hub が組み、picker から文を足すことはできません。会話はダッシュボードに並び、承認の確認はそこで本人を待ちます。2 回目からの頼み・止める・終えるも本人がします。ほかの自動の経路（子・relay・定期実行・自動承認・自動再試行）は、これまでどおり断ります。
- picker は `POST /api/board-runs` で開き、`GET /api/board-runs/<request_id>` で様子を読みます。使う鍵は、専用の設定のファイル `board-runs.json` に書いた picker 自身の書き込み用の鍵で、Hub の鍵ではこの口は開きません。看板の仕事を開くだけの Hub には `board.json` が要らないので、Hub は看板に何も書きません。答えるのは同じ機械のプログラムだけです。同じ依頼は 1 回だけ、専用の git worktree で開きます。設定と細かい決まりは [docs/manual_board-sync.md](docs/manual_board-sync.md) にあります。
- 看板の仕事の会話は、会話の中身を載せずに知らせます。許可の確認は ntfy と Web Push へ、回の終わりと無料分の使い切りは ntfy へ送ります（ntfy の `approval` と `done` を有効にしておきます）。AI の無料分を使い切ったとき（Anthropic の「credit balance is too low」）は、その AI の看板の仕事を 24 時間開かず、そのあと 1 回試します。Hub を止めるときは、動いている看板の仕事の回が終わるのを 2 分まで待ちます。本人の答えを待っている回は待ちません。
- 会話が本人の答えを待っている間は、サイドバーの **エージェントセッション** のボタンに、待っている会話の数が出ます。一覧では待っている会話が先頭に、看板の仕事がその次に並びます。会話の画面では、許可の確認の欄が下に貼り付き、スマホでも押せる位置に残ります。
- 使うのは、その動かし方で人のいない利用を規約が認めている AI だけにしてください（たとえば API キーで払う物）。**Antigravity には付けないでください。** 上の表のとおり、無人の実行は対象外です。

---

## 動作要件

下の Rust と Bun はソースからビルドするときだけ、Go は過去の互換性テストの一部だけで必要です。配布済みパッケージを使うだけなら、どれも不要です。

| 項目 | 要件 |
|---|---|
| Rust | 1.100.1、Cargo を含む（ソースビルド時。`rust/rust-toolchain.toml` で固定） |
| Bun | 1.4.5（Cargo より先に Web UI を生成・検査する） |
| Go | 任意。1.26.8（固定した Go を前提とする過去の互換性テストと fixture 用ツールだけで使う）。many-ai-cli のビルドにも実行にも不要。`go/` に凍結した Go アプリはビルドしない |
| OS | Windows 10/11、macOS、Linux |
| ブラウザ | Chrome / Edge / Firefox / Safari |
| AI CLI | Claude Code、Codex CLI、GitHub Copilot CLI、Cursor Agent CLI、Grok Build CLI、opencode、Command Code（使う provider は別途インストール済みであること） |

### プラットフォーム検証状況

以下は旧版時点の検証履歴であり、現行 Rust v0.10.0 の実機受入を示すものではありません。

- 実機で動作検証済み: Windows ローカル Hub、Windows 統合ランチャー（`wsl` / SSH tunnel profile）
- 実機で十分に未検証: ネイティブ Linux / ネイティブ macOS

Linux / macOS でも動作する想定ですが、現時点では実機での十分な検証は未実施です。
ご利用の際はご了承ください。問題があれば Issue で報告してください。

---

## クイックダウンロード

### パッケージマネージャでインストールする場合

**開発者向けインストール（npm registry・推奨）:**

npmの起動処理にはNode.js 22以降が必要です。セキュリティ修正済みのサポート中Node.jsを使ってください（例: Node.js 22.23.5 LTS以降の修正版）。packageのengine範囲は互換性を表し、安全性のサポート期間を保証するものではありません。[Node.jsの修正リリース](https://nodejs.org/en/blog/release/v22.23.5)。

```powershell
pnpm add -g many-ai-cli
```

フォールバック（同じ registry。手元にあるものを使ってください）:

```powershell
bun install -g many-ai-cli
npm install -g many-ai-cli
```

インストールできたら → 次の「[はじめる（インストール直後にやること）](#はじめるインストール直後にやること)」へ。PATH が通っていなくても `pnpm exec many-ai-cli setup` でショートカットを作れます。

> v0.3.0 以降、`many-ai-cli` は npm registry で公開されています。OS別のネイティブ実行ファイルを optional dependency として導入し、小さなNode起動処理が解決して実行します。パッケージマネージャ経由ではブラウザからの直接ダウンロード（Mark-of-the-Web）を省けますが、Windows の各種セキュリティポリシーは別に適用されます（「[Windows 初回起動・セキュリティ警告](#windows-初回起動セキュリティ警告smartscreen--mark-of-the-web--defender)」）。インストール後にグローバルコマンドが見つからない場合は `pnpm setup` を実行する（またはシェルを開き直す）と、グローバル bin ディレクトリが `PATH` に載ります。

**Windows (winget) — 1 行貼り付け:**

```powershell
winget install ishizakahiroshi.many-ai-cli; & "$env:LOCALAPPDATA\Microsoft\WinGet\Links\many-ai-cli.exe" setup
```

インストールできたら → 「[はじめる](#はじめるインストール直後にやること)」へ。

> `winget install` 直後は現在のウィンドウに PATH が反映されないため、`setup` は winget の shim ディレクトリからフルパスで呼び出します（新しいターミナルを開き直してから `many-ai-cli setup` を実行しても同じです）。
> 新しい版は、その manifest PR が `microsoft/winget-pkgs` にマージされてから winget に出ます。GitHub Release より少し遅れます。`winget` に古い版しか出ないときは、下記の zip ダウンロードを使ってください。
> Windows では、利用可能になり次第 package manager 経由を推奨します（ブラウザ由来の Mark-of-the-Web を避けられるため）。署名やポリシーの詳細は「[Windows 初回起動・セキュリティ警告](#windows-初回起動セキュリティ警告smartscreen--mark-of-the-web--defender)」を参照してください。

**macOS (Homebrew) — 1 行貼り付け:**

```bash
brew install --cask ishizakahiroshi/tap/many-ai-cli && many-ai-cli setup
```

インストールできたら → 「[はじめる](#はじめるインストール直後にやること)」へ。

**Linux — Debian / Ubuntu (.deb)・RHEL 系 (.rpm):**

リリースページから、パッケージと同じリリースの `SHA256SUMS.txt`・`SHA256SUMS.txt.sig`・`SHA256SUMS.txt.pem` をダウンロードします。パッケージは root でインストールされるので、先に検証し（「[リリース成果物の検証](#リリース成果物の検証チェックサム--署名)」）、2 つとも成功したときだけインストールします:

```bash
# <version> はダウンロードしたリリースの版（先頭の v は付けない。例: 1.2.3）
cosign verify-blob \
  --certificate SHA256SUMS.txt.pem \
  --signature SHA256SUMS.txt.sig \
  --certificate-identity "https://github.com/ishizakahiroshi/many-ai-cli/.github/workflows/release.yml@refs/tags/v<version>" \
  --certificate-oidc-issuer "https://token.actions.githubusercontent.com" \
  SHA256SUMS.txt
sha256sum -c --ignore-missing SHA256SUMS.txt

sudo dpkg -i many-ai-cli-<version>-linux-x64.deb && many-ai-cli setup   # Debian / Ubuntu
sudo rpm -i many-ai-cli-<version>-1.x86_64.rpm && many-ai-cli setup   # RHEL 系
```

インストールできたら → 「[はじめる](#はじめるインストール直後にやること)」へ。

### 手動ダウンロード（全プラットフォーム）

最新リリースを [GitHub Releases](https://github.com/ishizakahiroshi/many-ai-cli/releases/latest) から取得します。

| プラットフォーム | ダウンロード |
|----------|----------|
| Windows (x64) | `many-ai-cli-<version>-windows-x64.zip` |
| macOS (Intel) | `many-ai-cli-<version>-macos-intel.zip` |
| macOS (Apple Silicon) | `many-ai-cli-<version>-macos-apple-silicon.zip` |
| Linux (x64) | `many-ai-cli-<version>-linux-x64.zip` |

展開する前に、署名付きのチェックサムで zip を検証します（「[リリース成果物の検証](#リリース成果物の検証チェックサム--署名)」）。そのあと zip を展開し、中の `many-ai-cli` と `many-ai-cli-launcher` を `PATH` の通った場所に置きます。

> 設定・ログは `~/.many-ai-cli/`（初回起動時に作成）に保存されます。
> セッションログにはユーザー入力・AI 出力が保存されます。機密情報として扱ってください。

> **Windows zip を使う場合:** 検証して zip を展開したあと、展開先フォルダで `unblock-windows.cmd` を実行して Mark-of-the-Web（`Zone.Identifier`）を解除し、ターミナルから `many-ai-cli.exe setup` を実行してください（「[はじめる](#はじめるインストール直後にやること)」）。SmartScreen・Defender 隔離・Smart App Control・組織ポリシー・`.exe` 直接ダブルクリックの詳細は「[Windows 初回起動・セキュリティ警告](#windows-初回起動セキュリティ警告smartscreen--mark-of-the-web--defender)」にまとめています。

### リリース成果物の検証（チェックサム + 署名）

`v0.1.2` 以降の正式リリースには以下が含まれます。

- `SHA256SUMS.txt`
- `SHA256SUMS.txt.sig`
- `SHA256SUMS.txt.pem`

GitHub Releases から取ったもの（`.deb`・`.rpm`・zip）は、インストール・起動の前に検証します。パッケージマネージャー（Homebrew・winget）は、入れるリリースの sha256 を自分で確かめます。

1. `SHA256SUMS.txt` の署名を検証します。別のリリースの署名が通らないよう、identity には版を名指しします:

```bash
# <version> はダウンロードしたリリースの版（先頭の v は付けない。例: 1.2.3）
cosign verify-blob \
  --certificate SHA256SUMS.txt.pem \
  --signature SHA256SUMS.txt.sig \
  --certificate-identity "https://github.com/ishizakahiroshi/many-ai-cli/.github/workflows/release.yml@refs/tags/v<version>" \
  --certificate-oidc-issuer "https://token.actions.githubusercontent.com" \
  SHA256SUMS.txt
```

2. ダウンロードしたファイルをチェックサムで検証します（`--ignore-missing` はダウンロードしていないファイルを飛ばします。ダウンロードしたファイルはすべて `OK` になる必要があります）:

```bash
sha256sum -c --ignore-missing SHA256SUMS.txt
```

どちらかが失敗したら、そのファイルをインストール・起動しないでください。

---

## 0.10（Rust 版）への更新

v0.10.0 では、配布物の中身が Go 版から Rust 版に替わります。実行ファイル（`many-ai-cli` と `many-ai-cli-launcher`）は Go ではなく Rust（`rust/`）からビルドされます。コマンド名、設定ファイル（`~/.many-ai-cli/config.yaml`）、データの置き場（`~/.many-ai-cli/`）は同じなので、更新すれば既存の設定とセッションの一覧を引き継ぎます（保持期間より古いセッションは、v0.9.0 と同じく起動のたびに消えます）。過去の会話の本文は引き継ぎません。v0.10.0 は会話本文を履歴のデータベースに保存しなくなり、更新後の最初の起動で、v0.9.0 が保存した本文を消します（CHANGELOG 参照）。これより前の現在の公開版は v0.9.0（Go 版）です。

**更新の手順**

1. 進行中の AI 作業がないときを選び、動いている Hub を `many-ai-cli stop`（またはWindowsの小さい窓の **「終了」**。こちらは全AIセッションも終了します）で止めます。停止が実行中のセッションにどう効くかは「[シャットダウン・ゾンビセッション対策・Hub クラッシュ耐性](#シャットダウンゾンビセッション対策hub-クラッシュ耐性)」を参照してください。
2. 先にデータをコピーします（下の「**更新前のコピー**」）。
3. これまでと同じ方法で v0.10.0 を入れます。コマンドは「[クイックダウンロード](#クイックダウンロード)」にあります。npm で入れている場合は、「[はじめる](#はじめるインストール直後にやること)」にあるとおり `pnpm add -g many-ai-cli@<version>` です。
4. Windows では、新しい版から `many-ai-cli setup` をもう一度実行し、ショートカットが新しい実行ファイルを指すようにします（「[はじめる](#はじめるインストール直後にやること)」）。
5. Hub をもう一度起動します（デスクトップのショートカット、または `many-ai-cli serve --open`）。動いたままの Hub は、ファイルを入れ替えても古い版のままです。その場合、ダッシュボードに「この Hub は古いビルドで動いています」という警告帯が出ます。`many-ai-cli stop` で止めてから起動し直してください。

**更新前のコピー**

Hub を止めた状態で、`~/.many-ai-cli/` フォルダ（Windows: `%USERPROFILE%\.many-ai-cli\`）をサブフォルダごとまるごと、安全な場所へコピーします。Rust 版が書き込んだデータを v0.9.0 が読めるとは限らないため、戻すときはこのコピーが頼りになります。コピーには Hub の token、サブスクリプション profile（`subscriptions/`）のログイン状態、セッションログが入ります。機密情報として扱ってください。

**v0.9.0 へ戻す手順**

v0.9.0 には、その後のセキュリティの修正が入っておらず、今後も入りません（[SECURITY.md](SECURITY.md)）。戻すのは必要な間だけにしてください。

1. Hub を止めます（`many-ai-cli stop`）。
2. v0.9.0 の [GitHub Releases ページ](https://github.com/ishizakahiroshi/many-ai-cli/releases/tag/v0.9.0) から入れ直します。パッケージマネージャで入れていた場合は、同じパッケージマネージャでその版を指定します（npm なら `pnpm add -g many-ai-cli@0.9.0`）。
3. `~/.many-ai-cli/` を、更新前に作ったコピーで置き換えます。Rust 版がすでに書き込んだデータを、v0.9.0 のまま残さないでください。
4. Hub をもう一度起動します。

### 既知の制限

AI CLI のセッションを始めると、最初の出力は通常 1 秒よりずっと早く出ますが、ときどき 2〜4 秒かかります（1 台の PC で 24 回起動して測定：中央値 0.34 秒、95 パーセンタイル 0.9 秒、最も遅いもので 4.0 秒）。原因は見つかっていません。

---

## はじめる（インストール直後にやること）

どのインストール方法でも、このあとの手順は同じです。

1. ターミナルで **1 回だけ** 実行します:

   ```
   many-ai-cli setup
   ```

   **Windows** ではデスクトップに **「MANY-AI-CLI」** のショートカットと、Startupフォルダにログイン時の常駐用ショートカットを作成します。デスクトップは Hub を起動または再利用してブラウザを開きます。ログイン時はタスクバーに小さい窓を出すだけで、ブラウザは開きません。作業を続けるときは「－」で最小化します。「終了」または「×」では全AIセッションとアプリを終了します（実行中のAIがある場合のみ確認）。自動常駐を止めるにはStartupフォルダの「MANY-AI-CLI」を削除するか、タスクマネージャの「スタートアップ アプリ」で無効にします。macOS / Linux では従来どおり **「Many AI Hub Start」「Many AI Hub Stop」** の 2 個です（`.command` / `.desktop`）。
2. 以後はデスクトップのショートカットを**ダブルクリック**するだけです。Windowsは初回からHubを起動してブラウザを直接開き、起動済みのHubがあれば再利用します。タスクバーの小さい窓の **「ブラウザを開く」** でダッシュボードを開き直せます。作業を続けるときは「－」で最小化します。macOS / Linux は「Many AI Hub Start」で黒いコンソールウィンドウと一緒にブラウザが開きます。
3. ブラウザの Hub UI 左下の **「+ 新しいセッション」** をクリックし、使う AI CLI（claude / codex / copilot / cursor-agent / opencode / grok / command-code）のセッションを起動します。承認待ちが発生すると入力欄の下にアクションバーが出るので、クリックまたはキーボードで操作します。

Windowsで使い終えたら、小さい窓の **「終了」** または **「×」** を押します。実行中のAIがある場合のみ件数付きの確認が出て、**「すべて終了」** で全AIセッション・Hub・アプリを終了します。会話は **最近の会話** に残り、次に開いたとき続きから戻せます。0件ならそのまま終了します。ブラウザのタブを閉じても、設定したアイドル時間までは作業が続きます。macOS / Linuxではデスクトップの **「Many AI Hub Stop」** を使います。保守用の `many-ai-cli stop` はHubだけを止めます。ターミナルから直接起動したい場合は従来どおり `many-ai-cli serve --open` も使えます。

Windowsのショートカットはsetup時の実行ファイル・ホーム・選択したHubポートを保持します。使いたいポートが起動しておらず設定とも異なる場合は、`many-ai-cli setup --port <port>`で明示します。設定・データ・認証情報のコピーや移行はしません。小さい窓の **「終了」** と **「×」** は、全AIセッションを終了してからHubとアプリを閉じます。作業を続けるときは「－」で最小化します。Hub を止めずに実行ファイルを入れ替えるときは、タスクマネージャーでその窓のプロセスを終了します。

npm版を更新するときは、`pnpm add -g many-ai-cli@<version>`などで対象版を導入し、その版から`many-ai-cli setup`を再実行してください。更新で実行ファイルの保存先が変わる場合があるため、ショートカットを作り直します。導入だけで実行中のHubは再起動しません。再起動は進行中のAI作業への影響を確認して行ってください。手動の`serve`と無引数のHub起動では、標準入力・出力がターミナルの場合にロゴ・版数・接続案内を表示します。背景起動や出力のリダイレクト先へ認証URLは表示しません。

> **すでに旧バージョンを使っている場合**: `setup` をもう一度実行すると「MANY-AI-CLI」が追加されますが、**既存の「Start」「Stop」の 2 個はそのまま残ります**（引き続き動きます）。小さい窓へ切り替えて不要になったら手動で削除してください。`setup` が勝手に消すことはありません。旧名「Many AI Hub」は同じ起動先なので、`setup` が「MANY-AI-CLI」に置き換えます。

> **⚠ コンソールウィンドウについて（macOS / Linux）**
> 「Many AI Hub Start」を起動すると黒いコンソールウィンドウがブラウザと一緒に開きますが、**これが Hub サーバの実体プロセスです**。ウィンドウを `×` で閉じると Hub が終了します（邪魔な場合は閉じずに **最小化** してください）。Windows は小さい窓が Hub を切り離して起動するので、開いたままにしておくコンソールはありません。作業を続けるときは「－」で最小化します。「終了」または「×」では全AIセッションとアプリを終了します（実行中のAIがある場合のみ確認）。
> Hub が予期せず停止した場合や保守のため再起動した場合、走行中の AI セッションはデフォルトで **60 分間 Hub の復帰を待つ**ようになっています（`config.yaml` で 0–86400 秒 = 最大 24 時間まで変更可、長時間タスクを走らせる場合は伸ばせます）。間に合わなければ自動で終了するので、Web UI 側のバグや再起動で AI 作業が即座に道連れにはなりません。詳細は「[シャットダウン・ゾンビセッション対策・Hub クラッシュ耐性](#シャットダウンゾンビセッション対策hub-クラッシュ耐性)」を参照してください。
> Linux（GNOME）の場合、デスクトップに作成された `.desktop` ショートカットは初回に右クリック → **「起動を許可（Allow Launching）」** を選ぶ必要があります（OS 仕様）。

### Tips: skills 棚とルールの正本を、全 CLI で 1 本にまとめる

CLI を何本も並べて動かし始めると、次に効いてくるのは many-ai-cli 側ではありません。CLI ごとに skills の置き場が違い、読むルールファイルの名前も違います（`CLAUDE.md` / `AGENTS.md` / `GEMINI.md` …）。同じルールを CLI の数だけ書き写すところが、いちばん重い二重管理になります。

skills 棚もルールの正本も **1 本だけ持ち**、各 CLI にはそれぞれの流儀で到達させれば済みます。棚はシンボリックリンク（Windows はジャンクション）、ルールは 1 行の参照で届きます。下記の手順書は Claude Code / Codex / OpenCode / GitHub Copilot CLI / Grok / Cursor Agent / Gemini CLI / Antigravity の 8 つを対象にしていて、**どの CLI が実際にどのファイルを読むかは推測ではなく実測**しています。

- 手順の正本: [docs/manual_shared-skills-and-rules.md](docs/manual_shared-skills-and-rules.md)。AI エージェントへそのまま渡して実行させる前提で書いてあり、停止条件も入っています（本文は英語ですが、コマンドは同じです）
- 図解つきの解説（日本語）: <https://ishizakahiroshi.com/articles/2026/2026-08-30_multi-ai-cli-shared-skills-and-rules/>

本ツールとは独立した内容です。Hub の有無に関係なく成立する配線で、複数 CLI を並行運用するときに相性が良い、という位置づけです。

### Tips: AI のブラウザ操作は、専用の Chrome プロフィールで

AI に Claude in Chrome でブラウザを操作させると、拡張をつないだプロフィールのウィンドウに AI のタブが開きます。普段使っているプロフィールにつないだままだと、Hub の画面や作業中のタブのあいだに AI のタブが増えていきます。セッションを何本も並べるほど、これが邪魔になります。

- **AI 用の Chrome プロフィールを別に作り、拡張はそちらにだけつなぐ**と、AI のタブはそのウィンドウにまとまります。普段のプロフィールでは拡張をオフにしておきます
- AI に操作させたいサイト（記事の投稿先など）には、AI 用のプロフィールでログインしておきます。管理画面のように影響の大きいサイトは、さらに別のプロフィールに分けておくと、間違って触られる道を減らせます
- 拡張がつながるのは、そのプロフィールの Chrome が開いているあいだだけです。閉じていても、Windows なら `chrome.exe --profile-directory="Profile 2"` のようにプロフィールのフォルダ名を指定して起動でき、起動すると拡張は自動でつながります（フォルダ名は `chrome://version` の「プロフィール パス」の末尾で分かります）
- 拡張は、セッションと同じ Claude アカウントでログインしている必要があります。複数の Claude アカウントを使う場合の制約は「[1 つの CLI に複数のサブスクリプション](#1-つの-cli-に複数のサブスクリプション)」の「ブラウザ連携も設定ディレクトリに付いてきます」を参照してください

many-ai-cli の機能ではなく、Chrome 側の使い方の工夫です。

### 統合ランチャー（Windows / Linux / macOS）

`many-ai-cli-launcher`（Windows では `many-ai-cli-launcher.exe`）は WSL とリモートサーバー（SSH）の両方を対象に接続プロファイルを管理できる統合ランチャーです。プロファイルは `~/.many-ai-cli/launcher-profiles.yaml` に保存されます。

ランチャーバイナリは全 OS 向けに配布されます。`ssh` プロファイル（`serve` / `tunnel`）は Windows / Linux / macOS のいずれでも動作します。`wsl` プロファイルは Windows 専用で、他 OS では明示的にエラーを返します。ブラウザは Linux では `xdg-open`、macOS では `open` で開きます。

#### 仕組み

保存したプロファイルをもとに接続先 Hub へ繋ぎ（必要な場合は Hub を起動し）、ブラウザを自動で開きます。プロファイルの種別は 2 つです。

| 種別 | 用途 |
|---|---|
| `wsl` | WSL 内で `many-ai-cli serve` を起動し、Windows ブラウザで開く（Windows 専用） |
| `ssh` | リモートサーバー（自宅サーバーや借りた Linux マシン等）へ SSH 経由で接続する（全 OS 対応） |

`ssh` 種別にはさらに 2 つのモードがあります。

| モード | 用途 |
|---|---|
| `serve` | リモートサーバーに SSH してリモート側で `many-ai-cli serve` を起動する |
| `tunnel` | リモート側ですでに起動中の常駐 Hub（systemd / tmux / screen で起動している Hub）へポートフォワードする |

どちらのモードでも、リモートの Hub は `127.0.0.1` にのみ bind したままです。SSH のローカルフォワード（`-L 127.0.0.1:<port>:127.0.0.1:<port>`）によって Hub をネットワークに公開することなく Windows ブラウザから到達可能にします。

`wsl` プロファイルは内部で `wsl.exe` を呼び出し、WSL 内の Linux バイナリ（`many-ai-cli serve`）を立ち上げます。Linux 側が Hub URL を標準出力へ出力した時点で Windows の既定ブラウザが自動的に開きます。WSL 内では `bash -ilc`（ログインシェル + インタラクティブ）で起動するため、`~/.bashrc` に書かれた `nvm` / `pnpm` / `cargo` 等の PATH 設定がそのまま有効になります。Windows 側でポートが衝突している場合（`many-ai-cli.exe` がすでに 47777 を使用中など）、ランチャーは空きポートを自動的に選択します。

#### セットアップ

ランチャーバイナリは各 OS のリリースアーカイブに本体バイナリと並んで同梱されています（deb/rpm/Homebrew パッケージにも含まれます）。Windows では `many-ai-cli-<version>-windows-x64.zip` を展開して `many-ai-cli-launcher.exe` を PATH の通った場所に置きます。Linux/macOS では各プラットフォームのアーカイブから `many-ai-cli-launcher` を取り出す（またはパッケージマネージャでインストールする）して PATH に置きます。

`~/.many-ai-cli/launcher-profiles.yaml` を作成します。

```yaml
version: 1
profiles:
  # WSL プロファイル — WSL 内で Hub を起動する
  - name: my-wsl
    type: wsl
    distro: Ubuntu-22.04  # 省略 = wsl.exe の既定ディストリビューション
    hub_port: 0           # 0 = Windows 側衝突を避けて自動選択

  # リモートサーバープロファイル（serve モード）— SSH してリモートで many-ai-cli serve を起動
  - name: my-remote
    type: ssh
    mode: serve
    host: remote.example.com
    user: your-user
    hub_port: 47777

  # リモートサーバープロファイル（tunnel モード）— Linux バイナリで常駐させた Hub（systemd / tmux / screen）へポートフォワード
  - name: remote-server
    type: ssh
    mode: tunnel
    host: remote.example.com
    user: your-user
    hub_port: 47777
    token_command: "awk '/^token:/{print $2}' ~/.many-ai-cli/config.yaml"
```

#### WSL プロファイルの前提: WSL 側に Linux バイナリを配置

`wsl` プロファイルを使うには、WSL 内の PATH が通った場所に Linux 版 `many-ai-cli` バイナリが必要です。リリースページから `many-ai-cli-<version>-linux-x64.zip` をダウンロードして展開し、配置します。

```bash
unzip many-ai-cli-<version>-linux-x64.zip

# ~/.local/bin を使う場合（ユーザーローカル、sudo 不要）
mkdir -p ~/.local/bin
mv many-ai-cli ~/.local/bin/many-ai-cli
chmod +x ~/.local/bin/many-ai-cli

# ~/.local/bin が PATH に含まれているか確認
echo $PATH | grep -q "$HOME/.local/bin" && echo "OK" || echo "~/.local/bin を PATH に追加してください"
```

`~/.local/bin` が PATH に入っていない場合は `~/.bashrc` に追記します。

```bash
# ~/.bashrc に追記
export PATH="$HOME/.local/bin:$PATH"
```

システム全体に置く場合（sudo 必要）:

```bash
sudo mv many-ai-cli /usr/local/bin/many-ai-cli
sudo chmod +x /usr/local/bin/many-ai-cli
```

WSL 内で動作確認:

```bash
many-ai-cli --version
```

#### tunnel モード: 最初から最後までの流れ

`tunnel` モードは、リモートで動き続ける Hub に接続する方式です。ランチャーの窓を閉じても切れるのは SSH トンネルだけで、Hub と AI セッションは動き続けます。次回接続すれば前回の続きからそのまま再開できます。ゼロからの手順は以下のとおりです。

**A. リモート側の準備（最初に 1 回だけ）**

1. Linux 版 `many-ai-cli` バイナリをリモートマシンに配置し、実行権限を付けます。
2. **ポートを固定して** Linux の Hub を起動し、常駐させます（tunnel モードではポート自動選択は使えません）。systemd / tmux / screen を使います。

   ```bash
   many-ai-cli serve --port 47777
   ```

   初回起動時にアクセス用トークンが自動生成され、`~/.many-ai-cli/config.yaml` の `token:` に保存されます。
3. そのトークンを出力するコマンドを決めます（プロファイルの `token_command` になります）。例：

   ```bash
   awk '/^token:/{print $2}' ~/.many-ai-cli/config.yaml
   ```

   SSH 経由で一度実行し、トークン文字列が 1 行返ることを確認してください。

**B. Windows 側の準備（最初に 1 回だけ）**

4. SSH の**鍵認証**を設定します。ランチャーは `ssh.exe` を `-o BatchMode=yes`（対話入力禁止）で実行するため、パスワード認証は使えません。`ssh ユーザー名@ホスト` がパスワード入力なしで通る状態にしてください。
5. プロファイルを作成します。ランチャーの UI（種別: SSH / モード: tunnel）でも、`launcher-profiles.yaml` の直接編集でも構いません。

   | 項目 | 値 | 必須 |
   |---|---|---|
   | `name` | 任意の名前 | ○ |
   | `type` | `ssh` | ○ |
   | `mode` | `tunnel` | ○ |
   | `host` | リモートの IP / ホスト名 | ○ |
   | `user` | SSH ログインユーザー（空欄 = ssh 既定） | — |
   | `ssh_port` | 22 以外なら指定（0 = 既定） | — |
   | `identity_file` | 空欄 = 既定鍵 / agent | — |
   | `hub_port` | 手順 2 のポート番号（例: `47777`）。必ず一致させる | ○ |
   | `token_command` | 手順 3 のコマンド | ○ |

**C. 日常の利用（毎回）**

1. ランチャーを起動してプロファイルを選ぶと、トンネル確立 → `token_command` でトークン取得 → Hub の応答確認 → ブラウザ表示まで自動で進みます。
2. あとは Hub UI で普段どおり操作します（セッション spawn・承認など）。
3. 終わるときはランチャーの窓を閉じるだけ。切れるのはトンネルだけで、リモートのセッションは動き続けます。
4. 次回は同じプロファイルで接続すれば、前回の続きに入れます。

**つまずきやすい点**

- **ポート不一致** — リモートの `serve --port` とプロファイルの `hub_port` は同じ番号にする必要があります。
- **パスワードを聞かれる状態** — BatchMode で即失敗します。鍵認証が必須です。
- **`token_command` の出力が空** — リモートで Hub を一度も起動していないと `config.yaml` にトークンがありません。先に手順 2 を済ませてください。

#### 起動

```powershell
many-ai-cli-launcher.exe                    # 選択画面を表示
many-ai-cli-launcher.exe --profile my-remote  # 指定プロファイルで接続
many-ai-cli-launcher.exe --last            # 前回使ったプロファイルで接続
many-ai-cli-launcher.exe --ui             # 常に選択画面を表示
```

#### セキュリティ前提

ランチャーを使っても Hub のセキュリティモデルは変わりません。

- Hub はリモート側でも `127.0.0.1` にのみ bind し続けます（`0.0.0.0` バインドやリバースプロキシ経由の公開はしません）
- SSH フォワードは `127.0.0.1` 同士のローカルフォワードのみ使用します（`-g` や `GatewayPorts` は不使用）
- パスワード・鍵のパスフレーズは保存しません。鍵認証が必要です（`-o BatchMode=yes` で対話を禁止）
- `token_command` で取得したトークンは現在のセッション中のみ使用し、`launcher-profiles.yaml` には書き込みません
- 選択画面の接続の一覧はトークンを持ちません。「開く」を押したときに、Hub から一度きりの起動の番号をもらいます

プロファイルの全フィールドは [rust/src/launcher/profile.rs](rust/src/launcher/profile.rs) の `Profile` 構造体、接続フローは [rust/src/launcher/connector.rs](rust/src/launcher/connector.rs) を参照してください。

#### Windows がランチャーをブロックする場合: ローカル `.exe` なしでリモートサーバーに接続

Windows SmartScreen や会社 PC のポリシーで `many-ai-cli-launcher.exe` を実行できない場合でも、Windows 側で many-ai-cli の exe を一切動かさずにリモートサーバー上の Hub へ接続できます。この導線で Windows 側が使うものは次の 2 つだけです。

- Windows 標準の OpenSSH client（`ssh.exe`）
- 普段使っているブラウザ

`many-ai-cli` 本体と provider CLI（`claude` / `codex` / `copilot` / `cursor-agent` / `grok`）はリモートサーバー側で動かします。ランチャーほど自動ではありませんが、SSH トンネル用のウィンドウを 1 つ開いたままにして、ブラウザで Hub URL を開くだけです。

**まず試すより簡単な導線**

1. **ターミナル起動（`CreateProcess`）で Explorer の SmartScreen ダイアログを避ける**: **Hub の 🖥 Server ボタン**（`many-ai-cli serve` → ヘッダーの **🖥 Server**。SSH/WSL 子プロセスは Hub が抱えるため余分なコンソール窓が残らない）またはターミナルから `many-ai-cli connect --profile <名前>`（または `--last`）を実行する。
2. **Mark-of-the-Web 解除とブロック種別の切り分け**: 展開先フォルダで `unblock-windows.cmd` を実行する。SmartScreen・Defender 隔離・Smart App Control の違いは「[Windows 初回起動・セキュリティ警告](#windows-初回起動セキュリティ警告smartscreen--mark-of-the-web--defender)」を参照。
3. **ローカルで `.exe` を一切実行できない場合**は、下の手動 SSH 手順を使う。

**どの設定がどこに保存されるか**

| 項目 | 保存先 | 補足 |
|---|---|---|
| SSH 接続先・ユーザー・鍵パス | Windows の `%USERPROFILE%\.ssh\config` | 通常の SSH 設定として保存します |
| Hub token | リモートサーバーの `~/.many-ai-cli/config.yaml` | チャット、Issue、スクショに貼らないでください |
| Hub の UI 設定、お気に入り、spawn 既定値 | リモートサーバーの `~/.many-ai-cli/config.yaml` | Hub がリモートサーバー側で動くため、再接続しても残ります |
| ログ・添付ファイル | リモートサーバーの `~/.many-ai-cli/logs/`, `~/.many-ai-cli/attachments/` | Windows PC には保存されません |
| 作業リポジトリ | リモートサーバーのファイルシステム | Hub が編集するのはリモートサーバー側のファイルです |

**A. リモートサーバーを選んで準備する**

SSH ログインできる Linux VM であれば、特定のサーバー事業者に依存しません。Ubuntu 22.04 / 24.04 系の小さなインスタンスで始められます。最低ラインは 1 GB RAM 程度、provider CLI や長時間セッションを動かすなら 2 GB 以上あると余裕があります。無料枠を使う場合は、スリープするか、ディスクが永続化されるか、長時間 SSH が切られないかを確認してください。

リモートサーバーの firewall / security group はシンプルにします。

- SSH だけ許可します（`22/tcp`、または自分で変更した SSH port）
- `47777` / `47877` などの Hub port はインターネットに開けません
- nginx / Caddy / Cloudflare Tunnel などで Hub を外部公開しません

リモートサーバーに Linux 版 `many-ai-cli` を配置します。ユーザー単位で置くなら、たとえば次の形です。

```bash
mkdir -p ~/.local/bin
# GitHub Releases から many-ai-cli-<version>-linux-x64.zip をダウンロードして展開します。
mv many-ai-cli ~/.local/bin/many-ai-cli
chmod +x ~/.local/bin/many-ai-cli
echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.bashrc
source ~/.bashrc
many-ai-cli --version
```

使う provider CLI（`claude` / `codex` / `copilot` / `cursor-agent` / `grok`）もリモートサーバー側にインストールし、リモートサーバー側でログインを済ませます。AI セッションはリモートサーバー上で動くためです。

**B. Hub を固定 port の loopback で起動する**

最初の動作確認は、普通の SSH shell で構いません。

```bash
mkdir -p ~/work
cd ~/work
many-ai-cli serve --port 47777
```

普段使いでは Linux の Hub を `tmux` / `screen` / `systemd` で常駐させます。手作業で一番分かりやすいのは `tmux` です。

```bash
tmux new -s many-ai-cli
cd ~/work
many-ai-cli serve --port 47777
```

`Ctrl+B` のあと `D` で tmux から抜けられます。あとで戻るときは:

```bash
tmux attach -t many-ai-cli
```

Hub が loopback にだけ bind していることを確認します。

```bash
ss -ltnp | grep ':47777'
```

期待値は `127.0.0.1:47777` です。`0.0.0.0:47777` やリモートサーバーの public IP が見えた場合は、そのまま接続せず設定を直してください。

token を確認します。

```bash
awk '/^token:/{print $2}' ~/.many-ai-cli/config.yaml
```

**C. Windows 側に SSH 接続先を保存する**

`%USERPROFILE%\.ssh\config` を作成または編集します。

```sshconfig
Host remote-host
  HostName remote.example.com
  User ubuntu
  Port 22
  IdentityFile ~/.ssh/id_ed25519
  ServerAliveInterval 30
```

PowerShell から接続確認します。

```powershell
ssh remote-host
```

毎回パスワードを聞かれる場合は、先に SSH 鍵認証を設定してください。パスワード認証でもトンネル自体は張れますが、鍵認証の方が安定します。

**D. SSH トンネルを開く**

Windows PowerShell で次を実行します。

```powershell
ssh -N -T `
  -o ExitOnForwardFailure=yes `
  -o ServerAliveInterval=30 `
  -L 127.0.0.1:47777:127.0.0.1:47777 `
  remote-host
```

このウィンドウは開いたままにします。手元ブラウザとリモートサーバー上の Hub をつなぐ専用ケーブルだと思ってください。

Windows のブラウザで次を開きます。

```text
http://127.0.0.1:47777/?token=<リモートサーバーで確認したtoken>
```

`127.0.0.1` をリモートサーバーの IP アドレスに置き換えないでください。ブラウザは必ず手元 PC の転送 port に接続します。

**任意: ローカル `.cmd` でトンネル起動をショートカットする**

毎回 SSH コマンドを打ちたくない場合は、Windows 側に `connect-many-ai-cli.cmd` のようなファイルを自分で作れます。このファイルには token を保存せず、実行時に SSH 経由でリモートサーバーから token を読み取ってからブラウザを開きます。

```batch
@echo off
set HOST=remote-host
set PORT=47777

for /f "tokens=2" %%T in ('ssh %HOST% "cat ~/.many-ai-cli/config.yaml" ^| findstr /b token:') do set TOKEN=%%T
if "%TOKEN%"=="" (
  echo Failed to read Hub token from %HOST%.
  pause
  exit /b 1
)

start "many-ai-cli tunnel" ssh -N -T -o ExitOnForwardFailure=yes -o ServerAliveInterval=30 -L 127.0.0.1:%PORT%:127.0.0.1:%PORT% %HOST%
timeout /t 2 >nul
start "" "http://127.0.0.1:%PORT%/?token=%TOKEN%"
```

切断するときは `many-ai-cli tunnel` のウィンドウを閉じます。Hub を `tmux` / `screen` / `systemd` で常駐させていれば、切れるのは SSH トンネルだけで、リモートサーバー側の Hub とセッションは残ります。

**launcher なし構成でつまずきやすい点**

- **ブラウザが 403 / 404 / blank になる** — token が違うか、Hub 再起動後の古い token を使っています。リモートサーバー側で token を取り直してください。
- **HTML は出るがターミナルがつながらない** — local port と remote port は必ず同じ番号にします。例: `47777:127.0.0.1:47777`。
- **`ssh: bind: Address already in use`** — 手元 PC でその port が使用中です。リモートサーバー側 Hub と SSH トンネルの両方を同じ別 port に変えてください。
- **ファイルが見つからない** — Hub はリモートサーバー上で動いています。作業リポジトリはリモートサーバー側に clone / 配置してください。
- **無料枠サーバーが切断された** — SSH をつなぎ直し、必要に応じて tmux / screen / systemd の Hub を復帰してください。

---

## スマホから使う（iPhone / Android）

> **注意（ベータ／ドラフト版）** — スマホ向け UI は v0.3.x で試験提供中です。レイアウト・操作感・通知の挙動は今後のバージョンで変更される可能性があります。フィードバックは GitHub Issue でお願いします。

Hub UI はモバイル対応済みです（レスポンシブレイアウト・タッチ向けボタンサイズ・Esc/Ctrl/矢印のモバイルキーパネル・PWA 対応）。スマホのホームと一覧は、実行中の経過分を出し、検索は動いているセッションと最近の会話の両方を絞ります。ただし Hub は `127.0.0.1` にのみ bind するため、**同一 Wi-Fi でも PC の LAN IP を開く方法では届きません**（これは設計どおりの挙動です）。スマホからはリモート PC アクセスと同じパターン、つまり **SSH ローカルフォワードで「スマホ自身の `127.0.0.1`」を Hub に向ける** 方法を使います。外部公開は不要です（そもそもサポート対象外です）。

**スマホ側に必要なもの**

- ローカルポートフォワード対応の SSH クライアントアプリ（例: [Termius](https://termius.com/) — 無料プランで十分）
- 通常のブラウザ（Safari / Chrome）

### A. 同一 Wi-Fi の自宅 PC に接続する

1. Hub を動かす PC 側で SSH サーバを有効化する
   - Windows: 設定 → システム → オプション機能 → **OpenSSH サーバー** を追加し、`sshd` サービスを開始
   - macOS: システム設定 → 一般 → 共有 → **リモートログイン**
   - Linux: `sshd` を導入・有効化
2. Termius に PC をホスト登録（LAN IP 例: `192.168.x.x`、PC のユーザー。鍵認証推奨）
3. **Port Forwarding** ルールを追加: 種別 **Local**、スマホ側 `127.0.0.1:47777` → 転送先 `127.0.0.1:47777`
4. トンネル接続後、スマホのブラウザで `http://127.0.0.1:47777/?token=<token>` を開く（token は PC 側の `serve` 出力か `~/.many-ai-cli/config.yaml` から取得）
5. 共有メニュー → **ホーム画面に追加** で PWA 化 — 以後はアプリ感覚でアイコンから起動できます

### B. リモートサーバーに接続する

A と同一手順で、Termius のホストをリモートサーバーにするだけです。自宅 PC の Hub と併用する場合は、接続先ごとにスマホ側ポートを分けてください（次節）。

### 複数 Hub を使うときのポート割り当て

トンネルはスマホ側の listen ポートを占有し、自身の Hub が動いている PC ではローカル `47777` がすでに使用中です。そこで **接続先ごとにスマホ側ポートを固定で割り当てます**:

| 接続先 | スマホ側 URL | Termius の Local Forward |
|---|---|---|
| 自宅 PC | `http://127.0.0.1:47777/?token=<PC側token>` | `47777` → `127.0.0.1:47777` |
| リモート | `http://127.0.0.1:47778/?token=<リモート側token>` | `47778` → リモートの `127.0.0.1:47777` |

Hub 自体はどこでも `47777` のままで構いません。変えるのはスマホ手元の listen ポートだけです。1つのスマホ側ポートを複数 Hub で使い回すことは推奨しません: ブラウザはポート番号込みでオリジンを区別するため、使い回すと別々の Hub が PWA・service worker・キャッシュ・`localStorage` を共有してしまい、トンネル切り替え後の token 不一致事故も起きます。ポートを分ければ「自宅」「リモート」2つの独立したホーム画面アイコンとして干渉なく併用できます。

### モバイル利用の注意点

#### 定型指示の共用とルーティン

セッションの **CLI / チャット** タブで表示を選べます。チャットは分類済みの思考を隠し、進捗の記録を折りたたみます。CLI はターミナルを表示します。選択はブラウザ内で PC・スマホ別に記憶し、切り替えても閲覧位置を保ちます。切替で別の AI セッションは起動しません。

入力欄の定型指示ボタンから、**同じ Hub に接続した** PC とスマホで保存済みの指示を使えます。一覧を開いたときや画面へ戻ったときに更新を取得します。編集中の内容を保持し、別端末の変更と競合した場合は、どちらの一覧を残すかを明示的に選びます。

サイドバーまたはスマホのホームから **ルーティン** を開き、指示・作業フォルダー・利用する AI を保存します。内容を確認して **今すぐ実行** すると、既存の権限設定で新規セッションが起動します。履歴にはその回の指示と受信した結果が残り、有効にした完了通知からも同じ実行回へ戻れます。「終了」は終了信号を受け取った意味で、依頼の全項目の成功を保証する表示ではありません。結果が届かない場合はセッションを開いて確認できます。結果本文の保存上限は 1 回あたり 256 KiB です。Claude Code と Codex では、終了信号を端末の文字ではなく CLI の記録（transcript）から取ります。Claude Code で `/clear`・`/new`・`/resume` をしたあとは、Hub が新しい記録を知るまで端末の信号も数えます。Claude Code のステータスバーを出していればすぐ元に戻り、出していなければその会話の間はそのままです。

毎日・平日の予定は選んだタイムゾーンで動き、Hub とホスト PC の稼働が必要です。停止中に過ぎた予定はスキップし、同じルーティンの実行中は重複起動しません。スマホがオフラインの間は実行できないため、再接続後に操作を再試行してください。Push は従来どおり明示的な有効化と対応ブラウザが必要です。共用範囲は同じ Hub 内で、別の Hub とは同期しません。タイムゾーンの規則は Hub に同梱した IANA のデータベース（2026f）を使い、どの OS でも同じです。名前は一覧のとおりの綴り（`Asia/Tokyo` など）で書きます。

#### 接続について

- **iOS はバックグラウンドのアプリを凍結する** ため、Termius を裏に回すとしばらくしてトンネルが切れます。ホスト側のセッションは動き続けるので、Termius を開き直せば再接続され、PWA は続きから使えます。
- **Web Push**（設定で有効化・購読済みの場合）はトンネル切断中でも通知自体は届きますが、通知から Hub を開くにはトンネルの再接続が必要です。
- token は `config.yaml` に保存され、`token:` を変えるか消すまで Hub を再起動しても変わりません。ブラウザが 403 になったら最新の token を取り直してください。

### トンネル切断中でも承認通知を受け取る（ntfy / webhook）

Web Push はブラウザ購読が必要でトンネルが切れると届かなくなります。**ntfy** はアウトバウンド HTTP push サービスです。Hub が ntfy サーバへ POST し、スマホの ntfy アプリが受信します。トンネルの維持は不要です。

**セットアップ（ntfy — もっとも手軽）**

1. スマホに [ntfy アプリ](https://ntfy.sh/) をインストール（iOS / Android 共に無料）
2. Hub の設定パネル → **ntfy / webhook 通知** → **設定...** をクリック
3. **+ ntfy を追加** をクリック。URL はデフォルトの `https://ntfy.sh` のままで OK（セルフホストの場合は URL を変更）
4. トピック欄の **自動生成** ボタンをクリックしてランダムなトピック名を生成し、**保存** をクリック
5. ntfy アプリで同じトピック名（`anyaicli-xxxx`）を購読する
6. **テスト送信** をクリックしてスマホに通知が届くか確認する
7. イベント欄の **承認待ち** にチェックが入っていることを確認（デフォルト ON）

Hub の token はペイロードに **一切含まれません**。トピック名が唯一の共有秘密情報になります。十分な長さのランダム文字列を使ってください（自動生成ボタンで生成されるものが適切です）。

**承認** のイベントでは、通知に **Approve**（承認）と **Reject**（却下）のボタンが付きます。このリンクは Hub の token も PIN も無しに、120 秒の間その承認に答えられます。その間に通知を読んだ人なら誰でも使えます（危険度が高い承認には Approve のボタンを付けません）。このボタンは ntfy のサーバーの URL が `https` のときだけ付け、`http` のサーバーでは **Open** だけを付けます。通知は redirect を追いません。

**汎用 webhook**

**+ webhook を追加** をクリックし、`{"title":"...", "body":"..."}` の JSON を POST で受け取れる URL を入力してください。Discord webhook・Slack incoming webhook・自作中継サーバなどが利用できます。

---

## ターミナル / シェルから直接起動したい場合

CLI 派の人や、シェル統合・自動化を組みたい人向けの代替手段です。Hub UI の「+ 新しいセッション」と機能的には同等で、好みで使い分けてください。

### 方法 A: provider 直指定

```powershell
many-ai-cli claude      # Hub 未起動なら自動でバックグラウンド起動してから Claude を起動
many-ai-cli codex       # 同上
many-ai-cli copilot     # 同上（インストール済み GitHub Copilot CLI を使用）
many-ai-cli cursor-agent # 同上（インストール済み Cursor Agent CLI を使用）
many-ai-cli grok        # 同上（インストール済み Grok Build CLI を使用）
many-ai-cli opencode    # 同上（インストール済み opencode を使用）
many-ai-cli command-code # 同上（インストール済み Command Code を使用）
```

`many-ai-cli serve` を事前に実行しておく必要はありません。

### 方法 B: wrap サブコマンド（デバッグ用）

```powershell
many-ai-cli wrap claude
many-ai-cli wrap codex
many-ai-cli wrap copilot
many-ai-cli wrap cursor-agent
many-ai-cli wrap grok
```

方法 A と機能は同じですが、内部実装の確認やデバッグ用途に使います。

### 方法 C: 透過モード（`MANY_AI_CLI_AUTO`）

シェルで一度だけ初期化しておくと、普段の `claude` / `codex` / `copilot` / `cursor-agent` / `grok` コマンドがそのままラッパー経由で起動されるようになります。

> `many-ai-cli shell-init` は **POSIX シェル（bash / zsh）専用** の関数定義を出力します。PowerShell 用のスニペットは出力しません（後述の代替手順を参照）。

```bash
# シェル起動時に 1 回だけ実行（bash / zsh）
eval "$(many-ai-cli shell-init)"

# 監視したいセッションだけ環境変数を ON にする
export MANY_AI_CLI_AUTO=1
claude    # ← 自動でラッパー経由・Hub 未起動なら自動起動
codex     # ← 同上
copilot   # ← 同上
cursor-agent # ← 同上
grok      # ← 同上
```

`MANY_AI_CLI_AUTO=1` が設定されていないシェルでは、`claude` / `codex` / `copilot` / `cursor-agent` / `grok` はそのまま元のコマンドとして動作します。グローバルな `.bashrc` 等は改変しません。

GitHub Copilot 対応は、公式 CLI を PTY 内で起動するだけです。`many-ai-cli` は GitHub OAuth token / PAT / Copilot credential を読み取り・保存・代理利用しません。

Cursor Agent 対応は、公式 `cursor-agent` CLI を PTY 内で起動するだけです（サインイン済みであることを前提とします）。`many-ai-cli` は Cursor のセッショントークンや認証情報を読み取り・保存・代理利用しません。

Grok 対応は、公式 `grok` CLI（xAI の Grok Build CLI）を PTY 内で起動するだけです（grok.com ログイン済みであることを前提とします。利用には SuperGrok または X Premium+ のサブスクリプションが必要です）。`many-ai-cli` は xAI のセッショントークンや認証情報を読み取り・保存・代理利用しません。

#### OS 別の自動化設定例

**PowerShell（Windows）**

`$PROFILE` に以下を追記してください（`shell-init` は PowerShell 非対応のため、関数を直接定義します）。

```powershell
if ($env:MANY_AI_CLI_AUTO -eq '1') {
    function claude { many-ai-cli claude @args }
    function codex  { many-ai-cli codex  @args }
    function copilot { many-ai-cli copilot @args }
    function cursor-agent { many-ai-cli cursor-agent @args }
    function grok { many-ai-cli grok @args }
}
```

Windows Terminal のプロファイル側で `MANY_AI_CLI_AUTO=1` をセットしておけば、そのタブだけ透過モードになります。

```jsonc
{
  "name": "AI Watch",
  "commandline": "pwsh.exe -NoExit",
  "environment": { "MANY_AI_CLI_AUTO": "1" }
}
```

**iTerm2（macOS）**

- Profiles → Environment → Variables: `MANY_AI_CLI_AUTO=1`
- Profiles → General → Send text at start: `eval "$(many-ai-cli shell-init)"`

**tmux（全 OS 共通）**

```bash
# ~/.tmux.conf
set-option -g default-command "MANY_AI_CLI_AUTO=1 bash -c 'eval \"$(many-ai-cli shell-init)\"; exec bash'"
```

---

## サブコマンド一覧

| コマンド | 説明 |
|---|---|
| `serve [--open] [--port N]` | Hub を起動。`--open` でブラウザを自動で開く |
| `connect --profile <名前> \| --last` | 保存済みランチャープロファイルでリモート Hub にターミナルから接続（ランチャー `.exe` を使わない SmartScreen 回避導線） |
| `claude [args...]` | Claude Code を Hub 経由で起動 |
| `codex [args...]` | Codex CLI を Hub 経由で起動 |
| `copilot [args...]` | GitHub Copilot CLI を Hub 経由で起動 |
| `cursor-agent [args...]` | Cursor Agent CLI を Hub 経由で起動 |
| `grok [args...]` | Grok Build CLI を Hub 経由で起動 |
| `opencode [args...]` | opencode を Hub 経由で起動 |
| `command-code [args...]` | Command Code を Hub 経由で起動 |
| `provider add \| list \| remove \| test` | AI CLI の登録・一覧・削除・試し実行（[独自の AI CLI を足す](#独自の-ai-cli-を足す上級者向け)参照） |
| `wrap <provider> [args...]` | 任意 provider をラップ（デバッグ用） |
| `shell-init` | 透過モード用のシェル関数スニペットを出力 |
| `status` | Hub の起動状態を表示 |
| `stop` | Hub を停止 |
| `log-clean <session.jsonl>` | セッション履歴からクリーン transcript を生成 |
| `uninstall [--purge]` | 設定・ログを削除してアンインストール。`--purge` でバイナリ本体も削除 |

---

## Hub UI

ブラウザで `http://127.0.0.1:47777/?token=<token>` を開きます。

![many-ai-cli ダッシュボード](assets/readme-dashboard.png)

```
┌─ MANY-AI-CLI  [1][0][6] │ ● Claude:2  ● Codex:5            [設定] ─┐
├──────────────────────────┬──────────────────────────────────────────────┤
│ [+ 新しいセッション]     │ ● Codex  cwd: C:\src\many-ai-cli   [↑最上部へ]│
│ 📁 many-ai-cli  [1][0][6] │ ターミナル出力 — Windows PowerShell          │
│ ─────────────────────── │                                              │
│ 📌 #7 ● Codex 実行中  × │   (xterm.js のターミナル出力)               │
│    最終応答: 00:11:57   │                                              │
│    docs/local/plan_…    │                                              │
│                         │                                              │
│ #6 ● Codex スタンバイ × │                                              │
│    最終応答: 00:05:48   │                                              │
│    docs/local/plan_…    │   ┌─ 承認（waiting 時のみ表示）──────┐     │
│                         │   │ Command: npm install axios          │     │
│ #4 ● Claude スタンバイ  │   │ Risk: MEDIUM                        │     │
│    最終応答: 23:00:38   │   │ [YES (y)] [NO (n)]                  │     │
│    基本的にローカル実…  │   └─────────────────────────────────────┘     │
│                         │ ─────────────────────────────────────────── │
│   …(以下省略)…          │ [📎] 入力欄  auto mode on (shift+tab)        │
│                         │      [送信] [🪄] [/clear] [/model] [/]       │
└──────────────────────────┴──────────────────────────────────────────────┘
  ヘッダーの [1][0][6] は左から「実行中 / 承認待ち / スタンバイ」のセッション数
```

### 画面構成

- **ヘッダー**（狭い画面・タッチ操作の画面・別窓のみ。幅の広いマウス操作の画面ではヘッダー帯はなく、ロゴと操作ボタンはサイドバー最上段、下のチップは `設定` ボタンの横に出ます）
  - 状態サマリチップ `[実行中][承認待ち][スタンバイ]`（承認待ち > 0 のときは点滅）と、プロバイダ別接続数 `Claude:N / Codex:N`
- **左サイドバー（セッション一覧）**
  - 上部: `+ 新しいセッション` ボタン（クリックで spawn ダイアログを開く）。provider 一覧の末尾 **AI CLIを追加** は **設定 → AI CLI連携** と同じ追加ダイアログを開く
  - **保存した設定**: 新しいセッションの画面で AI・フォルダ・モデル・契約・承認のしかた・最初の指示などを入れ、下の **「☆ 設定を保存」** で名前を付けると、一番上の AI の一覧に **「保存した設定」** として並びます。次からは一覧でその名前を選ぶと欄に中身が入り、確かめてから **「起動」** を押します（選んだだけでは起動しません）。`×` か Delete キーで消せます。1 件も保存していなければ、一覧は AI だけです。契約が無くなったなど、今は選べない設定があれば知らせます。保存は 20 件までで、超えると一番下の物が外れます
  - 起動 cwd 直下の **プロジェクトフォルダ単位**でグルーピング表示。フォルダ名横にもセッション数チップと Files 導線
  - 各セッションカード: `×`（閉じる。実行中は確認してから AI を止める。止まったカードは確認しない）／ プロバイダ色のドット ＋ 番号 ＋ 状態バッジ（実行中 / スタンバイ / 待機中 / エラー / 切断）／ Git ブランチバッジ（取得できる場合）／ 直近の出力プレビュー
  - カード右クリックで Git ビューを開く、Files タブを開く、セッションをアクティブ化、セッションIDコピーが可能
  - エラーのセッションも一覧に残ります（手動で `×` を押すまで保持）
  - **最近の会話**: 閉じたり止まったりした会話（× で閉じた・many-ai-cli を閉じた・Hub が落ちた・AI が自分で終わった）は、セッション一覧のタブの列にある **🕘 のタブ** に新しい順で全部残ります。カードには、最初の依頼文（題名）、フォルダと時刻、最後のやり取り 1 行、前に居たタブが出ます。**カードを押すと、前に居たタブへ切り替わって、同じフォルダで続きから開き**、何も送らずに入力を待ちます。別のタブで開くときは、そのタブへドラッグします（前のタブの記録が無い会話は、直前に開いていた作業のタブで開きます）。続きから開けるのは Claude Code・Codex CLI・Antigravity・OpenCode・Grok Build・GitHub Copilot CLI・Cursor Agent です。どの会話か 1 つに決められないときは、勝手に選ばず候補を出します。続きから開けないカードは、前のやり取りを表示して **「要約で始める」** を出します。承認の確認を飛ばす設定で立てた会話には **「確認スキップ」** の札が付き、立ち上げる前にもう一度確かめます。見出しの件数（最初は 20）を打ち替えると古い会話まで遡れ、欄に名前やリポジトリ名を打つと絞れます（`*` と `?` が使えます）。📌 を押した会話は上に固定されます。コマンド（`/model` など）しか打っていないと分かる会話は出ません
  - 下部の固定フッターは `設定` のみです。開くたびに既存の一般設定が初期表示されます。設定ナビの `Usage` で契約残量・リンク、`Hub` で外部公開・スマホ接続（QR）・Hub の停止・バグ報告を利用できます。他の設定も同じナビ（基本 / 接続・契約 / 入力 / 承認・通知 / 保守）から選べます。左上の検索欄で項目を絞り込め、`閉じる` ボタンか Esc で閉じます
- **右ペイン（ターミナル + 入力）**
  - 上部バー: アクティブセッションのプロバイダ・cwd、`↑最上部へ`（PTY バッファの先頭にスクロール）
  - 中央: xterm.js でリアルタイム描画される PTY 出力
  - 下部: 入力欄（複数行可）、添付・送信・スラッシュコマンドピッカー（`/clear`, `/model`, `/`）、auto mode 切替ヒント `shift+tab`
- **タブ**: Terminal / チャット / マルチ / Files / Git / Review を同じメイン領域で切り替え。Files / Git / Review は遅延ロードされ、Hub 再起動後の復元にも対応
- **チャット**: ライブ PTY ストリームからユーザー入力、AI 出力、承認、添付を会話形式に整形。ターミナルと並べたいときは、マルチでターミナルのペインの隣にチャットのペインを置く
- **マルチタブ**: 複数セッションをグリッドで表示し、フォーカス中ペインへ入力・リサイズ・承認 UI を連動
- **承認アクションバー**: 承認待ちが発生すると入力欄の上に表示。単一質問はボタン、複数質問は縦積みの選択肢と「Submit all」でまとめて送信
- **アクションバーを畳む**: `✕` でアクションバーを入力欄のすぐ上の 1 行の帯に畳み、帯を押すと開く。畳んでいる間はキー入力が端末へ送られ、承認は保留のまま。ただし、高リスクの承認を畳んでいる間の空の Enter（入力欄が空のままの送信ボタンも）だけは送らず、帯を開くよう案内する
- **Files タブ**: 左にファイルツリー、右に Markdown / コードプレビュー。パスコピー、OS で開く、移動、リネームなどをコンテキストメニューから実行可能。ターミナルを見ているときにタブを押すと、端末を隠さず CLI の隣へ分割ペインとして開く（境界線をドラッグして幅を変更、ペインを閉じると元に戻る）。そのペインで選んだファイルは中央のプレビューモーダルで開き、別ウィンドウにもできる
- **Git タブ**: 読み取り専用の commit 履歴、ref 切替、commit 詳細、変更ファイル、diff プレビュー、コピー操作を提供。`Commit all` は Review 後にローカル commit のみ実行し、push はしない
- **Review タブ**: 作業ツリーまたは AI の 1 ターン単位で per-file diff を表示し、Git タブと同じ `Commit all` / push を提供。Files タブの + メニューやチャットのターンの「Review」リンクからも開け、どの入口からでも同じタブが開く。セッションの cwd が git リポジトリでない場合は diff の代わりに案内文を表示する
- **ターミナル直接入力との同期**: ターミナル側で `y` / `n` 等を直接タイプして承認を解決した場合、アクションバーは自動で消えます
- **ファイル / 画像添付**: ペースト・D&D で添付エリアに置くと、送信時にローカルファイル化して PTY に inject されます
- **ステータスバー（最下部）**: 右ペインの最下段に、アクティブセッションのトークン・コスト・コンテキスト使用率などを 1 行で表示します。スマホではふだん出さず、危険域のときだけ入力欄の上に知らせを出します。詳細は下記「ステータスバー（最下部）」を参照（設定パネルで表示 ON/OFF を切替可能）

### 使い方メモ

- **承認**: AI CLI が承認を求めると、入力欄の上にアクションバーが表示されます。ボタンをクリックするか、`←` / `→` で移動して `Enter` で確定します。複数質問の承認では、各セクションを選択してまとめて送信します。
- **チャット / マルチ**: 統合タブバーで、ターミナルから会話履歴、またはターミナルやチャットなどを並べるマルチペインへ切り替えます。
- **Files**: プロジェクトグループの Files 導線をクリックするか、セッションカードを右クリック → Files タブを開く。右ペインでファイルをプレビューし、コンテキストメニューからコピー / 開く / 移動 / リネームを実行します。
- **Git**: ブランチバッジをクリックするか `Ctrl+Shift+G` で現在のセッションの Git ビューを開きます。Commit all は working tree 全体を `git add -A` でステージし、Review 後にのみ `git commit` を実行します。
- **ターミナル入力**: 入力欄に直接タイプして `Enter` で送信します。改行は `Shift+Enter`。入力欄に文字があるときの Esc は下書きを残します。
- **ファイル / 画像添付**: ファイルを添付エリアにペースト（`Ctrl+V`）または D&D すると、ローカルファイルパスの参照がセッションへ inject されます。
- **音声入力**: 🎤 ボタンをクリックまたは `Alt+V` で音声入力を開始 / 停止します。エンジン選択や詳細は [音声入力](#音声入力) セクションを参照してください。
- **Spawn**: **+ 新しいセッション** をクリックすると、ブラウザから新しい AI CLI セッションを起動します。一覧にない CLI は、provider 一覧の末尾 **AI CLIを追加** か **設定 → AI CLI連携** から、表示名と実行ファイルだけで登録できます。検証や保存に失敗しても入力は残ります。新規セッションから保存した場合は、追加した CLI が選ばれた状態に戻ります。行の **複製** から、既存の CLI をひな形にして新しい CLI を追加できます（コピーの表示名には「(コピー)」が付きます）。

  **このセッションを専用の git worktree で動かす** にチェックを入れると、セッションは `<repo>/.git-worktrees/` の下の `many-ai/…` branch で動き、`user_prefs.spawn.worktree_cleanup: delete` のときは、閉じた時点で未コミットの変更が無く、branch が手元の HEAD か、今の branch の上流（最後に fetch した時点のもの）に取り込まれていればその worktree を消し（branch は残します）、閉じた時点で未取り込みだったものは Hub を起動するたびに判定し直します。Hub は自分では fetch しません。リモートで取り込んだ後は、Git ビューか自分の Git で fetch すると、次の判定で消えます。GitHub の squash / rebase での取り込みは commit が変わるため取り込み済みと判定できず、worktree は残ります。
- **AI の起動シェル（Windows）**: **設定 → セッション → AI の起動シェル** で、**標準（自動）**（現在の直接起動と `.cmd` 互換動作）、通常の profile を読み込んでから選択した CLI を起動する **PowerShell 7（pwsh）**、または選択した `cmd` から起動する **コマンドプロンプト（cmd）** を選びます。新規の対話型 AI セッションに適用されます。

  既存セッション、通常の Shell／headless セッション、更新・保守、Usage・ログイン補助、AI が実行するコマンド用 shell は対象外で、性能向上は保証しません。未対応・解決不能の選択肢は理由とともに表示され、その方式での起動はフォールバックせず失敗します。未解決の `.cmd` shim を明示モードで使う際は、パスの空白や、空・空白入り・末尾 `\`・cmd メタ文字を含む引数が原因で拒否される場合があります。その場合は標準（自動）かネイティブ実行ファイルを選んでください。
- **組み込み provider の編集・無効化**: **設定 → AI CLI連携** の一覧行から編集・無効化 / 有効化できます。編集内容は組み込み定義自体を書き換えず、その上に override として保存されます。組み込み定義に値がある項目は、今のところ空にして保存できません（引数の一覧を空にする、文字の欄を空にする、など）。保存は拒否され、編集画面に項目名が出るので、元の値を残すか別の値を入れてください。保存のたびに新しい revision と自動バックアップが作られるため、誤編集やファイル破損で最後の正常な状態を失いません。行の **履歴** から revision とバックアップの一覧・整合性検証・復元ができ、同じ操作は UI が使えないときも `many-ai-cli provider backup list|verify|restore` と `many-ai-cli provider reset --distributed` から行えます。設定ファイル自体が壊れた場合は、履歴に「この CLI の設定ファイルが壊れています。壊れたファイルは保全済みです。戻す先を選んでください。」という通知と復元候補が表示されます。UI が使えないときは `many-ai-cli provider recover <provider-id> [revision|--list]` から復旧できます。Hub が動いている間は、組み込みの定義は画面からだけ変えられます。Hub の token だけを持つ要求（これらのコマンドを含む）からの組み込みの編集・無効化・初期化・復元・復旧は Hub が断るので、組み込みに対してこれらのコマンドを使うときは Hub を止めてから実行してください。provider の管理には画面か、ラップされたセッションの外の端末を使ってください。ほかの PC から http（暗号化なし）で開いた画面も、確認に要るヘッダーをブラウザが送らないため組み込みを変えられません。SSH の転送（`127.0.0.1`）か HTTPS で開いてください。
- **AI アイコンの文字と色**: 同じ編集ダイアログの **アイコン** 欄で、AI ごとにアイコンの文字（1〜2 文字）と色（`#RRGGBB`）を変えられます。空欄なら同梱の既定のままです。保存すると、セッションカード・サイドバー・統合タブバー・チャット・Usage のアイコンが再読込なしで一度に変わり、履歴ダイアログの **配布既定に戻す** で元に戻ります。図形（丸 / 角丸）は変えられません。文字の代わりに画像も選べます（**画像を選ぶ**。PNG / JPEG / GIF / WebP で 512 KB まで。SVG は受け付けません）。画像はアイコンの図形で切り抜かれ、縁取りの色は残ります。この AI を保存したときに反映され、**画像を外す** で文字の表示に戻ります。

### ステータスバー（最下部）

右ペインの最下段（「貼付 / D&D」の行の下）に、アクティブセッション 1 件分の状況を 1 行で表示します（設定パネルで表示 ON/OFF を切替可能）。サイドバーの下には入りません。左から右へ次のセグメントが並びます。取得できない項目は自動で非表示になります。

スマホ（720px 以下）では、ふだんは出しません。ctx 90% 以上・compact の発動間近・レート制限 90% 以上のときだけ、入力欄の上に 1 行の知らせを出し、押すと詳細を開きます。

```
"なるほどね…" │ 📁 many-ai-cli ⎇ develop │ tok ↑63.7k ↓1.1k │ ⛁ 100% │ $0.8134 · today $12.3460 │ ~$5.4/h │ ⏱ 8m 58s │ 🟢 │ ▶1 ⏸6
```

- **番号・状態・プロバイダとモデル・effort** — PC では右ペイン上の統合タブバーの左端に出ているため、この行からは外しています（「…」の詳細一覧には出ます）
- **作業ラベル** — 直近のユーザー入力または AI 出力の要約（薄字）
- **📁プロジェクト ⎇ブランチ ±git** — プロジェクトフォルダ名、Git ブランチ、変更ファイル数
- **ctx** — コンテキスト窓の使用率ゲージ。**緑 → 黄（80%）→ 赤（90%）と進み、赤は窓が満杯間近の危険信号です**。クリックで `使用量/上限` をコピー（モデルの上限が既知のときのみ表示）
- **tok ↑in ↓out** — 入力 / 出力トークン数。クリックで値をコピー
- **⛁** — プロンプトキャッシュのヒット率。高いほどコスト効率が良い状態です（高くても問題ありません・情報表示）
- **コスト** — 現在セッションの推定コストと当日累計（`· today …`）。クリックで全セッションの内訳ポップを表示します。コスト不明時は `$ —`
- **burn** — バーンレート（`$/h` または `tok/min`）。起動から 10 秒経過後に表示
- **⏱ 経過** — セッションの経過時間。実行中は `▷` でこのターンの経過時間も併記します
- **接続** — Hub との WebSocket 状態（🟢 接続 / 🟡 接続中 / 🔴 切断）
- **横断バッジ** — 全セッションの合計（▶ 実行中 / ⏸ スタンバイ / ⚠ 承認待ち）。⚠ をクリックすると承認待ちのセッションへジャンプします

> トークン・コスト関連のセグメント（ctx / tok / ⛁ / コスト / burn）は Claude / Codex セッションでのみ表示されます。Codex は CLI から正確な課金額を直接取得できないため、Stop hook 後に rollout の token_count を読み取り、many-ai-cli 側の価格表とモデル別 context 上限で計算した概算です。

---

## キーボードショートカット

| キー | 操作 |
|------|------|
| `Enter` | メッセージを送信 |
| `Shift+Enter` | 入力欄で改行 |
| `Tab` / `Shift+Tab` | 次 / 前のセッションへ切り替え |
| `←` / `→` | アクションバーのボタン間でフォーカス移動（アクションバー表示中・入力が空のとき） |
| `Enter` | フォーカス中のアクションバーボタンを実行 |
| `Alt+V` | 音声入力のON/OFFを切り替え |
| `Ctrl+Shift+G` | 現在のセッションの Git タブを開く |
| `Ctrl+Shift+F` | 現在のセッションの Files タブを開く |
| `Ctrl+V` | 画像を添付エリアにペースト |
| `Ctrl+C` | PTY に SIGINT を送信（テキスト選択中はコピー） |
| `Ctrl+D` | PTY に EOF を送信 |
| `Ctrl+O` | Claude Code の折りたたみ内容を展開 |
| `Ctrl+K` | コマンドパレットを開く（コマンド実行・セッション横断検索） |
| `Alt+1..9` | 対応する番号のセッションへ切り替え |
| `?` | キーボードショートカット一覧を開く |

---

## 音声入力

Hub UI の入力欄に音声でテキストを入力できます。

### エンジンの使い分け

- **ブラウザ内蔵** — Chrome / Edge の Web Speech API。**音声データは Google / Microsoft の認識サーバへ送信されます**。精度・反応速度は良好。プライバシーより精度・手軽さを優先する場面向け。
- **スマホからの利用** — Hub の音声入力エンジンを使わず、**スマホ OS の音声入力 / IME**（iPhone の場合は `Gboard` 等のサードパーティ IME も含む）を使う選択肢もあります。クラウド処理である点はブラウザ内蔵と同じですが、スマホは IME 経由のほうが反応が良いことが多いです。

要するに「精度・手軽さ優先 → ブラウザ内蔵 or スマホ IME」です。音声を外に出したくない場合は音声入力を `OFF` にして、キーボードで入力してください。

### 使い方

1. 設定パネル → **音声入力** で認識エンジン（`OFF` / `ブラウザ内蔵`）を選択
2. 🎤 ボタンをクリック、または `Alt+V`（macOS: `Option+V`）で録音開始
3. マイクに向かって話す
4. 認識テキストが随時入力欄へ挿入される
5. 入力欄の内容を確認して `Enter` で送信

> **ブラウザ内蔵**: Chrome / Edge（Web Speech API）
> 初回使用時にマイクへのアクセス許可が必要です。

> ⚠️ **プライバシー注意**: ブラウザ内蔵認識では、録音された音声は **ブラウザベンダー（Google / Microsoft）の音声認識サーバへ送信されます**。Hub は音声を受け取りません。詳細は「セキュリティ → 外部への通信について」を参照してください。

### 自動送信トリガー

設定パネル → **自動送信トリガー** を ON にして送信フレーズを設定すると、音声認識または手入力でフレーズが末尾に検出されたとき自動的に送信されます。

**例**: フレーズを `送信実行` に設定した場合
- 「バグを修正して**送信実行**」と発話 → 「バグを修正して」が自動送信される
- 入力欄に `バグを修正して送信実行` と入力 → 「バグを修正して」が自動送信される

フレーズ自体は PTY・AI には送られません。

### 終了検知の待ち時間

設定パネル → **音声入力** で「終了検知の待ち時間」を変更できます。これはブラウザ内蔵認識だけの設定です。Chrome の音声認識が無音で自動終了した後でも、直近の発話から指定秒数以内なら認識を再開します。

### トラブルシューティング

ブラウザ内蔵認識が動かない場合（ボタンを押しても反応しない・マイクは拾っているがテキストが出ない）は、以下の順で試してください。

1. **Chrome を完全に再起動する**（全ウィンドウを閉じて再起動）。Chrome 内部の音声認識状態が stuck することがあり、再起動で解消するケースが多いです。
2. 改善しない場合は、Chrome のアドレスバーに `chrome://settings/content/all?searchSubpage=127.0.0.1` を貼り付け、`127.0.0.1` のマイク権限をリセットして再度「許可」する。
3. それでも動かない場合は、同じ画面からサイトデータを全削除する。

> シークレットモードで同じ Hub URL を開いて音声入力が動く場合は、通常プロファイルの Chrome 内部状態が原因です。上記手順で復旧します。

設定パネル → **音声入力** の「診断」ボタンで症状の確認とログのコピーができます。


---

## 設定ファイル

初回起動時に自動生成されます。

| OS | パス |
|---|---|
| Windows | `%USERPROFILE%\.many-ai-cli\config.yaml` |
| macOS / Linux | `~/.many-ai-cli/config.yaml` |

```yaml
hub:
  port: 47777               # デフォルトポート（衝突時は 47778, 47779... と自動探索）
  auto_shutdown: true       # true = Hub との接続が切れたラッパーは CLI を終える。false = Hub が応答しない間は再接続を待つ
  log_dir: ""               # 空 = ~/.many-ai-cli/logs
  idle_timeout_min: 60      # アイドル状態のセッションを自動切断するまでの分数（0 = 無効）
  wrapper_reconnect_grace_sec: 3600  # Hub クラッシュ / 再起動時に wrap セッションが復帰を待つ秒数（0–86400）

ollama:
  base_url: ""              # 空 = http://localhost:11434。別ホストの Ollama を使う場合は例: http://<host-ip>:11434


log:                        # hub.log のローテーション設定（サイズ基準）
  enabled: true
  max_size_mb: 10           # 1 ファイルの上限サイズ
  max_backups: 3            # 保持するローテーション後ファイル数
  compress: false           # ローテーション後に gzip 圧縮するか

token: ""                   # 空 = 起動時にランダム生成（再起動しても URL は変わらない）
```

`token` をリセットしたい場合は `token:` 行を削除して Hub を再起動してください。

`ollama.base_url` は、Hub プロセスから見た Ollama daemon の接続先です。Hyper-V / WSL / Docker / 別 PC など方式は問いません。many-ai-cli が動く側から HTTP で到達できる URL を指定すると、モデルピッカーの `[Ollama Local]` 一覧取得は `<base_url>/api/tags` を使い、Ollama route で起動した Claude Code / Codex も同じ接続先へ向かいます。`base_url` には `/v1` や `/api/tags` を付けないでください。Codex 用の `/v1` は Hub が自動で付けます。

> このほか `approval` / `spawn` / `slash_cmd_sources` / `approval_pattern_sources` / `approval_profiles` / `user_prefs` セクションが UI 操作によって自動追記されることがあります（手書き不要）。

### 設定の保存場所

設定は 3 つのカテゴリに分かれます。

| カテゴリ | 例 | 保存先 |
|---|---|---|
| **D1: UI 表示状態**（端末ごとが自然） | サイドバー幅 | ブラウザの **localStorage** |
| **D2: ユーザー機能設定**（端末 / ポート間で共有） | テーマ（自分で足したテーマを含む）、フォントサイズ、言語、音声、トリガー、通知音、承認の自動切替、クイックコマンド、利用リンク、お気に入り、セッション順、spawn 既定値 | `~/.many-ai-cli/config.yaml` の `user_prefs:`（`GET/PUT /api/user-prefs` で読み書き） |
| **D3: サーバ運用設定** | hub ポート、ログ設定、承認の有効 / 無効、スラッシュコマンドソース、承認パターンソース、token | `~/.many-ai-cli/config.yaml`（直接編集または専用の設定 UI） |

`user_prefs:`（D2）はブラウザの localStorage ではなくサーバ側に保存されるため、ポート変更（例: WSL ランチャーが 47777 から 47877 へ移る）でも維持されます。

音声入力の認識エンジン（`OFF` / `ブラウザ内蔵`）だけは端末ごとに自然な設定のため localStorage に保存され、`user_prefs` では同期しません。端末ごとに選べます。

初回ロード時、ブラウザはサーバから D2 の値をミラーします。以降の変更は localStorage（キャッシュ）とサーバの両方へ同時に書き込まれます。既存の localStorage 値は初回に自動でサーバへ反映されます。

承認検出パターンは provider ごとに `official` / `custom` プロファイルを持ちます。`official` は GitHub 上の `resources/approval-patterns/{claude,codex,copilot,cursor-agent,opencode,grok,command-code,common}.md` から起動時に取得・キャッシュされ、`custom` はユーザー編集用です。

カスタム通知音は `~/.many-ai-cli/notify_sound_custom.bin` にバイナリファイルとして保存され、MIME タイプは `user_prefs.notify_sound.custom_mime` に記録されます。

---

## 画像転送

Hub UI から wrap セッションへ画像ファイルを送信できます。

### 操作手順

1. `many-ai-cli serve` を起動
2. ブラウザで Hub UI を開く
3. セッションカードを選択した状態で、画像を以下のいずれかの方法で送信:
   - **ペースト**: `Ctrl+V`
   - **ドラッグ&ドロップ**: サイドバー下部の枠にドロップ
   - **クリック選択**: 枠をクリックしてファイルダイアログを開く
4. Hub が `~/.many-ai-cli/attachments/<session-id>/` に保存し、PTY へパスを注入
   - Claude: `@<保存パス>` 形式
   - Codex: `<保存パス>` 形式

### シェルで ssh した先へ送る

シェルのセッションで `ssh` して別のマシンの AI CLI を使っていると、この PC に保存したパスは ssh 先から開けません。その場合は添付欄の **📤 送り先** に ssh の接続先（`~/.ssh/config` の Host 名、`user@host`、`ssh://user@host:port`）を入れます。

- 以後そのセッションで添付した画像・ファイル・長い貼り付けは、Hub が ssh で接続先の `~/.many-ai-cli/remote-attachments/` へ送り、接続先のパスを入力欄に入れます（この PC にも控えが残ります）
- 送り先を決めていないシェルのセッションで添付（長い貼り付けを含む）を送ろうとすると、送る前に送り先を選ぶ窓が出ます。ssh の接続先を入れて **保存**、またはこの PC のシェルなら **このPCで読む** を押します。入力欄と添付は残ります
- 鍵認証で入れる接続先だけ使えます（`BatchMode=yes`）。送れなかったときは ssh のエラーを表示します
- 接続先に送ったファイルは、7 日たったものを次に送るときに消します
- 送り先はブラウザにセッションごとに保存されます。AI CLI を直接起動したセッションでは表示されません

#### 送り先から取ってくる

送り先を決めたセッションでは、逆に接続先のファイルをこの PC へ持ってこられます。

- ダウンロードせずに読むときは、端末に出た接続先のパスを押してメニューの **👁️ 送り先 〈接続先〉 で開く** を選びます（**⬇ 取ってくる** の窓の **開く** でも同じです）。読み取り専用の画面に表示され、文字のファイルと Markdown は 1 MB、画像は 20 MB までです。接続先の Markdown の中のパスのリンク（`http(s)` 以外）は押せないので、この PC のファイルが開くことはありません
- 端末に出た接続先のパス（`/` か `~/` から始まるもの）を押し、メニューの **⬇️ 送り先 〈接続先〉 から取ってくる** を選びます。添付欄の **⬇ 取ってくる** にパスを貼っても同じです
- Hub が同じ ssh でファイルを読み、ブラウザのダウンロードとして保存します（保存先はブラウザの設定に従います。Hub 側には控えを残しません）
- 1 ファイル 50 MB までです。それより大きいファイルやフォルダは `scp` で取ってください
- 相対パスは使えません（接続先でどのフォルダにいるかを Hub が知らないため）

### 動作確認スクリプト（Windows / PowerShell 7）

```powershell
pwsh scripts/test_attach.ps1          # テスト実行（Hub 自動起動 → WS 接続 → PNG 送信）
pwsh scripts/test_attach.ps1 -KeepHub # Hub を起動したままにする
```

---

## シャットダウン・ゾンビセッション対策・Hub クラッシュ耐性

ここでは 2 つの目標を両立させています。

1. ユーザーが明らかに離席したのに、子の AI セッションが走り続けて課金が止まらない状態にしない。
2. Hub の Web UI がバグった・再起動された・コンソールウィンドウを閉じられた、というだけで進行中の AI 作業を失わない。

wrapper の Hub への WebSocket が切れたとき、wrapper は **Hub の HTTP エンドポイントを probe** して、*意図的な切断* と *Hub クラッシュ* を判別します。

| シナリオ | wrapper 側の挙動 |
|---|---|
| **意図的な切断** — UI の `×`（dismiss）、小さい窓の「終了」、または idle timeout 発火<br>（Hub HTTP が正常応答する） | 配下の PTY（`claude` / `codex` / `copilot` / `cursor-agent` / `grok`）を**即座に**終了させる。猶予なし。 |
| **Hub クラッシュ / `.exe` コンソールを閉じた**<br>（Hub HTTP に到達できない） | `wrapper_reconnect_grace_sec`（デフォルト **3600 秒 = 60 分**）まで 2 秒間隔で dial + 登録をリトライ。<br>　• Hub が復帰したら: 新しいセッションとして再登録し、直近 64KB の PTY 出力を UI に再生して再開。<br>　• 猶予が切れても Hub が落ちたままなら: PTY を kill。 |
| **ブラウザを閉じたが Hub は稼働中**（UI 未接続） | `idle_timeout_min` 分（デフォルト 60）経過後、Hub が全 wrapper を強制切断し、上記「意図的な切断」の行として扱う。 |

> **なぜ**: これにより、Hub 側のバグ・パニック・手動再起動から、猶予時間内に Hub が戻ってくる限り AI セッションを失わずに復帰できます。長時間の自走タスク（数時間のエージェントループ）では `wrapper_reconnect_grace_sec` を例えば 12 時間（`43200`）まで上げてください。ユーザーが*止めるつもりだった*ケース（dismiss、小さい窓の「終了」、ブラウザを閉じて忘れる）は従来どおり速やかにセッションを終了します。

`~/.many-ai-cli/config.yaml` の設定項目:

- `hub.wrapper_reconnect_grace_sec` — `0` で再接続を無効化（旧来の「即 kill」動作）。範囲 `0`–`86400` 秒（最大 24 時間）。デフォルト `3600`（60 分）。設定パネルからも分単位で変更可。**新しいセッションにのみ適用**され、走行中のセッションは spawn 時の値を保持します。
- `hub.idle_timeout_min` — UI 未接続のとき Hub が wrapper を生かしておく時間。`0` で無効。範囲 `0`–`1440` 分。設定パネルからも変更可。

Windowsで全AIセッションとアプリを終了するには、小さい窓の **「終了」** または **「×」** を使います。保守のためHubだけを止める場合は `many-ai-cli stop` を使ってください。コンソールウィンドウを閉じた場合は、即 kill ではなく Hub の復帰待ちになります。

---

## アーキテクチャ

```
AI CLI (claude / codex / copilot / cursor-agent / opencode / grok / command-code)
    └─ many-ai-cli wrap  <── PTY ラッパー
           │ WebSocket
    ┌──────▼──────┐
    │  Hub Server │  127.0.0.1:47777
    └──────┬──────┘
           │ WebSocket
    ┌──────▼──────┐
    │ Browser UI  │  xterm.js / TypeScript
    └─────────────┘
```

Hub サーバは PTY セッションとブラウザ UI の間のリレーとして動作します。各 AI CLI は PTY ラッパー内で動作し、入出力を WebSocket で Hub へ転送します。Hub はそれを受けてブラウザ UI を配信します。

Hub・PTY ラッパー・ランチャーは Rust（`rust/`）で、実行ファイル `many-ai-cli` と `many-ai-cli-launcher` にビルドされます。ブラウザ UI は `web/` の TypeScript をビルドし、ビルド時に実行ファイルへ同梱します。凍結した Go のソースは `go/` に残してあり、ビルドしません。

---

## ログ

> **セッションログは既定で無効（オプトイン）です。** **設定パネル → ログ → セッションログ** をオンにする（または `config.yaml` で `log.session_enabled: true` にする）まで、セッションごとの `.log` は作られません。会話の本文は、セッションログの設定にかかわらず SQLite 履歴には保存されません。「最近の会話」のカードに出す各会話 2 行（最初の依頼文と最後の発言の先頭部分）も、既定では保存せず、AI CLI の記録から読んでメモリにだけ持ちます。**設定パネル →「カードの 2 行を保存する」** をオンにした場合だけ、既知の秘密の形式を伏せて保存し、履歴を消すと一緒に消えます。オフに戻すと保存済みの 2 行は削除します。オプトインにしている理由はセキュリティです。`.log` は端末に表示された内容を記録するため、画面に出た API キー・トークン・パスワードがそのまま残り、**これらは確実にはマスクできません**（`test1234` のようなパスワードは通常のテキストと区別できません）。既知の token 形式は書く前にマスクしますが、あくまでベストエフォートです。セッション中に表示され得るものがすべて平文でディスクに残ることを理解・許容できる場合のみ有効にしてください。Hub 自身の診断ログ（`hub.log`）はこれとは独立で、セッション本文を含みません。

| 種類 | パス | 内容 |
|---|---|---|
| Hub ログ | `~/.many-ai-cli/logs/hub.log` | Hub サーバの動作ログ（サイズ基準でローテーション。設定は `log:` セクション参照）。セッションログとは独立 |
| セッション生ログ | `~/.many-ai-cli/logs/sessions/<provider>_<YYYY-MM-DD_HHMMSS>_<folder>_s<id>.log` | 各 wrap セッションの PTY 生ログ（ANSI 含む） |
| セッション履歴（旧形式） | `~/.many-ai-cli/logs/sessions/<provider>_<YYYY-MM-DD_HHMMSS>_<folder>_s<id>.jsonl` | 新しく書かれることはありません。古い版が作ったファイルは保持期間の整理で消えるまで残り、`log-clean` で読めます |
| クリーン transcript | `~/.many-ai-cli/logs/sessions/<provider>_<YYYY-MM-DD_HHMMSS>_<folder>_s<id>.txt` | 人間が読めるテキスト版（ANSI / スピナー / 制御コードを除去）。セッション終了時に自動生成。Hub クラッシュ等で生成漏れがあった場合は次回 `serve` 起動時に補完される |

wrap セッションが書くファイルは **`.log` だけ**になりました。構造化された `.jsonl` のイベント履歴と、自動生成の `.txt` の transcript は廃止しました。各 AI CLI がすでに自前の生ログを持っており、2 つ目の写しは秘密が残りうる場所を増やすだけだからです。

- **`.log`** は PTY のバイトストリームです。CLI が出力した端末制御コード（ANSI の色、カーソル移動、画面消去）を含むので、普通のエディタで開くと文字化けして見えますが、それが正常です。既知の token 形式、秘密鍵のブロック、`user:password@` 形式の URL は、書く前にマスクします。ただしマスクはパターン一致なので、平文で打ち込んだパスワードは検出できません。色付きの再生と、UI のスクロールバック用の高速な範囲読み出しのために存在します。
- **`.jsonl`**（旧形式）は構造化されたイベント時系列でした。新しくは書かれません。
- **`.txt`** は、`log-clean` が旧形式の `.jsonl` から、依頼に応じて生成する人間向けの transcript です。

セッションログはローカルの private storage（可能な箇所は directory `0700` / file `0600`）に保存されますが、プロンプト、ファイルパス、ユーザー入力テキストを含み得ます。既知の token 形式は `.log` を書く前にマスクしますが、これはヒューリスティックで、平文のパスワードは検出できません。セッションログをオプトインにしている主因がこれです。この設定は、各 AI CLI（Claude・Codex など）が自分で持つ生ログには効きません。そちらは各 AI CLI の方法で削除してください。誤って機密情報を貼った場合は `~/.many-ai-cli/logs/` を削除してください。

セッションの生ログ画面から、生ログのフルパスをクリップボードへコピーしたり、保存フォルダを OS のファイルマネージャで開いたりできます。

手動でクリーン transcript を再生成することもできます。

```bash
many-ai-cli log-clean ~/.many-ai-cli/logs/sessions/<session>.jsonl -o transcript.txt
```

---

## バグを報告する

Hub UI の設定 → Hub にある **バグ報告**、または `many-ai-cli issue` を使います。どちらも GitHub を開く前に送信全文を表示し、外部へ渡す直前に機密情報スクラブを再実行します。

```bash
many-ai-cli issue "承認ボタンを1回押しても閉じない"
many-ai-cli issue --provider codex --dry-run
```

既定の報告に入るのは、症状、任意の再現手順、many-ai-cli のバージョン、OS/アーキテクチャ、provider/model、ブラウザ user agent など allowlist 済みの環境情報だけです。`config.yaml` 全体を添付することはありません。本文が長すぎる場合や GitHub を安全に開けない場合は、スクラブ済み Markdown を `~/.many-ai-cli/reports/` に保存し、内容を再確認して手動で貼り付けられます。

セッションログ添付は **既定 OFF** です。プレビューで明示的に有効化し、スクラブ済みのログ末尾を確認してから確定した場合だけ動作します。`gh` CLI が必要で、添付先は secret gist です。secret gist は一覧には出ませんが、URL を知っている人は閲覧できます。スクリーンショットは自動アップロードしないため、GitHub Issue フォームが開いてから手動でドロップしてください。

---

## トラブルシュート

### Windows 初回起動・セキュリティ警告（SmartScreen / Mark-of-the-Web / Defender）

現在の Windows 向けリリースバイナリは Authenticode コード署名されていません（`SHA256SUMS.txt` と cosign 署名は成果物の完全性確認用であり、Windows のコード署名ではありません）。利用可能なら、Mark-of-the-Web が付きにくい `winget` または `pnpm` 経由を優先してください。

**Windows zip の初回起動手順（1 回で抜ける流れ）:**

1. [GitHub Releases](https://github.com/ishizakahiroshi/many-ai-cli/releases/latest) から `many-ai-cli-<version>-windows-x64.zip` をダウンロードする
2. `SHA256SUMS.txt` と cosign 署名で zip を検証する（「[リリース成果物の検証](#リリース成果物の検証チェックサム--署名)」）
3. zip を通常のフォルダへ展開する（zip の中から直接実行しない）
4. 展開先フォルダの `unblock-windows.cmd` を実行する — 同じフォルダの `many-ai-cli*.exe`（およびあれば `*.dll`）の `Zone.Identifier` だけを検査・解除して結果を検証する。管理者権限は不要で、システムポリシーを永続変更せず、アプリも自動起動しない
5. そのフォルダでターミナルを開き `.\many-ai-cli.exe setup` を実行する（ターミナル起動は `CreateProcess` 経由のため Explorer の SmartScreen ダイアログを避けやすい）。手動で `.\many-ai-cli.exe` / `.\many-ai-cli-launcher.exe` を起動することもできる

**どこで止められているかの見分け方:**

| 層 | 症状 | 対処 |
|---|---|---|
| **Mark-of-the-Web（`Zone.Identifier`）** | ブラウザから落とした zip / exe での警告 | `unblock-windows.cmd`（または `Unblock-File`）を実行、または `winget` / `pnpm` で導入 |
| **SmartScreen の評価警告** | Explorer のダブルクリックで「Windows によって PC が保護されました」 | ターミナルから起動（`many-ai-cli.exe setup`・`Hub 🖥 Server`・`many-ai-cli connect`）、またはチェックサムと署名を確認した上で続行 |
| **Microsoft Defender の隔離** | `.exe` が消える・起動できない | `Unblock-File` では戻せない。Windows セキュリティ → 保護の履歴 で確認し、除外設定や誤検知報告を行う |
| **Smart App Control（Windows 11）** | 未署名 `.exe` の完全ブロック | `unblock-windows.cmd` では回避不可。ローカル `.exe` なしのリモート Linux Hub 導線を使う（「[Windows がランチャーをブロックする場合](#windows-がランチャーをブロックする場合-ローカル-exe-なしでリモートサーバーに接続)」） |
| **組織管理ポリシー（AppLocker / WDAC / EDR）** | 会社 PC でのブロック | セキュリティ機構を無効化せず、組織の許可リスト登録手順に従う |

Hub は `127.0.0.1` のみにバインドするため、通常のローカル利用で LAN 公開や Windows Firewall 例外の追加は不要です。画面は普段のブラウザで開きます（WebView2 は不要）。

<details>
<summary>展開した zip の <code>many-ai-cli.exe</code> を直接ダブルクリックで起動する（非推奨）</summary>

1. zip を展開し、`unblock-windows.cmd` を実行する
2. `many-ai-cli.exe` をダブルクリックして起動する（または引数なしで `many-ai-cli` を実行） — Hub が起動して `http://127.0.0.1:47777/?token=<token>` が開く（起動済みならブラウザだけ開く）
3. ダッシュボードの **「+ 新しいセッション」** から AI CLI を起動する
4. Windows で全 AI セッションとアプリを終了するときは小さい窓の「終了」または「×」を使う（Hub だけ止める場合は別ターミナルで `many-ai-cli stop`）

</details>

### spawn 直後にセッションカードが `切断` 表示になる (Windows + pnpm 導入版 CLI)

`pnpm add -g` などのパッケージマネージャで Claude Code / Codex CLI / その他 wrap 対象 CLI を入れている場合、Hub UI からの spawn 直後にカードが `切断` 表示になり、PTY 生ログが 0 バイトのままになることがあります。カードには `理由: codex が PATH に見つかりません` のような短い理由表示も付きます。

Hub は起動時に親シェルの `PATH` スナップショットを継承します。Hub を立ち上げたシェルで `PNPM_HOME` が export されていなかった場合、永続 USER `Path` に書かれた `%PNPM_HOME%\bin` を Windows がプロセス起動時に展開できず、pnpm bin が PATH から事実上脱落します。これにより wrap サブプロセス内で `<provider>` を `PATH` から探す処理が失敗します。

**回復手順:**

1. `many-ai-cli stop` で Hub を停止
2. `$env:PNPM_HOME` が解決される対話 PowerShell を開く（`$env:PATH -split ';' | Select-String pnpm` で確認）
3. その PowerShell から `many-ai-cli claude` / `many-ai-cli codex` / `many-ai-cli copilot` / `many-ai-cli cursor-agent` / `many-ai-cli grok` のいずれかを実行 — Hub が新しい PATH スナップショットで再生成されます

spawn した wrapper プロセスの出力は、`~/.many-ai-cli/logs/spawn/<provider>-<timestamp>.log` に追記されます。

> **v0.2.0 以降:** Hub は spawn 直前に USER `Path` の `%VAR%` 形式エントリを再展開します（`HKCU\Environment` を読み、`%LOCALAPPDATA%\pnpm` が実在する場合はそれを fallback として埋める）。通常はこの手動再起動は不要ですが、再展開でも解決できなかった場合の保険として上記手順を残しています。

### ワークフロー実行中（ultracode 等）にセッションが `スタンバイ` 表示になる

Claude Code と Codex CLI では、端末（PTY）出力に加えて会話ログ上の未完了ツール呼び出し・進行中ワークフロー・Codex のターン状態・サブエージェントログの更新も組み合わせて稼働状態を判定するため、端末が静かな区間でも通常は `実行中` のまま保たれます。

会話ログやワークフロー進捗を持たない CLI や、サブエージェント間の短い空白では、従来どおり **端末（PTY）出力が直近数秒以内にあったか** で判定します（出力が静止し、承認 UI も出ていなければ `スタンバイ`）。**これは異常ではなく処理は継続しており**、出力が再開すると自動で `実行中` に戻ります。入力を促す `保留中`（承認待ち）とは異なり、単に端末が静かな状態です。

### 端末の右半分に未コミットファイルの一覧が出る（Claude Code の差分パネル）

Claude Code のセッションで、端末の右半分に `5 files changed +813 -3` のようなファイル一覧と増減行数が表示されることがあります。**これは many-ai-cli の描画不具合ではなく、Claude Code 本体が端末へ描いている差分パネルです。** many-ai-cli は端末の出力をそのままダッシュボードへ映すため、このパネルもダッシュボード内に現れます。

Claude Code はこの設定に一度も触れていない場合、**端末幅が 144 桁以上** かつ **カレントディレクトリが git リポジトリ** のときにパネルを自動で開きます（少なくとも 2.1.258 以降のバイナリでこの条件を確認）。タイルを広く取っているセッションだけに出るのはこのためです。untracked なファイルは増減行数の代わりに `git add` の案内が表示されます。

閉じたいときは、そのセッションで `/diff` を送ってください（同じコマンドで再表示できます）。タイルの幅を 144 桁未満にしても出なくなります。閉じた状態が次のセッションへ引き継がれるかは Claude Code 側の管理なので、新しいセッションで再び出た場合はもう一度 `/diff` を送ってください。

---

## セキュリティ

- Hub の HTTP / WebSocket サーバは `127.0.0.1` のみにバインドし、外部ホストから直接アクセスすることはできません
- ランダムトークンを起動時に生成し、URL に付与します（`?token=xxx`）
- token なしアクセスは明示的な opt-in です。SSH ローカルフォワードやユーザー専用 WireGuard/Docker gateway など、入口が別の私設経路で保護されている場合だけ `hub.allow_loopback_without_token: true`、`hub.trusted_networks: ["172.19.0.1/32"]`、`hub.allowed_hosts: ["10.8.0.1"]` のように狭く設定してください。公開 bind、リバースプロキシ、共有 shell ホスト、`0.0.0.0/0` のような広い CIDR では使わないでください。`/24`（IPv6 は `/64`）より広い CIDR は設定エラーになります。tailnet 全体のような広い私設範囲から届かせたい場合は `hub.trusted_networks` ではなく `hub.allowed_hosts` + token（+ 任意 PIN）を使ってください。token なしで開いた画面は、セッションを見て普通の確認に答えることはできますが、全許可・bypass・headless の子の承認、AI CLI の追加・削除、全部承認、危険度の高い確認には答えられません。これらは token で開いた画面から行ってください。 <!-- secrets-scan: allow 172.19.0.1 secrets-scan: allow 10.8.0.1 -->
- **Tailscale の網の中の自分の端末から、token なしでサインインする（Linux、opt-in）。** `tailscale serve` で Hub を網の中だけの HTTPS に出しているとき、`hub.tailscale_logins: ["you@example.com"]` に自分の Tailscale のログイン名を書くと、そのアカウントの端末のブラウザは住所を開くだけでサインインできます（token を住所に付けないので、ブラウザの履歴に残りません）。Hub が信じるのは、Hub への接続を root（`tailscaled`）が開いたこと・HTTPS で届いたこと・Funnel を通っていないこと・`tailscale serve` が付けた `Tailscale-User-Login` が一覧と一致すること、が全部そろったときだけです。使えるのは、初回設定の手順と同じ HTTP(S) の形の `tailscale serve`（`tailscale serve --bg <Hub のポート>`）で、その住所に出しているのが Hub だけのときです。Hub は `tailscale serve status --json` を読み、Hub のポートへ TCP のまま転送している（`--tcp`・`--tls-terminated-tcp`）・Funnel を通している・同じ `https://` の住所にほかのアプリも出している（`--set-path`）・`tailscale` のコマンドを動かせない、のどれかなら token を求めたままにします。同じ機械のほかの OS の利用者が同じ見出しを付けても通りません。タグを付けた端末・Funnel・一覧に無いアカウントは、今までどおり token が要ります。PIN を設定していれば、そのあと PIN も聞かれます。使えるのは、`tailscaled` を root で動かしている Linux だけです。それ以外では token が要るままです。
- `many-ai-cli` 自身はテレメトリ・利用状況の送信を一切行いません
- **1 人が 1 台で使う前提です。** Hub の管理用トークンは所有者の設定ファイルに保存されます。更新後のラッパーは、AI CLI の環境変数 `MANY_AI_CLI_HUB_TOKEN` にセッション専用トークンを渡します。使えるのは、そのセッションの利用量報告と、子セッションやリレーを扱う通常の操作です。OS 上で所有者の設定ファイルを読めるプログラムは、引き続き管理用トークンを取得できます。旧版が渡したトークンは実行中のプロセスに残るため、Hub とラッパーの更新後に既存の AI セッションも起動し直してください。ブラウザを開くコマンドラインには、token ではなく一度だけ使える番号が載ります（1 分だけ有効で、あなたと同じ OS 利用者の接続でしか使えません）。launcher の設定画面（`many-ai-cli-launcher -ui`）は launcher 自身の token をそこに載せますが、この画面はあなたと同じ OS 利用者の接続にしか答えません。launcher が SSH の先の Hub を開くときは、番号も token もコマンドラインに載せず、launcher 自身の一度きりのページからブラウザを Hub へ送ります。launcher の設定画面と、ダッシュボードの Server の画面は、つないでいるリモートの Hub の token を一覧に持ちません。「開く」を押したときに、転送しているポートを今もあなたと同じ OS 利用者が持っているかを確かめ、そのポートを通して token を一度きりの起動の番号に換えます。ダッシュボードは、token・PIN・チケットを送る前と、WebSocket を開く前に、Hub のポートで待っているプログラムに同じ Hub の秘密を持っている証しを求め（`GET /api/hub-proof`）、合わなければ何も送りません。ダッシュボードのサインインの cookie は、Hub がメモリにだけ持つ鍵で署名するので、Hub を起動し直すと画面が自分でサインインを取り直します。Hub を動かしている PC のブラウザは、サインインをタブを閉じるまでしか保ちません。`127.0.0.1` のブックマークやインストールしたアプリから開くと「サインインしていません」と出るので、毎回 many-ai-cli（またはタスクバーの小さい窓）から開いてください。スマホとタブレットは今までどおり保ちます。同じ Linux・macOS を使う別のユーザーはプロセス一覧からコマンドラインを読める場合があり、指示文を付けて起動するセッション（画面の初期プロンプト・引き継ぎ・orchestration の子・routine・headless の実行）の最初の指示文も、短いものは AI CLI のコマンドラインで渡します。共有の PC では、指示文に秘密を書かないでください。Hub は、あなただけが使う PC やリモートホストで動かしてください。
- Hub は、ブランチと変更を表示するために、各セッションのフォルダーで `git` を実行します。Git を使うほかのツールと同じく、他人が `.git/config` を書いたリポジトリ（アーカイブから展開したものなど）では、その人が選んだコマンドを Git が実行することがあります。信頼できるリポジトリだけを開いてください。Hub が自分で打つ Git のコマンド（変更の数・Git タブ・ターンの記録）は、partial clone に無い中身を取りに行かず、通信を始めず、submodule の中を見ません。

### Claude Workflow journal のメタ情報

Claude セッションで Workflow を検出すると、Hub はローカルの `~/.claude/projects/` 配下にある `journal.jsonl` をポーリングします（`workflow.journal_enabled: true` が既定）。集計に必要なイベントの `type` と `agentId` だけをデコードし、`result` 本文は保持・ログ出力・転送・永続化しません。この journal 機能自体は subagent の transcript を読みません（transcript を読むサブエージェントの木は後述の別機能です）。journal 由来の状態はメモリ内だけに保持され、外部へ送信されません。無効化する場合は `workflow.journal_enabled: false` にすると、端末表示だけを使う劣化動作へ切り替わります。

メインセッションの transcript から Workflow の taskId が解決できた場合、Hub は Claude Code の Workflow タスク出力ファイル（`%TEMP%/claude/<munge(cwd)>/<セッションUUID>/tasks/<taskId>.output` 等）も、そのワークフローが動いている間ポーリングします（`workflow.task_detail_enabled: true` が既定）。読み取るのは `workflowProgress` フィールドのみで、各エージェントのラベル・状態・直近のツール操作・要約プレビューを Workflow モーダルに表示します。script の戻り値本文（`result`）や `log()` 出力（`logs`）はどの構造体にもデコードされず、読みません。この詳細情報はダッシュボードのモーダルにのみ表示され、ログ出力・永続化・外部送信は行いません。無効化する場合は `workflow.task_detail_enabled: false` にしてください。無効時、または taskId が解決できない場合は、従来どおり集計バー/件数表示にフォールバックします。

Workflow 完了時の Web Push は別の opt-in です（`user_prefs.workflow_completion_notify.enabled: true`）。payload に含むのはセッション名と `N/M agents` のような集計件数だけで、journal の result 本文や agent ID は含みません。

### サブエージェントの木

上記の Workflow journal とは別に、Hub は Workflow ポップアップの中に、subagent（Agent ツール / `spawn_agent` / `subagents`）の活動を「親の指示 → 子 → 孫」の木として表示できます。有効化されているセッションが対象で（`workflow.subagent_tree_enabled: true` が既定）、現時点で対応しているのは Claude Code・Codex・Grok です。

Claude セッションでは、Hub はそのセッションの `subagents/` ディレクトリ配下にある子自身の `agent-<id>.meta.json` と `agent-<id>.jsonl` を読みます（親の PTY 出力は読みません）。ここから子の短い名前・種別・親/祖父の ID・深さを得て、各子の transcript は先頭と末尾だけを上限付きで読み、直近のツール呼び出しを取ります（ファイル全体は読みません）。完了したかどうかは、子の transcript の最後の行から推測するのではなく、親 transcript 自身が持つ tool-result と task-notification の記録から決めます。Workflow ツールの子（`agentType: "workflow-subagent"`）はここでは除外し、既存の Workflow journal 表示の側に残します。

Codex セッションでは、生成された子は `CODEX_HOME/sessions/YYYY/MM/DD/` 配下に自分専用の rollout ファイルを持ちます。Hub はその日のディレクトリにある各 rollout の先頭行だけを読み（ファイル全体は読みません）、子のニックネーム/役割・親の thread id・深さを得ます。親と各子自身の rollout は、Claude の読み取りと同じ上限付きで先頭・末尾だけを読み、完了判定（`SubAgentActivity` の `item_completed` 記録）と直近のツール呼び出しを取ります。一度スキャンした過去日のディレクトリは以後スキャンし直さず、当日のディレクトリだけを変化があったときに再スキャンします。

Grok セッションでは、生成された子は親自身のセッションファイルと同じ場所に `subagents/<id>/` ディレクトリを持ちますが、そこに入るのは（子が終わったときの）`meta.json` と `output.json` だけで、`events.jsonl` はそこには存在しません。Hub は親自身の `updates.jsonl`（上限付き、ファイル全体は読みません）から `subagent_spawned` / `subagent_finished` の出入りを取り、`subagent_spawned` を見た時点から `subagent_finished` または `subagents/<id>/meta.json` で確定するまでの間、その子を走行中として扱います（この間、その poll で新しい情報が無くても走行中のまま保ちます）。直近のツール呼び出しを出す場合は、`subagents/<id>/` 配下のファイルではなく、そのイベント自身が持つ `child_session_id` が指す**兄弟の**セッションディレクトリの `events.jsonl` から取ります。Grok の subagent は公式に 1 段までしか入れ子にならないため、ここに出る子はすべてセッション直下の子です。この読み取りを有効にしても、チャット欄自身の transcript の読み元は変わりません。

読まない・送らないものは、プロンプト本文・ツールの結果・子自身の返答です。唯一の例外は「今何をしているか」の短い要約で、Claude ではツール呼び出しの入力のうち許可した鍵（`command` / `pattern` / `path` / `file_path`）の値だけを、Codex では `exec` ツール呼び出しのシェルコマンド文字列を使います。Grok では要約は出しません — Grok 自身のツール活動の記録にはツール名しか無く、要約できる引数・対象の項目がありません。どちらも 100 文字に切り詰め、それ以外の入力の鍵やツール呼び出しの形（Codex のエージェント間通信用 `send_message` / `wait` 等）はデコードする前に捨てるため要約には出ません。Workflow journal と同じく、このデータはそのセッションのダッシュボードのポップアップにのみ表示され（そのセッション自身の WebSocket 経由）、ログ出力・永続化・外部送信は一切行いません。無効化する場合は `workflow.subagent_tree_enabled: false` にしてください。

自分で追加した provider の定義でも、`adapters.subagents` に `subagent:claude-v1` のような実装済みの鍵を書けば、同じ読み取りを使えます。ただし、その CLI が実際に subagent の記録を同じ形・同じ置き場所で書いている場合に限ります。鍵は読み取り方を選ぶだけで、別の記録形式へ変換するものではありません。

### ローカル instruction file への書き込み

**承認ボタン機能**を有効にすると、`many-ai-cli` は active な wrapped session が読む instruction file に、many-ai-cli のマーカー付き承認ルールブロックだけを追記します。Claude Code は `~/.claude/CLAUDE.md`、Codex は `$CODEX_HOME/AGENTS.md` または `~/.codex/AGENTS.md`、GitHub Copilot / Cursor Agent / Grok は project instruction root の `AGENTS.md` が対象です（Grok は Claude Code 互換 harness として `CLAUDE.md` / `AGENTS.md` の両方をネイティブに読みます）。Claude Code に入るのは取り込みの 1 行だけです。それ以外の AI CLI には短いブロック（1,200 バイト未満）が入ります。中身は YES/NO の形・完了の形と、ルールの本文（Hub が自分の設定ディレクトリに置くファイル）の場所で、AI はほかの形を使う前に本文を読みます。以前の版が残した、本文を丸ごと入れたブロックは、次にセッションを始めたときに短いブロックへ置き換わります。登録した AI CLI は、定義の `instructions.rules_file` に、その CLI が常に読む project root の Markdown ファイル名（例 `AGENTS.md`）を書いたものだけが対象になり、そのファイルに同じ短いブロックが入ります。以前の書き方の `capabilities.agents_md_instructions: true` も使え、`AGENTS.md` を指します（その CLI がそのファイルを常時読む場合にだけ宣言してください。ACP でつなぐ AI には書きません）。ブロックは冪等に1つだけ入り、そのファイルを使う最後の active wrapped session が終了した時、承認ボタン機能を無効化した時、または Hub 停止時に削除されます。project の `AGENTS.md` そのものが symlink のときは書き込みません。リポジトリがリンクで外のファイルを書き換えさせられないようにするためで、そのファイルは `many-ai-cli doctor` が名指しします。project までの途中のフォルダのリンク（worktree の junction など）は今までどおりたどります。macOS / Linux では、書き換えた instruction file の権限はそのまま保ちます。

### セッション引き継ぎ記録（handoff）

`many-ai-cli` は、利用上限に当たったセッションの作業を別の AI CLI へ引き継げるように、すべてのセッションについて「引き継ぎ看板」を記録します（無効化しない限り）。何を記録してよいかは後から伏字化するのではなく固定の記録型で決めており、PTY の出力・ファイルの中身・diff・環境変数を入れられるフィールドは 1 つもありません。看板が持つ自由記述のフィールド（完了ごとの要約、任意の「次の一手」1 行）だけは、他の機能と同じ秘密値マスク処理を通してから書き込みます。

記録はホームディレクトリ配下の `~/.many-ai-cli/handoff/s<YYYYMMDD>-<id>.jsonl`（ディレクトリ `0700` / ファイル `0600`）に置かれ（セッション番号はその日の通し番号なので、番号を振った日付と番号で名前を付け、別の日の同じ `#<id>` は別のファイルになります。古い版が書いた `s<id>.jsonl` もそのまま読みます）、リポジトリの中には置きません。記録が有効かどうかに関わらず、`handoff.retention_days`（既定 14 日）より古いファイルは Hub の定期処理で削除されます。`handoff.enabled: false` で引き継ぎ記録の書き込みを止められます。`many-ai-cli doctor` はこのディレクトリのファイル件数と最古ファイルの経過日数を報告します。これとは別に、セッションの採番用に、日付と最後の番号を日別の `~/.many-ai-cli/session-numbers/YYYYMMDD.json` に保存し、再起動や時計の巻き戻り後もその日の続きから振ります。

引き継ぎの起動は必ず人が押した操作から始まり、自動では 1 本も立ちません。入口は 3 つあります。セッションの残量が `handoff.notify_remaining_percent`（既定 10%）を下回ったときに画面の隅に出る通知、サイドバーの「引き継ぎ一覧」ボタン（↪）、そしてセッションカードの 🌱 ボタンです。一覧はライブなセッション状態ではなく看板ディレクトリを直接読むため、セッションが既に終了していても、Hub を再起動した後でも同じように開けます。3 つとも派生ダイアログを種別「引き継ぎ」で開きます。Hub はその看板から 1 画面ぶんの markdown（素性・直近の完了・直近の変更・「次の一手」があればそれ）を組んで編集できる欄へ入れるので、**どこへも送る前に画面に出ています**。起動を押すと、その文面を最初の指示として持たせた新しいセッションを**同じ provider または別の provider**で 1 本立てます。Codex から Codex への引き継ぎもでき、元の CLI が候補にあれば初期選択されます。subscription profile・モデル・effort・実行モード・権限の段も同じダイアログで選べます。残量を見て Hub が自動で契約を切り替えることはありません。

看板に載るのは「何をしたか」までで、会話そのものは入りません。それを補うために後継へ渡せるものが 2 つあり、記録に入るのは**パスだけ**です。前任の会話ログは引き続き後継のツールだけが開きます。引き継ぎメモは、派生ダイアログで利用者が明示的に押した場合に限り、既存の読み取り専用 Markdown プレビューで表示できます。この操作で読めるのは選択中の看板に記録されたメモだけで、メモ本文が `Record` や引き継ぎ markdown にコピーされることはありません。

1 つ目は**前任の会話ログ**です。Claude と Codex は自分の会話を手元の JSONL に書いており、Hub はその置き場を知っています（subscription profile ごとに分かれている場合もそのまま解決します）。看板にはそのパスだけが記録され、引き継ぎの文面に「前任の会話ログ」の節として、パスと読み方（末尾から最後の指示と最後の発言を読む、大きければ末尾 200 行と `grep` で足りる）が入ります。**この経路は前任が既に止まっていても効きます** — 上限に当たって動かなくなった Claude の続きを Codex に渡したい、という場面がこれで埋まります。会話ログの場所が分からない provider では、この節は出ません。

2 つ目は**引き継ぎメモ**です。残量の通知に出る「引き継ぎメモを書かせる」を押すと、Hub がまだ動いている前任に「`~/.many-ai-cli/handoff/s<YYYYMMDD>-<id>.note.md` に、次の一手・未検証の前提・開いている論点・触っていた md のパスを書いてください」と 1 回だけ頼みます。書けたという合図を受け取り、ファイルが実際にあることを確かめてから、そのパスを看板へ記録します（60 秒返事が無ければ諦めて、書かれなかったことを画面に出します）。メモも看板と同じ 14 日で消えます。この依頼は前任のトークンを使うので、既定では**押したときだけ**動きます（`handoff.note_on_threshold`: `ask` = 既定 / `auto` = 通知と同時に自動で頼む / `off` = ボタンを出さない）。前任が既に止まっていれば、頼む相手がいないので使えません（そのときは 1 つ目の会話ログが残ります）。

派生ダイアログには看板に記録されたメモごとに**Markdownで表示**ボタンがあり、前任の会話ログはこれまで通りパスだけが表示されます。Markdown ビューアがメモを読むのはボタンを押した時だけです。前任の会話ログを Hub が表示したり読んだりすることはありません。

編集した引き継ぎ文面は、同じダイアログの**看板に保存**で「起動」と別に保存できます。`~/.many-ai-cli/handoff/s<YYYYMMDD>-<id>.manual.note.md` という AI 作成メモとは別のファイルを作り、看板にはパスだけを記録します。セッションを起動せず、AI トークンも使いません。AI 作成メモと手動保存メモの両方が看板に残り、どちらも設定された保持期間（既定 14 日）に従います。

新しいセッション自身の看板には、どのセッションを引き継いだかが記録され、それがカードにも出ます。後継のカードには前任への `↪ #N` チップ、まだ動いている前任のカードには `後継 #M` チップが付き、↪ 一覧の行にも後継の番号が出ます。チップを押すとそのセッションへ切り替わります（終了済みなら ↪ 一覧が開きます）。リンクは表示だけで、**画面上で親子関係が作られるわけではありません**（後継は子ではなく対等な新しい親です）。

### 外部への通信について

`many-ai-cli` 自体はローカル動作を前提としていますが、以下の外部 HTTPS 通信が発生し得ます。

- **スラッシュコマンド一覧の取得（Hub 本体の通信）**: スラッシュコマンドピッカーを開くと、Hub は `https://raw.githubusercontent.com/ishizakahiroshi/many-ai-cli/main/resources/slash-commands/{claude,codex,copilot,cursor-agent,opencode,grok,command-code}.md` を取得し、24 時間キャッシュします。取得元 URL は設定パネルの **スラッシュコマンドソース** から変更可能で、ローカルファイルパスを指定することもできます。
- **承認検出パターンの取得（Hub 本体の通信）**: Hub 起動時に、公式の承認検出パターンを `https://raw.githubusercontent.com/ishizakahiroshi/many-ai-cli/main/resources/approval-patterns/{claude,codex,copilot,cursor-agent,opencode,grok,command-code,common}.md` から取得し、24 時間キャッシュする場合があります。取得元 URL は config で上書きできます。
- **CLI のインストール手順リンクの取得（Hub 本体の通信）**: 初回画面や **設定 → AI CLI 連携** で導入状況一覧を出すとき、Hub は `https://raw.githubusercontent.com/ishizakahiroshi/many-ai-cli/main/resources/install-links/defaults.json`（各 CLI の公式インストール手順へのリンク）を取得し、24 時間キャッシュします。取得できないときは、リンク無しで一覧を出します。
- **AI Usage Links の既定リンクの取得（Hub 本体の通信）**: ダッシュボードの画面を読み込むと、Hub は `https://raw.githubusercontent.com/ishizakahiroshi/many-ai-cli/main/resources/usage-links/defaults.json`（設定 → Usageに出す、各ベンダーの使用量ページへの既定のリンク）を取得し、24 時間キャッシュします。取得元 URL は変更できず、止める設定もありません。取得できないときは Hub に組み込んだリンクを使います。
- **モデル候補の一覧の取得（Hub 本体の通信）**: 新規セッションの画面・派生ダイアログ・spawn 確認ダイアログが初めてモデル候補を出すときと、モデル欄の横の ↻ を押したとき、Hub は `https://raw.githubusercontent.com/ishizakahiroshi/many-ai-cli/main/resources/models/defaults.json`（Claude Code・Codex・Copilot のモデル候補と、Cursor Agent・Grok の予備の候補）を取得し、24 時間キャッシュします。取得元 URL は `config.yaml` の `models_source` で変更できます。取得できないときはこれらの候補が空になり、モデル名は手で入力できます。
- **Web Push 通知（Hub 本体の通信 / opt-in のみ）**: プッシュ通知を有効にした場合、Hub は暗号化された Web Push request をブラウザベンダーの push サービスへ HTTPS 送信します。承認 payload には OS 通知表示に必要なセッション ID / 名前、provider、承認質問・文脈の短い抜粋が含まれます。Workflow 完了 payload はセッション名と agent 集計件数だけです。Hub URL token、journal の result 本文、agent ID は含めません。VAPID 鍵と購読情報は `~/.many-ai-cli/push_store.json` にローカル保存されます。SSH トンネルが切れていても通知配送自体は届く場合がありますが、通知から Hub を開くにはトンネルと Hub に到達できる必要があります。
- **音声入力（使用時のみ）**: ブラウザ内蔵認識は Web Speech API を使用しており、Chrome / Edge では **マイク音声がブラウザベンダー（Google / Microsoft）の音声認識サーバへ送信されます**。Hub 自身は音声を受け取らず、保存もしません。「音声入力」節の注意書きも参照。
- **wrap 対象 CLI の API 通信（CLI 自身の通信）**: ラップ対象である Claude Code / Codex CLI / GitHub Copilot CLI / Cursor Agent CLI / Grok Build CLI / opencode / Command Code 自身は、それぞれのバックエンドと HTTPS で直接通信します。公式 5 CLI はそれぞれのベンダー API（Anthropic / OpenAI / GitHub / Cursor / xAI）、opencode と Command Code は設定したモデルプロバイダーです。`many-ai-cli` は PTY の入出力をローカル WebSocket で中継するだけで、これらの API 通信を傍受・記録・プロキシすることはありません。元の CLI のネットワーク挙動がそのまま適用されます。

### ⚠️ wrap 対象 CLI のデータ保持について

`many-ai-cli` 自身はユーザーのデータを収集・送信しませんが、**wrap 対象 CLI は送信します**。Hub は PTY の入出力を中継するだけのため、各 CLI のデータ取り扱いポリシーがそのままユーザーに適用されます。立て付けはベンダーごとに異なります。

下表は 2026 年時点の各社方針の概要です。利用前に必ず最新規約を確認してください。

| CLI / バックエンド | デフォルトで学習に使われるか | opt-out / 制御 | 保持期間 |
|---|---|---|---|
| **Claude Code**（Anthropic 商用規約: API / Claude for Work / Enterprise / Education / Gov） | **使われない**（商用規約のデフォルトで除外） | opt-out 不要、エンタープライズ契約で Zero Data Retention 選択可 | API ログ最大 30 日、2025/9/14 以降は **7 日で自動削除** |
| **Codex CLI**（OpenAI: ChatGPT Plus / Pro / Business プラン経由） | **使われる可能性あり**（ChatGPT 個人プラン経由のコンテンツは学習対象になり得る） | プライバシーポータルで「Do not train on my content」、Codex Settings で「環境全体のトレーニング許可」を別途制御 | abuse 監視ログ最大 30 日、ZDR / Modified Abuse Monitoring で除外可 |
| **GitHub Copilot CLI**（GitHub: Product Specific Terms 2026/3 版） | **使われる**（プロンプトは保持され private モデルの fine-tune に利用） | 規約上の明示的な opt-out は不明（最新規約を要確認） | 明示なし |
| **Cursor Agent CLI**（Cursor） | 最新規約を要確認 | 最新規約を要確認 | 最新規約を要確認 |
| **Grok Build CLI**（xAI） | 最新規約を要確認 | 最新規約を要確認 | 最新規約を要確認 |
| **opencode**（コミュニティ CLI。設定したバックエンド次第） | 設定したバックエンド次第 | 設定したバックエンド次第 | 設定したバックエンド次第 |
| **Command Code** | 最新規約を要確認 | 最新規約を要確認 | 最新規約を要確認 |

### ⚠️ 規約変更リスクについて

wrap 対象 CLI のベンダーは、第三者ツール経由のアクセスや自動化を制限する方向に規約を変更する可能性があります。その場合、`many-ai-cli` 経由での利用が規約違反となる場合があります。

- 実例: 2026 年 2 月、Google は Gemini CLI / Antigravity の OAuth 認証を第三者ツールに横取りさせてバックエンドへアクセスしていた利用者のアカウントを `403 ToS` で停止しました。名前が挙がったのは OpenClaw / OpenCode / Pi / 9router proxy です。Google の公式見解は「第三者のソフトウェア・ツール・サービスを使って Gemini CLI の OAuth 認証を横取り・便乗し、当社のバックエンドサービスへアクセスすることは、Gemini CLI の適用規約およびポリシーへの直接的な違反である」というものです。抑止は共通のバックエンド層で効くため、停止されたアカウントは Antigravity と Gemini Code Assist の利用も同時に失いました（Antigravity は Google 自身の製品で、違反ツール側ではありません）。是正フォームの提出で復帰しましたが、2 回目の違反は恒久停止です。この前例を踏まえ、本ツールでは **Gemini CLI は意図的に wrap 対象外** としています。
- 上表の wrap 対象 CLI についても同様のリスクがあり、ベンダーが第三者自動化を制限した場合は **予告なくサポートを終了する可能性があります**。各 CLI の最新規約はユーザー責任で確認してください。

### ⚠️ 自分のアカウントを複数積む使い方は自己責任

`many-ai-cli` は Claude Code / Codex CLI / Grok Build CLI / opencode に複数のサブスクリプションを紐づけられますが、やっているのはセッションごとに設定ディレクトリを切り替えることだけです。その profile の向こうにあるアカウントをそのように使ってよいかは、利用者と各ベンダーの間の問題です（Copilot と Cursor は単一ログインのままなのでこの話は発生しません）。

- **アカウントを複数持つこと自体** は Anthropic / OpenAI / xAI のいずれも禁じていません。GitHub だけ例外で、無料アカウントは 1 人 1 つまでと規約にあります
- **上限に達したら別アカウントへ切り替えて作業を続ける使い方は、また別の話です**。Anthropic / OpenAI / xAI はいずれも「レート制限や保護措置の回避」を幅広く禁じており、利用枠の積み増しをそこに読み込まれる可能性があります。判断するのはベンダー側で、停止されても返金はありません
- **もともと別の権利をそれぞれの用途で使うのは普通の使い方です** — 会社支給アカウントで業務を、個人アカウントで個人の開発を、といった使い分けなど
- **上限に達したときはベンダー公式の有償手段を優先してください** — Anthropic の usage credits（`/usage-credits`）や OpenAI の ChatGPT credits で、従量課金のレートでそのまま続けられます
- 積み増して使う前に、最新の規約を自分で確認してください（[Anthropic](https://www.anthropic.com/legal/consumer-terms) / [OpenAI](https://openai.com/policies/row-terms-of-use/) / [xAI](https://x.ai/legal/acceptable-use-policy) / [GitHub](https://docs.github.com/en/site-policy/github-terms/github-terms-of-service)）。その使い方が規約に適合するかを `many-ai-cli` 側で判定することはできません。この機能を使うかどうかは利用者の判断と自己責任です

### ⚠️ アカウントの複数人共有は禁止

`many-ai-cli` をサーバーに設置するなどして、**1 つの AI CLI アカウント（認証情報）を複数人で使い回すことは絶対にしないでください**。各ベンダーの利用規約に明確に違反します。

- **Claude Code（Anthropic）**: Consumer Terms によりアカウントは個人利用が前提で、認証情報（ログイン情報・OAuth トークン）の共有・譲渡は禁止されています。レート制限も個人利用を前提に設計されており、複数人での利用は異常な利用パターンとして検出・アカウント停止（返金なし）の対象になり得ます
- **Codex CLI（OpenAI）**: ChatGPT アカウントの共有は OpenAI の利用規約で同様に禁止されています
- **GitHub Copilot CLI / Cursor Agent CLI**: いずれもシート（個人ライセンス）単位の契約であり、共有は規約違反です
- **Grok Build CLI（xAI）**: 利用は個人の SuperGrok / X Premium+ サブスクリプションに紐づくため、アカウントの共有は xAI の規約違反です

複数人で利用したい場合は、以下の正当な手段を使ってください。

- 各利用者が **自分のアカウントでログイン** する（サーバー上でも OS ユーザー / ホームディレクトリを分離し、各自の認証情報を使う）
- **API キー課金**（Anthropic API 等）に切り替え、組織契約の範囲内で利用する
- **Claude for Work（Team / Enterprise）** 等の組織向けプランでメンバーごとにシートを契約する

`many-ai-cli` 自体にもマルチユーザー対応機能はありません（次節「ローカル実行限定」参照）。

### ⚠️ 重要: ローカル実行限定

`many-ai-cli` はブラウザから **localhost として到達する** ことを前提に設計されています。リモート利用は、SSH ローカルフォワードでこの localhost 前提を保つ場合だけ許容します。以下は絶対に行わないでください。

- リモート Hub を他ホストから直接開ける形で公開する（必ず SSH ローカルフォワードを使ってください）
- `127.0.0.1` 以外のアドレス（`0.0.0.0` / LAN IP 等）にバインドするよう改造する
- Hub UI をリバースプロキシ（nginx / Caddy 等）で外部公開する
- Hub URL（トークン付き）を他人と共有する

Hub UI には「ログフォルダを OS のファイルマネージャで開く」など、ホストマシンに対する操作 API（`/api/open-dir` 等）が含まれます。これらはローカル前提だから安全な設計であり、外部公開すると **任意のフォルダ操作・情報漏洩** につながる可能性があります。

### 外部公開について（サポート対象外・自己責任）

`many-ai-cli` がサポートする構成は、前節の通り localhost 到達のみです。本ソフトウェアは MIT ライセンスで提供されており、リバースプロキシ等を前段に置いて外部公開する構成を技術的に妨げるものではありませんが、外部公開を選択した時点で以下に同意したものとみなします。

- **外部公開はサポート対象外です。** 公開構成に関する質問・不具合報告・セキュリティ相談には一切対応しません
- **Hub への到達は、そのホスト上での任意コマンド実行と同義です。** PTY への直接入力・承認の自動許可・新規セッションの起動がすべて可能であり、侵害された場合の被害は Web UI の乗っ取りではなくホストの乗っ取りに相当します
- 公開する場合、URL トークンのみを防御線とすることは想定されていません。TLS、独立した認証基盤（mTLS / SSO / IP 制限等）、レート制限を含む多段防御を、各技術の意味を理解した上でご自身で設計・運用・維持してください。これらを構成できない場合は公開しないでください
- 外部公開に起因するいかなる損害（ホストの侵害、データ・認証情報・API キーの漏洩、AI CLI アカウントの停止、第三者に生じた損害を含むがこれに限らない）についても、開発者は一切の責任を負いません。「[免責事項](#免責事項)」も併せて参照してください

---

## ソースからビルド

`develop` の本線は Rust 版です。Rust 1.100.1（`rust/rust-toolchain.toml` で固定）、
Bun 1.4.5 と、Cargo の native 依存に必要な各 OS のコンパイラ・リンカーを用意します。
Go は不要です。`go/` に凍結したアプリはビルドせず、Go 1.26.8 は固定した Go を前提と
する過去の互換性テストと fixture 用ツールだけで使います。

リポジトリのルートで次を実行します（PowerShell 7 でも同じコマンドです）。

```sh
git clone --branch develop https://github.com/ishizakahiroshi/many-ai-cli.git
cd many-ai-cli

# 実際の Web 資材を先に生成する。rust/build.rs が検査して同梱する。
cd web
bun install --frozen-lockfile
bun run check
bun run build
cd ..
cargo +1.100.1 build --locked --manifest-path rust/Cargo.toml --bins
```

2 本の実行ファイルは `rust/target/debug/` にできます（Windows は `.exe` 付き）。
最適化ビルドにするには `cargo` コマンドに `--release` を足します。このとき実行ファイルは
`rust/target/release/` にできます。`make build` と `make build-release`（`Makefile` を参照）は、
Web 資材のビルドに続けて同じ `cargo` コマンドを実行します（`bun run check` の型検査は
行いません）。
ランチャー画面は `rust/assets/launcher/ui/index.html` から同梱し、凍結した Go ツリーを
製品資材の参照先にはしません。通常のソースビルドは署名済み配布や導入・更新の受入を
意味しません。正式 Windows 資材・runtime と配布の条件は [Rust 梱包手順](rust/packaging/README.md#formal-rust-release-orchestration)
を参照してください。

#### クロスコンパイル

配布前の検証は Windows x64・Linux x64・macOS Intel・macOS Apple Silicon の native
runner で行います。手動実行の `rust-migration.yml` は未受入候補を作り、`release.yml` は
明示した tag mode で正式配布資材を作ります。別 target のコンパイル確認だけでは PTY・
プロセス・音声・実機動作を検証できません。Rust 本線に旧 `GOOS` 手順を使わず、
[リリース手順](docs/manual_release.md)を参照してください。

---

## リモートサーバー運用

> **Docker は提供していません。** 公式の Docker image・コンテナビルド・コンテナ運用の資材は、このリポジトリから削除しました。リモートで Hub を動かすには、Linux バイナリと SSH を使います。旧コンテナ資材は Git の履歴に残っています。

Docker はリモートサーバー運用の必須条件ではありません。複数人で使う場合でも、各利用者が自分の AI CLI アカウントでログインし、OS ユーザー / ホームディレクトリ / 作業フォルダ / Hub ポートを分ければ、通常の SSH + `tmux` / `screen` / `systemd` でも運用できます。まずは自分たちのチームに合う方法を試してください。

Docker を使わない場合は、特に次の点に注意してください。

- **同じ Linux ユーザーを共有しない。** `~/.many-ai-cli/`、AI CLI の認証情報、ログ、キャッシュが混ざります
- **作業フォルダとポートを利用者ごとに分ける。** 例: A さんは `/srv/many-ai-cli/work/a` + `47777`、B さんは `/srv/many-ai-cli/work/b` + `47778`
- **Python / Node / bun などの実行環境をプロジェクト単位で固定する。** `venv` / `uv`、`nvm` / `mise`、プロジェクトローカルの lockfile を使うと衝突を避けやすくなります
- **1 つの AI CLI アカウントを複数人で共有しない。** 必ず各利用者が自分のアカウントでログインしてください（詳細は上の「アカウントの複数人共有は禁止」参照）

---

## アンインストール

`many-ai-cli` は 2 本の実行ファイル（`many-ai-cli` と `many-ai-cli-launcher`）で、専用のインストーラはありません。zip の実行ファイルを自分で置いた場合は、置いたフォルダで `uninstall` サブコマンドを実行します。パッケージマネージャで導入した場合は、そのパッケージマネージャでもパッケージを削除してください。

**Windows** — `many-ai-cli.exe` を置いたフォルダで実行:

```powershell
.\many-ai-cli.exe uninstall          # 設定・ログ（~/.many-ai-cli/）を削除
.\many-ai-cli.exe uninstall --purge  # 上記 + many-ai-cli の実行ファイル本体も削除
```

**macOS / Linux / WSL** — `many-ai-cli` を置いたフォルダで実行:

```bash
./many-ai-cli uninstall          # 設定・ログ（~/.many-ai-cli/）を削除
./many-ai-cli uninstall --purge  # 上記 + many-ai-cli の実行ファイル本体も削除
```

削除対象が表示され、確認後に実行されます。

| オプション | 削除されるもの |
|---|---|
| (なし) | `~/.many-ai-cli/`（設定・ログ・添付ファイル）と、Windows ではスタートアップフォルダのログイン時の起動エントリ。実行ファイルのパスを表示するので手動で削除してください |
| `--purge` | 上記 + `many-ai-cli` の実行ファイル本体 |

**手動で削除する場合**

1. `~/.many-ai-cli/`（Windows: `%USERPROFILE%\.many-ai-cli\`）を削除
2. 実行ファイル（`many-ai-cli.exe` / `many-ai-cli`、および `many-ai-cli-launcher.exe` / `many-ai-cli-launcher`）を削除
3. `setup` が作ったショートカットを削除（Windows: デスクトップとスタートアップフォルダの「MANY-AI-CLI」、macOS / Linux: 「Many AI Hub Start」「Many AI Hub Stop」）

> **ブラウザのデータは削除されません。** `uninstall` はブラウザのストレージに触れられません。大半の設定（テーマ・言語・フォントサイズ・お気に入り・クイックコマンド等）はサーバ側 `~/.many-ai-cli/` に保存されているため削除されますが、端末ごとの表示状態（ファイルツリーの開閉・ペインのレイアウト・スクロールバック量）は `localStorage` に残ります。消去するには Hub を開いていたタブで `F12` を押し、コンソールで `localStorage.clear()` を実行してください。

---

## ライセンス

MIT

第三者依存の通知は [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)、vendored/browser 側のライセンス本文は [web/src/vendor/THIRD_PARTY_LICENSES.txt](web/src/vendor/THIRD_PARTY_LICENSES.txt) に記載しています。

---

## 関連性について（非公式）

`many-ai-cli` は第三者によるコミュニティメンテナンスのツールです。**Anthropic / OpenAI / GitHub / Cursor / xAI / Ollama のいずれによっても公認・公式サポートされていません**。「Claude」「Claude Code」「Codex」「ChatGPT」「GitHub Copilot」「Cursor」「Cursor Agent」「Grok」「Ollama」「Gemini」等の名称・商標は各社の所有物であり、本プロジェクトでは説明・相互運用の目的でのみ言及しています。

---

## 第三者アプリについて（モバイル接続）

モバイル接続ウィザードが案内する第三者アプリ（**Termius** / **Tailscale** / **WireGuard**）は、この構成で動作するクライアントの一例として紹介しているだけです。これらは独立した製品であり、`many-ai-cli` は各開発元と**提携・公認・スポンサー関係にありません**。同等の別アプリを使っても構いませんし、第三者ソフトウェアの導入・利用は**ご自身の責任**で行ってください。各製品名は各社の商標または登録商標です。**WireGuard** は Jason A. Donenfeld の登録商標です。

---

## 免責事項

本ツールはいかなる保証もなく「現状のまま」提供されます。利用にあたってはご自身の責任において行ってください。
