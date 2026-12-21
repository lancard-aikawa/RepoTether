// 履歴タブの範囲 (src/lib/scope.ts) のテスト。`pnpm test` で実行する
import assert from "node:assert/strict";
import { test } from "node:test";
import * as s from "../src/lib/scope.ts";

const p = (key: string, path: string | null, tags: string[] = []): s.ScopeTarget => ({ key, name: key, path, tags });
const projects = [
  p("rt", "C:\\Repos\\mywork\\RepoTether", ["私事/ローカル"]),
  p("ks", "C:\\Repos\\mywork\\KeyShelf", ["私事"]),
  p("game", "C:\\Repos\\game\\Ugologo", ["私事/ゲーム"]),
  p("kiri", "C:\\Repos\\internal\\kiridokoro\\kiridokoro-cf", ["社内/kiridokoro"]),
  p("remote", null, ["私事"]),
];

test("タグは下の階層も含み、名前の前方一致だけでは当てない", () => {
  const keys = (scope: string) => projects.filter((x) => s.inScope(x, scope)).map((x) => x.key);
  assert.deepEqual(keys("tag:私事"), ["rt", "ks", "game", "remote"]);
  assert.deepEqual(keys("tag:私事/ゲーム"), ["game"]);
  assert.deepEqual(s.inScope(p("x", null, ["私事メモ"]), "tag:私事"), false);
});

test("フォルダは下のフォルダも含み、大文字・区切りの違いを気にしない", () => {
  const keys = (scope: string) => projects.filter((x) => s.inScope(x, scope)).map((x) => x.key);
  assert.deepEqual(keys("folder:c:/repos/mywork"), ["rt", "ks"]);
  assert.deepEqual(keys("folder:c:/repos"), ["rt", "ks", "game", "kiri"]);
  // 名前の前方一致 (mywork と myworkX) では当てない
  assert.equal(s.inScope(p("y", "C:\\Repos\\myworkX\\A"), "folder:c:/repos/mywork"), false);
});

test("フォルダの候補は、プロジェクトを直に含むか、2 つ以上に分かれる所だけ", () => {
  const labels = s.folderOptions(projects).map((o) => `${o.label} ${o.count}`);
  // C: → C:\Repos は 1 本道なので C: は出さない。kiridokoro は kiridokoro-cf を直に含むので出す、internal は出さない
  assert.deepEqual(labels, ["C:\\Repos 4", "C:\\Repos\\game 1", "C:\\Repos\\internal\\kiridokoro 1", "C:\\Repos\\mywork 2"]);
});

test("タグの候補は渡した順で、当たらないものを出さない", () => {
  const o = s.tagOptions(projects, ["社内", "社内/kiridokoro", "私事", "私事/動画"]);
  assert.deepEqual(
    o.map((x) => `${x.label} ${x.count}`),
    ["社内 1", "社内/kiridokoro 1", "私事 4"],
  );
});

test("保存してあった範囲が候補に無ければ「すべて」に戻す", () => {
  const o = s.tagOptions(projects, ["私事"]);
  assert.equal(s.validScope("tag:私事", o), "tag:私事");
  assert.equal(s.validScope("tag:消したタグ", o), "");
  assert.equal(s.validScope("", o), "");
});
