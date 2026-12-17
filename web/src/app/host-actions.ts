// この PC のデスクトップで何かを開く操作（フォルダ・既定のアプリ・ターミナル・ファイルを選ぶ画面）が、
// 今の画面から使えるか。
//
// Hub は、この PC の画面（127.0.0.1・localhost・::1 で開いた画面）からの頼みでだけ、それらを開く。
// 別の PC・スマホ・トンネル（`tailscale serve` など）越しの画面からの頼みは 403 で断る
// （rust/src/hub/host_routes.rs の preflight_authenticated と、auth.rs の logically_remote・default_host）。
// 開く先は Hub を動かしている PC のデスクトップで、離れた画面の前の人には見えないため。
// 断られるボタンを出したままにすると、押しても何も起きないか、分かりにくい失敗だけが出るので、
// 離れた画面では出さない（data-host-only の印を付けた部品は CSS で隠す）。
//
// 判定は、画面を開いた URL の名前だけで行う。Hub が見る Host の見出しは、ブラウザがこの名前から
// 作るので、同じ答えになる（中継の見出しを足す仕組みが手前にある場合は Hub が断る側に倒れる）。
const LOOPBACK_HOSTS = new Set(['127.0.0.1', 'localhost', '::1']);

export const HOST_ONLY_ATTR = 'data-host-only';
export const HOST_ACTIONS_UNAVAILABLE_CLASS = 'host-actions-unavailable';
export const HOST_ONLY_REASON_KEY = 'host_only_remote';

export function hostActionsAvailableFor(hostname: string): boolean {
  const host = String(hostname || '').trim().toLowerCase().replace(/^\[|\]$/g, '').replace(/\.$/, '');
  return LOOPBACK_HOSTS.has(host);
}

export function hostActionsAvailable(): boolean {
  if (typeof location === 'undefined') return true;
  return hostActionsAvailableFor(location.hostname);
}

// 画面の読み込み時に 1 回。離れた画面では、data-host-only の部品を CSS で隠す。
export function applyHostActionVisibility(): void {
  if (typeof document === 'undefined') return;
  document.documentElement.classList.toggle(HOST_ACTIONS_UNAVAILABLE_CLASS, !hostActionsAvailable());
}

// JS で作る部品に印を付ける。離れた画面では CSS で隠れる。
export function markHostOnly<T extends HTMLElement>(el: T): T {
  el.setAttribute(HOST_ONLY_ATTR, '');
  return el;
}
