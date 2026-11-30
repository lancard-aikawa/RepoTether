// 関連ページ (src/lib/links.ts) のテスト。`pnpm test` で実行する
import assert from "node:assert/strict";
import { test } from "node:test";
import { barItems, hostOf, normalizeUrl, titleCandidate } from "../src/lib/links.ts";

test("normalizeUrl: http / https だけを通し、スキームが無ければ https を補う", () => {
  assert.equal(normalizeUrl(" https://resend.com/emails "), "https://resend.com/emails");
  assert.equal(normalizeUrl("dash.cloudflare.com/abc/pages"), "https://dash.cloudflare.com/abc/pages");
  assert.equal(normalizeUrl("http://localhost:4000/"), "http://localhost:4000/");
  assert.equal(normalizeUrl(""), null);
  assert.equal(normalizeUrl("メモ"), null);
  assert.equal(normalizeUrl("a b.com"), null);
  assert.equal(normalizeUrl("javascript:alert(1)"), null);
  assert.equal(normalizeUrl("file:///C:/Windows/win.ini"), null);
});

test("titleCandidate: 取れたタイトルを使い、空やログイン画面のものはホスト名にする", () => {
  const url = "https://console.firebase.google.com/project/x/overview";
  assert.equal(titleCandidate("lancard-aikawa/LockWatch", "https://github.com/lancard-aikawa/LockWatch"), "lancard-aikawa/LockWatch");
  assert.equal(titleCandidate("", url), "console.firebase.google.com");
  assert.equal(titleCandidate("Sign in - Google Accounts", url), "console.firebase.google.com");
  assert.equal(titleCandidate("Log in | Cloudflare", "https://dash.cloudflare.com/"), "dash.cloudflare.com");
  assert.equal(titleCandidate("ログイン - Resend", "https://resend.com/emails"), "resend.com");
  // "login" を含むだけの語は巻き込まない
  assert.equal(titleCandidate("Blogging tips", "https://example.com/"), "Blogging tips");
  assert.equal(hostOf("not a url"), "not a url");
});

test("barItems: 開発 → ファイル → アプリの設定の順で、同じ URL は前のものを残す", () => {
  const items = barItems(
    {
      dev: [
        { name: "開発", url: "http://localhost:11420", command: "pnpm dev", file: "repotether.toml" },
        { name: "URL なし", url: null, command: "pnpm emu", file: "repotether.toml" },
      ],
      links: [
        { name: "本番", url: "https://Example.com", file: "repotether.toml" },
        { name: "管理", url: "https://admin.example.com/x/", file: "repotether.local.toml" },
      ],
    },
    [
      { title: "同じ本番", url: "https://example.com/" },
      { title: "同じ管理", url: "https://admin.example.com/x" },
      { title: "Resend", url: "https://resend.com/emails" },
    ],
  );
  assert.deepEqual(
    items.map((x) => [x.kind, x.name, x.file]),
    [
      ["dev", "開発", "repotether.toml"],
      ["link", "本番", "repotether.toml"],
      ["link", "管理", "repotether.local.toml"],
      ["link", "Resend", null],
    ],
  );
  assert.equal(items[0].command, "pnpm dev");
  assert.equal(items[0].devIndex, 0, "起動に使う [[dev]] の番号 (URL の無いものを飛ばしても元の番号)");
  assert.deepEqual(barItems(null, []), []);
});
