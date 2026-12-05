// History-lite state that does not touch the DOM, so the open/select/export
// order can be checked without a browser.
import { resolveCurrentReviewLoad } from './review-load-generation.js';

export type HistoryMessage = { id: number | string; ts: string; role: string; rawText?: string; normalizedText?: string };

// pickMessages returns the checked messages, or every message when nothing is
// checked. Ids are compared as strings because the checkbox value is always a
// string while the API id may be a number or a string.
export function pickMessages<M extends { id: unknown }>(messages: M[], checkedIds: Iterable<unknown>): M[] {
  const ids = new Set(Array.from(checkedIds, (v) => String(v)));
  const picked = messages.filter((m) => ids.has(String(m.id)));
  return picked.length ? picked : messages;
}

export interface HistorySessionState<S> {
  readonly selected: S | null;
  readonly messages: HistoryMessage[];
  // open selects the session right away and fills messages when the load
  // finishes. A response or error from an older open() never changes the state.
  open(item: S, fetchMessages: (item: S) => Promise<HistoryMessage[]>): Promise<void>;
}

export function createHistorySessionState<S>(
  onChange: () => void,
  onLoadError: (error: unknown) => void,
): HistorySessionState<S> {
  let generation = 0;
  let selected: S | null = null;
  let messages: HistoryMessage[] = [];
  return {
    get selected() { return selected; },
    get messages() { return messages; },
    async open(item, fetchMessages) {
      const mine = ++generation;
      selected = item;
      messages = [];
      onChange();
      try {
        const outcome = await resolveCurrentReviewLoad(mine, () => generation, () => fetchMessages(item));
        if (outcome.stale) return;
        messages = outcome.value ?? [];
      } catch (error) {
        onLoadError(error);
      }
      onChange();
    },
  };
}

export type HistoryExportFormat = 'md' | 'txt' | 'json';

// buildHistoryExport renders one payload from the already-picked messages, so
// JSON, MD, TXT and the clipboard text all carry the same selection.
export function buildHistoryExport(
  format: HistoryExportFormat,
  session: { label?: string; title?: string },
  picked: HistoryMessage[],
): string {
  const body = picked.map((m) => `[${m.role}] ${m.normalizedText || m.rawText || ''}`).join('\n\n');
  if (format === 'json') return JSON.stringify({ session, messages: picked }, null, 2);
  if (format === 'md') return `# ${session.label || session.title || 'Session history'}\n\n${body}`;
  return body;
}
