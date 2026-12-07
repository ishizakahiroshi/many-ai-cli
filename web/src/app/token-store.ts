// Hub の token と読み取り専用の券を、ブラウザのどこに置くかを決める（監査 N24）。
//
// PC の手元の画面（origin が 127.0.0.1 / localhost / ::1 で、PC のブラウザ）では、タブの中
// （sessionStorage）にだけ置く。ブラウザを閉じても残る置き場（localStorage）は origin ごとで、
// origin はポートまでしか見ない。Hub が止まっている間や、別のポートへずれて起動した後に、
// 同じ PC の別の利用者がそのポートで待ち受けると、そこが返すページは同じ origin なので、
// 残っている値を読める。タブの中の値は、タブを閉じれば消える。再読み込みと、Hub を再起動
// した後の再接続は同じタブなので今までどおり動く。新しいタブやブックマークからは開けない
// ので、many-ai-cli（tray の「Hub を開く」など）から開く。開くたびに 1 回限りの番号で token
// を受け取る。
//
// スマホ・タブレットと、外からの画面（origin が 127.0.0.1 以外）は今までどおり localStorage
// に置く。「token 付きの URL や QR を一度開けば、保存した URL やホーム画面から開き直せる」
// 使い方のため。スマホは README の手順どおり SSH の転送でスマホ自身の 127.0.0.1 を開くので、
// origin だけでは PC の手元の画面と見分けられない。そこでブラウザの種類も見る。スマホは
// 1 人で使う端末で、「同じ PC の別の利用者がポートを取る」相手がいない。
//
// sw.ts（Service Worker）と rust/src/hub/reauth.html（サインインの画面）は、この module を
// 読み込めないので、同じ判定を自分で持っている。変えるときは 3 か所を揃える。
export const TOKEN_STORAGE_KEY = 'many-ai-cli-token';
export const ASSET_TICKET_STORAGE_KEY = 'many-ai-cli-asset-ticket';

export type KeyValueStore = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>;

export interface TokenStores {
  /** ブラウザを閉じても残る置き場（localStorage）。使えなければ null。 */
  lasting: KeyValueStore | null;
  /** タブを閉じると消える置き場（sessionStorage）。使えなければ null。 */
  tab: KeyValueStore | null;
}

/** 画面の hostname（`location.hostname`）が、この PC 自身を指すか。 */
export function isLoopbackHost(hostname: string): boolean {
  const host = String(hostname || '').trim().toLowerCase()
    .replace(/^\[/, '').replace(/\]$/, '').replace(/\.$/, '');
  if (host === 'localhost' || host.endsWith('.localhost') || host === '::1') return true;
  const parts = host.split('.');
  return parts.length === 4 && parts[0] === '127'
    && parts.every((part) => /^\d{1,3}$/.test(part) && Number(part) <= 255);
}

/** ブラウザの種類を見分けるのに使う値（`navigator` の一部）。 */
export interface BrowserKind {
  userAgent?: string;
  platform?: string;
  maxTouchPoints?: number;
  userAgentData?: { mobile?: boolean };
}

/** スマホ・タブレットのブラウザか。iPadOS の Safari は Mac と名乗るので、タッチの点数も見る。 */
export function isHandheld(browser: BrowserKind | null | undefined): boolean {
  if (!browser) return false;
  if (browser.userAgentData?.mobile === true) return true;
  if (/Android|iPhone|iPad|iPod/i.test(String(browser.userAgent || ''))) return true;
  return browser.platform === 'MacIntel' && Number(browser.maxTouchPoints) > 1;
}

/** token をタブの中にだけ置く画面か（PC の手元の画面）。 */
export function keepsTokenInTabOnly(hostname: string, browser: BrowserKind | null | undefined): boolean {
  return isLoopbackHost(hostname) && !isHandheld(browser);
}

function read(store: KeyValueStore | null, key: string): string {
  try { return store?.getItem(key) || ''; } catch (_) { return ''; }
}

function write(store: KeyValueStore | null, key: string, value: string): boolean {
  try {
    if (!store) return false;
    store.setItem(key, value);
    return true;
  } catch (_) { return false; }
}

function drop(store: KeyValueStore | null, key: string): void {
  try { store?.removeItem(key); } catch (_) { /* 使えない置き場には残っていない */ }
}

/**
 * 画面を開いたときの token を決め、置き場を整える。`urlToken` は URL の `?token=`（無ければ空）。
 * `tabOnly` は keepsTokenInTabOnly() の答え。見つからなければ空文字。
 */
export function loadToken(urlToken: string, tabOnly: boolean, stores: TokenStores): string {
  if (tabOnly) {
    // 前の版が localStorage に残した値は、この 1 回だけ使い、タブの中へ移して消す。
    const left = read(stores.lasting, TOKEN_STORAGE_KEY);
    drop(stores.lasting, TOKEN_STORAGE_KEY);
    drop(stores.lasting, ASSET_TICKET_STORAGE_KEY);
    const found = urlToken || read(stores.tab, TOKEN_STORAGE_KEY) || left;
    // タブの中にも置けないとき（private mode 等）は、このページの間だけ持つ。
    if (found) write(stores.tab, TOKEN_STORAGE_KEY, found);
    return found;
  }
  if (urlToken) {
    write(stores.lasting, TOKEN_STORAGE_KEY, urlToken);
    return urlToken;
  }
  return read(stores.lasting, TOKEN_STORAGE_KEY) || read(stores.tab, TOKEN_STORAGE_KEY);
}

/** 読み取り専用の券の置き場。PC の手元の画面ではタブの中、それ以外は localStorage。 */
export function ticketStore(tabOnly: boolean, stores: TokenStores): KeyValueStore | null {
  return tabOnly ? stores.tab : stores.lasting;
}

/** いまのブラウザの置き場。触れただけで例外になる環境（private mode 等）では null。 */
export function browserStores(): TokenStores {
  let lasting: KeyValueStore | null = null;
  let tab: KeyValueStore | null = null;
  try { lasting = localStorage; } catch (_) { /* 使えない */ }
  try { tab = sessionStorage; } catch (_) { /* 使えない */ }
  return { lasting, tab };
}

/** いまの画面が、token をタブの中にだけ置く画面か。画面の外（試験など）では false。 */
export function currentPageKeepsTokenInTabOnly(): boolean {
  try { return keepsTokenInTabOnly(location.hostname, navigator); } catch (_) { return false; }
}

// ---- 相手が本物の Hub かを確かめる（監査 K06）----
//
// 画面は token をタブの中に持ち、要求のたびに送る。Hub が止まると画面は自分で何度もつなぎ直す。
// Hub が止まっている間は、同じ PC の別の利用者のプログラムでもそのポートで待ち受けられ、
// つなぎ直した画面から token（Hub を起動し直しても変わらない）と、PIN の画面に入れた PIN を
// 受け取れてしまう。ブラウザからはポートの持ち主を調べられないので、token を送る前に、
// 相手が同じ token を持っていることを確かめる。画面が作った乱数と、画面が見ているポートを
// GET /api/hub-proof に送ると（token も cookie も付けない）、Hub は「自分が実際に待ち受けて
// いるポート」も入れた HMAC-SHA256（鍵は token）を返す。画面は同じ値を自分で計算して比べる。
//
// 別のポートで動く本物の Hub へ問い合わせを中継する偽物は、Hub が答えたポートでばれる。
// 画面は、最初に確かめたとき（ページを読み込んだ相手）に Hub が答えたポートを覚え、つなぎ直した
// 後に違うポートを答える相手を本物と見なさない。SSH の転送で別のポート番号から見ている画面も、
// Hub 自身のポートは変わらないので通る。
//
// crypto.subtle は安全な origin（https・127.0.0.1）でしか使えず、LAN の http:// の画面では
// 無い。どの画面でも同じに動くよう、SHA-256 と HMAC はここで計算する（依存を足さない）。
// 乱数の crypto.getRandomValues は安全でない origin でも使える。
// 対になる Hub の側は rust/src/hub/hub_proof.rs。文の形（HUB_PROOF_DOMAIN と改行）を揃える。
export const HUB_PROOF_PATH = '/api/hub-proof';
export const HUB_PROOF_DOMAIN = 'many-ai-cli/hub-proof/v1';

const SHA256_K = new Uint32Array([
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
  0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
  0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
  0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
  0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
  0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
]);

function rotr(x: number, n: number): number {
  return (x >>> n) | (x << (32 - n));
}

/** SHA-256（FIPS 180-4）。 */
export function sha256(data: Uint8Array): Uint8Array {
  const h = new Uint32Array([
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
  ]);
  const padded = new Uint8Array(Math.ceil((data.length + 9) / 64) * 64);
  padded.set(data);
  padded[data.length] = 0x80;
  const view = new DataView(padded.buffer);
  const bits = data.length * 8;
  view.setUint32(padded.length - 8, Math.floor(bits / 0x100000000));
  view.setUint32(padded.length - 4, bits >>> 0);
  const w = new Uint32Array(64);
  for (let offset = 0; offset < padded.length; offset += 64) {
    for (let i = 0; i < 16; i++) w[i] = view.getUint32(offset + i * 4);
    for (let i = 16; i < 64; i++) {
      const s0 = rotr(w[i - 15], 7) ^ rotr(w[i - 15], 18) ^ (w[i - 15] >>> 3);
      const s1 = rotr(w[i - 2], 17) ^ rotr(w[i - 2], 19) ^ (w[i - 2] >>> 10);
      w[i] = w[i - 16] + s0 + w[i - 7] + s1;
    }
    let a = h[0], b = h[1], c = h[2], d = h[3], e = h[4], f = h[5], g = h[6], k = h[7];
    for (let i = 0; i < 64; i++) {
      const t1 = (k + (rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25)) + ((e & f) ^ (~e & g)) + SHA256_K[i] + w[i]) | 0;
      const t2 = ((rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22)) + ((a & b) ^ (a & c) ^ (b & c))) | 0;
      k = g; g = f; f = e; e = (d + t1) | 0; d = c; c = b; b = a; a = (t1 + t2) | 0;
    }
    h[0] += a; h[1] += b; h[2] += c; h[3] += d; h[4] += e; h[5] += f; h[6] += g; h[7] += k;
  }
  const out = new Uint8Array(32);
  const outView = new DataView(out.buffer);
  for (let i = 0; i < 8; i++) outView.setUint32(i * 4, h[i]);
  return out;
}

/** HMAC-SHA256（RFC 2104）。 */
export function hmacSha256(key: Uint8Array, message: Uint8Array): Uint8Array {
  const block = new Uint8Array(64);
  block.set(key.length > 64 ? sha256(key) : key);
  const inner = new Uint8Array(64 + message.length);
  const outer = new Uint8Array(64 + 32);
  for (let i = 0; i < 64; i++) {
    inner[i] = block[i] ^ 0x36;
    outer[i] = block[i] ^ 0x5c;
  }
  inner.set(message, 64);
  outer.set(sha256(inner), 64);
  return sha256(outer);
}

export function toHex(bytes: Uint8Array): string {
  let out = '';
  for (const byte of bytes) out += byte.toString(16).padStart(2, '0');
  return out;
}

/** Hub と画面が同じに組み立てる文。nonce は 16 進の小文字、ポートは 10 進。 */
export function hubProofMessage(nonce: string, hubPort: number, originPort: number): string {
  return `${HUB_PROOF_DOMAIN}\n${nonce}\n${hubPort}\n${originPort}`;
}

/** token を鍵にした、確かめの答えの正しい値（16 進の小文字）。 */
export function hubProofMac(token: string, nonce: string, hubPort: number, originPort: number): string {
  const encoder = new TextEncoder();
  return toHex(hmacSha256(encoder.encode(token), encoder.encode(hubProofMessage(nonce, hubPort, originPort))));
}

/** 長さの等しい 2 つの文字列を、どこで違っても同じ手間で比べる。長さは秘密ではない。 */
export function sameProof(a: string, b: string): boolean {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}

/** 画面の origin のポート。既定のポートは URL に出ないので補う。 */
export function originPortOf(loc: { port?: string; protocol?: string }): number {
  const port = Number(loc?.port || '');
  if (Number.isInteger(port) && port > 0) return port;
  return loc?.protocol === 'https:' ? 443 : 80;
}

/**
 * 確かめた結果。
 * - verified: 同じ token を持ち、覚えたポートで待ち受ける相手（Hub）。
 * - no-token: 画面が token を持たない（確かめようが無く、送る秘密も無い）。
 * - mismatch: 答えが合わない、または覚えたポートと違う（別のプログラム、または全アクセス失効で token が変わった）。
 * - unsupported: 確かめの窓口を持たない相手（古い Hub を含む）。
 * - unreachable: 相手に届かない（Hub が止まっている）。
 */
export type HubProofOutcome = 'verified' | 'no-token' | 'mismatch' | 'unsupported' | 'unreachable';

export interface HubProofResult {
  outcome: HubProofOutcome;
  /** unreachable のときの fetch の失敗。 */
  error?: unknown;
}

export interface HubProofResponse {
  ok: boolean;
  json(): Promise<unknown>;
}

export interface HubProofEnv {
  /** 画面が持つ token（無ければ空）。 */
  token: string;
  /** 画面の origin のポート（originPortOf(location)）。 */
  originPort(): number;
  /** cookie も認証の header も付けずに呼ぶ fetch。 */
  fetch(url: string, init: RequestInit): Promise<HubProofResponse>;
  randomBytes(length: number): Uint8Array;
}

export interface HubProofGate {
  /** 今の接続の相手を確かめる。確かめた結果は reset() まで使い回し、失敗は覚えない。 */
  ensure(): Promise<HubProofResult>;
  /** 接続が切れた。次に送る前に確かめ直す。 */
  reset(): void;
  /** 切れた後で、まだ確かめ直していない（読み取り専用の券も出さない）間は true。 */
  suspect(): boolean;
}

type Checked = HubProofResult & { hubPort?: number };

export function createHubProofGate(env: HubProofEnv): HubProofGate {
  let epoch = 0;
  let pending: Promise<HubProofResult> | null = null;
  let pinnedPort = 0;
  let suspect = false;

  async function check(): Promise<Checked> {
    if (!env.token) return { outcome: 'no-token' };
    const nonce = toHex(env.randomBytes(16));
    const originPort = env.originPort();
    let body: any;
    try {
      const res = await env.fetch(`${HUB_PROOF_PATH}?nonce=${nonce}&origin_port=${originPort}`, {
        method: 'GET', credentials: 'omit', cache: 'no-store',
      });
      if (!res.ok) return { outcome: 'unsupported' };
      try { body = await res.json(); } catch (_) { return { outcome: 'unsupported' }; }
    } catch (error) {
      return { outcome: 'unreachable', error };
    }
    const hubPort = Number(body?.hub_port);
    const mac = typeof body?.mac === 'string' ? body.mac : '';
    if (!Number.isInteger(hubPort) || hubPort < 1 || hubPort > 65535 || !/^[0-9a-f]{64}$/.test(mac)) {
      return { outcome: 'unsupported' };
    }
    if (!sameProof(hubProofMac(env.token, nonce, hubPort, originPort), mac)) return { outcome: 'mismatch' };
    if (pinnedPort && hubPort !== pinnedPort) return { outcome: 'mismatch' };
    return { outcome: 'verified', hubPort };
  }

  function start(): Promise<HubProofResult> {
    const at = epoch;
    const run: Promise<HubProofResult> = check().then(({ outcome, error, hubPort }) => {
      if (at === epoch) {
        if (outcome === 'verified' || outcome === 'no-token') {
          if (outcome === 'verified' && !pinnedPort && hubPort) pinnedPort = hubPort;
          suspect = false;
        } else if (pending === run) {
          // 失敗は覚えない。次に送るときにもう一度確かめる。
          pending = null;
        }
      }
      return error === undefined ? { outcome } : { outcome, error };
    });
    pending = run;
    return run;
  }

  return {
    async ensure() {
      for (;;) {
        const at = epoch;
        const result = await (pending ?? start());
        // 待つ間に切れたら、その答えは前の接続のもの。確かめ直す。
        if (at === epoch) return result;
      }
    },
    reset() {
      epoch++;
      pending = null;
      suspect = true;
    },
    suspect: () => suspect,
  };
}
