---
schemaVersion: 1
color: "#e2762f"
initials: "ma"
cat:
  ja: "AIツール / Webダッシュボード"
  en: "AI Tooling / Web Dashboard"
tagline:
  ja: "複数の AI コーディング CLI を並列で走らせ、承認をブラウザ 1 タブに集約。つなぐ準備をすれば、スマホからも。"
  en: "Run multiple AI coding CLIs in parallel and approve every session from one browser tab — and from your phone, once you set up a connection."
short:
  ja: "複数のAIコーディングCLIセッションの承認管理・監視を行うローカルWebダッシュボード。"
  en: "A local web dashboard to manage approvals and monitor parallel AI coding CLI sessions."
tech: ["JavaScript", "Node.js", "Web Dashboard"]
store: null
live: null
guide: null
cover:
  path: portfolio/promo-cover.jpg
  alt:
    ja: 7つのAI CLIをひとつの画面で確認する紹介動画
    en: Overview of seven AI CLIs in one dashboard
video:
  provider: youtube
  id: HhCJAjWQpvU
  durationSeconds: 20
featured: true
features:
  - icon: "▦"
    title: { ja: "並列セッション管理", en: "Parallel sessions" }
    desc:  { ja: "Claude Code・Codex・Copilot・Cursor・Grok を同時に走らせ、状態を 1 画面で監視。", en: "Run Claude Code, Codex, Copilot, Cursor, and Grok at once, monitored in one view." }
  - icon: "✓"
    title: { ja: "承認を 1 タブに集約", en: "Approvals in one tab" }
    desc:  { ja: "各 CLI の承認待ちをまとめて捌ける。ターミナルの往復が消える。", en: "Handle every CLI's approval prompts in one place — no more terminal hopping." }
  - icon: "▤"
    title: { ja: "スマホから操作", en: "Approve from your phone" }
    desc:  { ja: "SSH や Tailscale でつなぐ準備をすると、外からもスマホで承認できる（スマホの画面は試験中）。", en: "Set up a connection first, over SSH or Tailscale, and you can approve from your phone while away. The phone layout is still in beta." }
---
## ja

複数のAIコーディングCLI（Claude Code 等）を並列で走らせる際に、承認待ちや各セッションの状態を一画面で管理・監視できるローカルWebダッシュボードです。AIを「使う側」だけでなく「業務に組み込む側」として、決定論的に動かす部分とAIに委ねる部分の境界を設計した実装です。

## en

A local web dashboard for managing approvals and monitoring multiple AI coding CLI sessions (e.g. Claude Code) running in parallel. Built not just as a user of AI, but as someone who embeds AI into workflows — designing the boundary between deterministic control and what is delegated to the AI.
