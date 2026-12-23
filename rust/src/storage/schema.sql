-- Exact base schema from Go 21d0bc7 internal/sessionstore/store.go.
CREATE TABLE IF NOT EXISTS sessions (
			id INTEGER PRIMARY KEY AUTOINCREMENT,
			live_session_id INTEGER NOT NULL,
			provider TEXT,
			display_name TEXT,
			cwd TEXT,
			branch TEXT,
			label TEXT,
			model TEXT,
			route TEXT,
			shell TEXT,
			state TEXT,
			started_at TEXT,
			last_output_at TEXT,
			ended_at TEXT,
			log_path TEXT,
			jsonl_path TEXT UNIQUE,
			first_message TEXT,
			last_message TEXT,
			end_reason TEXT,
			title TEXT,
			tags_json TEXT,
			summary TEXT,
			parent_session_id INTEGER NOT NULL DEFAULT 0,
			role TEXT,
			auto INTEGER NOT NULL DEFAULT 0,
			depth INTEGER NOT NULL DEFAULT 0,
			orchestration_id TEXT,
			board_path TEXT,
			worktree_branch TEXT,
			subscription_id TEXT,
			pinned INTEGER NOT NULL DEFAULT 0,
			color TEXT,
			note TEXT,
			auto_title TEXT,
			archived INTEGER NOT NULL DEFAULT 0,
			-- Rust only: what opening a stopped session again needs (the AI CLI's
			-- own conversation id, the start settings as JSON, the row it was
			-- opened again from). Older databases get them from ensure_columns.
			agent_session_id TEXT NOT NULL DEFAULT '',
			launch_spec TEXT NOT NULL DEFAULT '',
			resumed_from INTEGER,
			-- Rust only: taken off the session cards with ×; the history keeps it.
			card_dismissed INTEGER NOT NULL DEFAULT 0,
			-- Rust only: the recent-conversations list. card_pinned keeps a
			-- conversation at the top; the card_* texts are one masked line each
			-- of the AI CLI's record, kept so the list need not read it again
			-- (card_digest_key says which state of the row they were read for).
			card_pinned INTEGER NOT NULL DEFAULT 0,
			card_digest_key TEXT NOT NULL DEFAULT '',
			card_first_request TEXT NOT NULL DEFAULT '',
			card_last_line TEXT NOT NULL DEFAULT '',
			card_record TEXT NOT NULL DEFAULT '',
			created_at TEXT NOT NULL DEFAULT (datetime('now')),
			updated_at TEXT NOT NULL DEFAULT (datetime('now'))
		);

CREATE TABLE IF NOT EXISTS events (
			id INTEGER PRIMARY KEY AUTOINCREMENT,
			session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
			ts TEXT,
			type TEXT NOT NULL,
			payload_json TEXT NOT NULL
		);

CREATE TABLE IF NOT EXISTS messages (
			id INTEGER PRIMARY KEY AUTOINCREMENT,
			session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
			ts TEXT,
			role TEXT NOT NULL,
			kind TEXT NOT NULL,
			text TEXT,
			raw_text TEXT,
			payload_json TEXT
		);

CREATE TABLE IF NOT EXISTS approvals (
			id INTEGER PRIMARY KEY AUTOINCREMENT,
			session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
			sig TEXT NOT NULL,
			source TEXT,
			kind TEXT,
			question TEXT,
			context TEXT,
			options_json TEXT,
			selected_text TEXT,
			state TEXT NOT NULL,
			detected_at TEXT,
			resolved_at TEXT,
			provider TEXT,
			candidate_key TEXT,
			source_epoch INTEGER NOT NULL DEFAULT 0,
			block TEXT,
			UNIQUE(session_id, sig)
		);

CREATE TABLE IF NOT EXISTS attachments (
			id INTEGER PRIMARY KEY AUTOINCREMENT,
			session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
			ts TEXT,
			path TEXT,
			filename TEXT,
			mime TEXT,
			size INTEGER
		);

CREATE INDEX IF NOT EXISTS idx_sessions_live ON sessions(live_session_id);

CREATE INDEX IF NOT EXISTS idx_sessions_started ON sessions(started_at);

CREATE INDEX IF NOT EXISTS idx_messages_session ON messages(session_id, id);

CREATE INDEX IF NOT EXISTS idx_events_session ON events(session_id, id);

CREATE INDEX IF NOT EXISTS idx_approvals_state ON approvals(state, detected_at);
