// 新しいセッションの画面が、起動の頼み（POST /api/spawn）に載せるモデル・考える量・契約を決める純関数。
//
// 画面から足した AI（同梱でない AI）は、同梱の AI 向けの欄（経路・許可の段・Claude / Codex だけの欄）を
// 送らない。モデルは定義が起動の引数で受け取るとき（Hub の宣言の model_choice）だけ、考える量は定義が
// 段を挙げているとき（/api/info の effort_levels）だけ送る。どちらの値の検査も Hub が同梱の AI と同じく行う。
import { effortForSpawnBody } from './spawn-confirm-store.js';
import { providerModelChoice } from './provider-declarations.js';

// 画面から足した AI に送るモデル。欄を出さない AI は空。候補に無い名前は、自由に入れてよい定義
// （models.allow_custom）のときだけ通し、そうでなければ null（呼び出し側は起動を止めて知らせる）。
export function customSpawnModel(provider: string, model: string): string | null {
  const name = String(model || '').trim();
  const choice = providerModelChoice(provider);
  if (!choice || !name) return '';
  if (choice.allowCustom || choice.items.some((item) => item.id === name)) return name;
  return null;
}

// 起動の頼みに載せる契約。その AI の契約の選択肢に無い値（前に選んでいた別の AI の契約など）は送らない。
// auto は、その AI の契約が 2 件以上あって欄が出ているときだけの選択肢。
export function subscriptionForSpawnBody(selected: string, profileIds: readonly string[]): string {
  const id = String(selected || '').trim();
  if (!id) return '';
  if (id === 'auto') return profileIds.length >= 2 ? 'auto' : '';
  return profileIds.includes(id) ? id : '';
}

export type CustomSpawnFields = { model?: string; effort?: string };

// 画面から足した AI の起動の頼みのうち、モデルと考える量の部分。model が null のときは、候補に無い
// 名前が入っている（起動を止める）。
export function customSpawnFields(
  provider: string,
  model: string,
  effort: string,
): { fields: CustomSpawnFields; modelRefused: boolean } {
  const fields: CustomSpawnFields = {};
  const name = customSpawnModel(provider, model);
  if (name === null) return { fields, modelRefused: true };
  if (name) fields.model = name;
  const level = effortForSpawnBody(provider, effort);
  if (level) fields.effort = level;
  return { fields, modelRefused: false };
}
