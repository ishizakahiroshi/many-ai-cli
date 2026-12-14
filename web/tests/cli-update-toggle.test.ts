import { afterEach, describe, expect, test } from 'bun:test';
import { cliUpdateToggleShown } from '../src/app/cli-availability';
import { cacheProviderDeclarations, clearProviderDeclarations } from '../src/app/provider-declarations';
import { setProviderUpdateEnabled } from '../src/app/provider-store';

describe('the update switch on the CLI list', () => {
  test('is not shown for an AI only a person drives', () => {
    expect(cliUpdateToggleShown('human_only')).toBe(false);
    expect(cliUpdateToggleShown('trial_scope')).toBe(false);
    // An AI the person can switch on or off keeps it.
    expect(cliUpdateToggleShown('update_disabled')).toBe(true);
    expect(cliUpdateToggleShown(undefined)).toBe(true);
  });
});

function jsonResponse(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
}

describe('setProviderUpdateEnabled expected_revision contract', () => {
  const realFetch = globalThis.fetch;

  afterEach(() => {
    globalThis.fetch = realFetch;
    clearProviderDeclarations();
  });

  async function capturePatch(
    id: string,
    detailBody: unknown,
    enabled: boolean,
  ): Promise<{ expected_revision: string; definition: Record<string, unknown> }> {
    let patchBody: { expected_revision: string; definition: Record<string, unknown> } | null = null;
    globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
      const method = (init?.method || 'GET').toUpperCase();
      const url = String(input);
      if (method === 'GET' && url === `/api/providers/${encodeURIComponent(id)}`) {
        return jsonResponse(200, detailBody);
      }
      if (method === 'PATCH' && url === `/api/providers/${encodeURIComponent(id)}`) {
        patchBody = JSON.parse(String(init?.body || '{}'));
        return jsonResponse(200, { revision: 'registry-rev-next', diagnostics: [] });
      }
      throw new Error(`unexpected request ${method} ${url}`);
    }) as unknown as typeof fetch;

    const result = await setProviderUpdateEnabled(id, enabled);
    expect(result.ok).toBe(true);
    if (!patchBody) throw new Error('expected PATCH request');
    return patchBody;
  }

  test('custom provider sends the registry revision (detail.revision), not empty effective_source.revision', async () => {
    cacheProviderDeclarations([
      { id: 'claude', builtin: true },
      { id: 'devin', builtin: false },
    ]);
    const patch = await capturePatch('devin', {
      revision: 'registry-rev-1',
      provider: {
        id: 'devin',
        display_name: 'Devin CLI',
        launch: { executable: 'devin' },
        update: { args: ['update'] },
        effective_source: { origin: 'user' },
        revision: 'registry-rev-1',
        field_origins: { id: { origin: 'user' } },
      },
      diagnostics: [],
    }, false);
    expect(patch.expected_revision).toBe('registry-rev-1');
    expect(patch.definition.update).toEqual({ args: ['update'], enabled: false });
    expect('effective_source' in patch.definition).toBe(false);
    expect('revision' in patch.definition).toBe(false);
  });

  test('custom provider falls back to detail.revision even before declarations are loaded', async () => {
    clearProviderDeclarations();
    const patch = await capturePatch('devin', {
      revision: 'registry-rev-2',
      provider: {
        id: 'devin',
        display_name: 'Devin CLI',
        launch: { executable: 'devin' },
        update: { args: ['update'], enabled: false },
        effective_source: { origin: 'user' },
        revision: 'registry-rev-2',
      },
      diagnostics: [],
    }, true);
    expect(patch.expected_revision).toBe('registry-rev-2');
    expect(patch.definition.update).toEqual({ args: ['update'], enabled: true });
  });

  test('built-in provider without override sends empty expected_revision', async () => {
    cacheProviderDeclarations([{ id: 'claude', builtin: true }]);
    const patch = await capturePatch('claude', {
      revision: 'registry-rev-1',
      provider: {
        id: 'claude',
        display_name: 'Claude',
        update: { args: ['update'] },
        effective_source: { origin: 'embedded' },
        revision: 'registry-rev-1',
      },
      diagnostics: [],
    }, false);
    expect(patch.expected_revision).toBe('');
    expect(patch.definition.update).toEqual({ args: ['update'], enabled: false });
  });

  test('built-in provider with prior override sends effective_source.revision', async () => {
    cacheProviderDeclarations([{ id: 'claude', builtin: true }]);
    const patch = await capturePatch('claude', {
      revision: 'registry-rev-1',
      provider: {
        id: 'claude',
        display_name: 'Claude',
        update: { args: ['update'], enabled: false },
        effective_source: { origin: 'override', revision: 'history-rev-7' },
        revision: 'registry-rev-1',
      },
      diagnostics: [],
    }, true);
    expect(patch.expected_revision).toBe('history-rev-7');
    expect(patch.definition.update).toEqual({ args: ['update'], enabled: true });
  });
});
