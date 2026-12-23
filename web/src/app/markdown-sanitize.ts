// Markdown のプレビュー（files-view.ts の renderMarkdown）が DOMPurify に渡す設定（DOM に触れない）。
//
// 読むだけの文書から、Hub の画面の部品や動きを作らせない。
// - form・button・style などの部品と、それに効く属性は通さない。
// - id と name も通さない。文書が `id="action-bar"` のような Hub の部品と同じ id の要素を作ると、
//   getElementById がその要素を返し、承認のバーなどの描き先や読み元が文書の中へずれる（監査 C37）。
//   見出しへの飛び先は使っていない（marked v12 は見出しに id を付けず、`#…` のリンクは
//   パスのポップアップとして扱う）ので、前置きを付けて残す必要もない。
// - data-* は既定で全部通るので止め、要るものだけ明示で通す。
export const MARKDOWN_FORBID_TAGS = ['form', 'button', 'input', 'select', 'option', 'textarea', 'fieldset', 'style', 'link', 'base', 'map', 'area', 'label', 'output'];
export const MARKDOWN_FORBID_ATTR = ['action', 'method', 'form', 'formaction', 'formmethod', 'formenctype', 'formtarget', 'style', 'usemap', 'for', 'id', 'name'];

export function markdownSanitizeConfig(remote: boolean, selfLinkAttr: string): Record<string, unknown> {
  const config: Record<string, unknown> = {
    ALLOW_DATA_ATTR: false,
    ADD_ATTR: ['target', selfLinkAttr],
    // map / area / usemap: 画像の上に、bindUrlLinksIn の外で押せる行き先を置けるので通さない。
    // label / output / for: 同じ文書にある Hub の部品（id で名指し）へクリックを送れるので通さない（監査 U9-S2）。
    FORBID_TAGS: [...MARKDOWN_FORBID_TAGS],
    FORBID_ATTR: [...MARKDOWN_FORBID_ATTR],
  };
  if (remote) {
    // Markdown の中に直接書かれた HTML（<a href="/…"> <img src="/…"> <video src> など）も同じ扱いにする。
    // URL を持つ属性は http(s) だけ通し、相対・絶対パス・file: などは属性ごと外す（<img src="data:…"> は別枠で通る）。
    config.ALLOWED_URI_REGEXP = /^(?:https?:)/i;
    config.ADD_ATTR = ['target']; // 自前のリンクは作らない（selfLinkAttr も通さない）
    config.FORBID_TAGS = [...MARKDOWN_FORBID_TAGS, 'video', 'audio', 'source', 'track', 'picture', 'iframe', 'frame', 'frameset', 'object', 'embed', 'svg', 'math'];
    config.FORBID_ATTR = [...MARKDOWN_FORBID_ATTR, 'srcset', 'poster', 'ping', 'background', 'xlink:href'];
  }
  return config;
}
