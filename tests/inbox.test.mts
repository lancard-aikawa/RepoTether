// 新着タブの並べ方・絞り込み・言葉 (src/lib/inbox.ts) のテスト。`pnpm test` で実行する
import assert from "node:assert/strict";
import { test } from "node:test";
import * as ib from "../src/lib/inbox.ts";

const item = (id: string, over: Record<string, unknown> = {}): any => ({
  id,
  accountId: "a1",
  reason: "assign",
  subjectType: "Issue",
  title: `t${id}`,
  apiUrl: null,
  webUrl: `https://github.com/o/r/issues/${id}`,
  repo: "o/r",
  repoUrl: "https://github.com/o/r",
  updatedAt: "2026-12-18T10:00:00Z",
  unread: true,
  lastReadAt: null,
  ...over,
});

const acc = (items: any[], over: Record<string, unknown> = {}): any => ({
  accountId: "a1",
  label: "GitHub",
  fetchedAt: null,
  etag: null,
  pollInterval: null,
  participating: false,
  items,
  error: null,
  ...over,
});

test("未読が先、その中は新しい順。アカウントをまたいで並べる", () => {
  const inbox = {
    accounts: [
      acc([item("1", { updatedAt: "2026-12-18T09:00:00Z" }), item("2", { unread: false, updatedAt: "2026-12-19T00:00:00Z" })]),
      acc([item("3", { updatedAt: "2026-12-18T11:00:00Z" })], { accountId: "a2" }),
    ],
  };
  assert.deepEqual(
    ib.allItems(inbox).map((x) => x.id),
    ["3", "1", "2"],
  );
  assert.deepEqual(ib.allItems(null), []);
});

test("同じ通知が 2 度入っていたら 1 件にする (一覧の鍵が重なると Svelte が例外を投げ、窓が 500 になる)", () => {
  const inbox = {
    accounts: [
      acc([item("1", { updatedAt: "2026-12-24T00:38:00Z", title: "new" }), item("2"), item("1", { updatedAt: "2026-12-24T00:30:00Z", title: "old" })]),
      // 別のアカウントの同じ ID は別の通知
      acc([item("1", { accountId: "a2" })], { accountId: "a2" }),
    ],
  };
  const all = ib.allItems(inbox);
  assert.deepEqual(
    all.map((x) => `${x.accountId}:${x.id}`),
    ["a1:1", "a1:2", "a2:1"],
  );
  assert.equal(all.find((x) => x.accountId === "a1" && x.id === "1")!.title, "new");
});

test("絞り込みはリポジトリ・理由・種類の積", () => {
  const items = [
    item("1"),
    item("2", { subjectType: "PullRequest", webUrl: "https://github.com/o/r/pull/2" }),
    item("3", { repo: "o/s", reason: "mention" }),
    item("4", { subjectType: "CheckSuite", reason: "ci_activity" }),
  ];
  const ids = (f: Partial<ib.ViewFilter>) => ib.applyFilter(items, { ...ib.NO_FILTER, ...f }).map((x) => x.id);
  assert.deepEqual(ids({}), ["1", "2", "3", "4"]);
  assert.deepEqual(ids({ kind: "pr" }), ["2"]);
  assert.deepEqual(ids({ kind: "other" }), ["4"]);
  assert.deepEqual(ids({ repo: "o/r", kind: "issue" }), ["1"]);
  assert.deepEqual(ids({ reason: "mention" }), ["3"]);
});

test("件数の多い順、同数は名前順", () => {
  const items = [item("1", { repo: "o/b" }), item("2", { repo: "o/a" }), item("3", { repo: "o/c" }), item("4", { repo: "o/c" })];
  assert.deepEqual(
    ib.countBy(items, (x) => x.repo),
    [
      { value: "o/c", count: 2 },
      { value: "o/a", count: 1 },
      { value: "o/b", count: 1 },
    ],
  );
});

test("番号は issues と pull の URL からだけ取る", () => {
  assert.equal(ib.numberOf({ webUrl: "https://github.com/o/r/issues/412" }), 412);
  assert.equal(ib.numberOf({ webUrl: "https://github.com/o/r/pull/9" }), 9);
  assert.equal(ib.numberOf({ webUrl: "https://github.com/o/r/pull/9/files" }), 9);
  assert.equal(ib.numberOf({ webUrl: "https://github.com/o/r/actions" }), null);
  assert.equal(ib.numberOf({ webUrl: "https://github.com/o/issues/r" }), null);
});

test("言葉: 知らない理由・種類は原文のまま", () => {
  assert.equal(ib.reasonLabel("review_requested"), "依頼");
  assert.equal(ib.reasonLabel("new_reason"), "new_reason");
  assert.equal(ib.typeLabel("PullRequest"), "PR");
  assert.equal(ib.typeLabel("Unknown"), "Unknown");
  assert.equal(ib.repoName("lancardcomdev/e-shiirecho"), "e-shiirecho");
});

test("定期の取得の時期: 設定の間隔と X-Poll-Interval の長い方", () => {
  const now = Date.parse("2026-12-21T01:00:00Z");
  const at = (min: number) => new Date(now - min * 60000).toISOString();
  assert.equal(ib.inboxDue(null, 5, now), true);
  assert.equal(ib.inboxDue({ accounts: [] }, 5, now), true);
  assert.equal(ib.inboxDue({ accounts: [acc([], { fetchedAt: at(4) })] }, 5, now), false);
  assert.equal(ib.inboxDue({ accounts: [acc([], { fetchedAt: at(5) })] }, 5, now), true);
  assert.equal(ib.inboxDue({ accounts: [acc([], { fetchedAt: at(6), pollInterval: 600 })] }, 5, now), false);
  assert.equal(ib.inboxDue({ accounts: [acc([], { fetchedAt: at(6) })] }, 0, now), false);
});

test("新着を取るアカウントは、有効な GitHub で、新着を切っていないもの", () => {
  const a = (id: string, kind = "github", enabled = true) => ({ id, kind, enabled });
  assert.equal(ib.hasInboxAccounts(null), false);
  assert.equal(ib.hasInboxAccounts({ accounts: [a("g", "gogs")] }), false);
  assert.equal(ib.hasInboxAccounts({ accounts: [a("g", "github", false)] }), false);
  assert.equal(ib.hasInboxAccounts({ accounts: [a("g")], inbox: { accountsOff: ["g"] } }), false);
  assert.equal(ib.hasInboxAccounts({ accounts: [a("g")], inbox: { accountsOff: [] } }), true);
});

// ---- 取捨選択 ----

const rule = (over: Record<string, unknown> = {}): any => ({ repo: "", reason: [], type: [], title: "", action: "hide", note: "", ...over });
const NOW = Date.parse("2026-12-21T03:00:00Z");

test("規則: 上から順に最初に合ったもの。どれにも合わなければ出す", () => {
  const items = [
    item("1", { reason: "author", subjectType: "PullRequest" }),
    item("2", { reason: "author", subjectType: "Issue" }),
    item("3", { repo: "x/y", reason: "assign" }),
  ];
  const rules = [rule({ reason: ["author"], type: ["PullRequest"], action: "dim" }), rule({ repo: "o/*", action: "hide" })];
  const cl = ib.classify(items, rules, ib.emptyState(), NOW);
  assert.deepEqual(
    cl.map((x) => [x.item.id, x.bucket, x.rule]),
    [
      ["1", "dim", 0],
      ["2", "hide", 1],
      ["3", "show", null],
    ],
  );
  assert.deepEqual(ib.bucketCounts(cl), { show: 1, dim: 1, hide: 1, snoozed: 0, done: 0, muted: 0, closed: 0 });
});

test("規則: glob は大文字小文字を区別せず、* 以外の記号はそのまま", () => {
  assert.ok(ib.globToRegExp("LancardComDev/*").test("lancardcomdev/e-shiirecho"));
  assert.ok(!ib.globToRegExp("o/r.x").test("o/rax"));
  assert.ok(ib.globToRegExp("*/e-*").test("a/e-b"));
});

test("規則: 件名の正規表現。書けていなければその規則は合わず、理由を返す", () => {
  const ok = ib.compileRule(rule({ title: "^\\[bot\\]" }));
  assert.equal(ok.error, null);
  assert.ok(ok.test(item("1", { title: "[BOT] bump" })));
  assert.ok(!ok.test(item("2", { title: "fix [bot]" })));
  const bad = ib.compileRule(rule({ title: "(" }));
  assert.match(bad.error ?? "", /正規表現/);
  assert.ok(!bad.test(item("3")));
});

test("1 件ずつ: 黙 > 済 > 後で > 規則。済は新しい動きがあれば戻り、後では期限で戻る", () => {
  const st = ib.emptyState();
  st.muted["1"] = { at: "", seen: "", title: "", repo: "" };
  st.done["1"] = { updatedAt: "2026-12-18T10:00:00Z", at: "" };
  st.done["2"] = { updatedAt: "2026-12-18T10:00:00Z", at: "" };
  st.done["3"] = { updatedAt: "2026-12-18T10:00:00Z", at: "" };
  st.snoozed["4"] = { until: "2026-12-21T04:00:00Z", at: "" };
  st.snoozed["5"] = { until: "2026-12-21T02:00:00Z", at: "" };
  const items = [item("1"), item("2"), item("3", { updatedAt: "2026-12-19T00:00:00Z" }), item("4"), item("5")];
  const cl = ib.classify(items, [rule({ action: "dim" })], st, NOW);
  assert.deepEqual(
    cl.map((x) => x.bucket),
    ["muted", "done", "dim", "snoozed", "dim"],
  );
});

test("閉じた: GitHub で閉じた・マージ済みは、後でや規則より先に「閉じた」へ。黙・済は先。状態の分からないものは出す", () => {
  const st = ib.emptyState();
  st.muted["1"] = { at: "", seen: "", title: "", repo: "" };
  st.done["2"] = { updatedAt: "2026-12-18T10:00:00Z", at: "" };
  st.snoozed["4"] = { until: "2026-12-21T04:00:00Z", at: "" };
  const items = [
    item("1", { state: "closed" }),
    item("2", { state: "merged" }),
    item("3", { state: "merged", subjectType: "PullRequest" }),
    item("4", { state: "closed" }),
    item("5", { state: "open" }),
    item("6"),
    item("7", { state: "closed", reason: "author" }),
  ];
  const cl = ib.classify(items, [rule({ reason: ["author"], action: "hide" })], st, NOW);
  assert.deepEqual(
    cl.map((x) => x.bucket),
    ["muted", "done", "closed", "closed", "show", "show", "closed"],
  );
  // タブの数・状態タブの札には数えない
  assert.equal(ib.tabCount(items, [], ib.emptyState(), NOW), 2);
});

test("状態の札: マージ済・取り下げ・見送り・重複・閉じた。開いているもの・分からないものは無し", () => {
  const tag = (o: Record<string, unknown>) => ib.stateTag(item("1", o))?.label ?? null;
  assert.equal(tag({ state: "merged", subjectType: "PullRequest" }), "⇄ マージ済");
  assert.equal(tag({ state: "closed", subjectType: "PullRequest" }), "⊘ 取り下げ");
  assert.equal(tag({ state: "closed", stateReason: "not_planned" }), "⊘ 見送り");
  assert.equal(tag({ state: "closed", stateReason: "duplicate" }), "⊘ 重複");
  assert.equal(tag({ state: "closed", stateReason: "completed" }), "✓ 閉じた");
  assert.equal(tag({ state: "closed" }), "✓ 閉じた");
  assert.equal(tag({ state: "open" }), null);
  assert.equal(tag({}), null);
});

test("タブの数は、出すになった未読だけ", () => {
  const items = [item("1"), item("2", { unread: false }), item("3", { reason: "author" })];
  assert.equal(ib.tabCount(items, [rule({ reason: ["author"] })], ib.emptyState(), NOW), 1);
});

test("刈り込み: 済・後では一覧から消えたら捨て、黙は 90 日覚える", () => {
  const st = ib.emptyState();
  st.done["1"] = { updatedAt: "x", at: "" };
  st.done["gone"] = { updatedAt: "x", at: "" };
  st.snoozed["1"] = { until: "2026-12-22T00:00:00Z", at: "" };
  st.snoozed["2"] = { until: "2026-12-20T00:00:00Z", at: "" };
  st.muted["1"] = { at: "a", seen: "2026-01-01T00:00:00Z", title: "t", repo: "o/r" };
  st.muted["recent"] = { at: "a", seen: "2026-12-01T00:00:00Z", title: "t", repo: "o/r" };
  st.muted["old"] = { at: "a", seen: "2026-09-01T00:00:00Z", title: "t", repo: "o/r" };
  const out = ib.pruneState(st, [item("1"), item("2")], NOW);
  assert.deepEqual(Object.keys(out.done), ["1"]);
  assert.deepEqual(Object.keys(out.snoozed), ["1"]);
  assert.deepEqual(Object.keys(out.muted).sort(), ["1", "recent"]);
  assert.equal(out.muted["1"].seen, new Date(NOW).toISOString());
  assert.ok(ib.stateChanged(st, out));
  assert.ok(!ib.stateChanged(out, ib.pruneState(out, [item("1"), item("2")], NOW)));
});

test("読んだ状態の形が違うものは捨てる", () => {
  assert.deepEqual(ib.normalizeState(null), ib.emptyState());
  const s = ib.normalizeState({ done: { a: { updatedAt: "u", at: "t" }, b: { x: 1 } }, snoozed: { c: { until: "z" } }, muted: { d: { at: "t" } } });
  assert.deepEqual(Object.keys(s.done), ["a"]);
  assert.equal(s.snoozed.c.until, "z");
  assert.equal(s.muted.d.seen, "t");
});

test("行から規則を作る: リポジトリの広さを選ぶ", () => {
  const it = item("1", { repo: "lancardcomdev/e-shiirecho", reason: "author", subjectType: "PullRequest" });
  assert.equal(ib.ruleFromItem(it, "repo", "dim").repo, "lancardcomdev/e-shiirecho");
  assert.equal(ib.ruleFromItem(it, "owner", "dim").repo, "lancardcomdev/*");
  const all = ib.ruleFromItem(it, "all", "hide");
  assert.equal(all.repo, "");
  assert.deepEqual([all.reason, all.type, all.action], [["author"], ["PullRequest"], "hide"]);
  assert.equal(ib.describeRule(all), "全リポジトリ / 自分 / PR → 隠す");
});

test("後での期限: 3 時間・明朝 (次の 9:00)・来週 (次の月曜 9:00)", () => {
  const at = (s: string) => new Date(s); // 手元の時刻として読む
  assert.equal(ib.snoozeUntil("3h", at("2026-12-21T10:00:00")).getTime(), at("2026-12-21T13:00:00").getTime());
  assert.equal(ib.snoozeUntil("morning", at("2026-12-21T08:00:00")).getTime(), at("2026-12-21T09:00:00").getTime());
  assert.equal(ib.snoozeUntil("morning", at("2026-12-21T10:00:00")).getTime(), at("2026-12-22T09:00:00").getTime());
  // 2026-12-21 は月曜 → 次の月曜は 12-28
  assert.equal(ib.snoozeUntil("week", at("2026-12-21T10:00:00")).getTime(), at("2026-12-28T09:00:00").getTime());
  assert.equal(ib.snoozeUntil("week", at("2026-12-24T10:00:00")).getTime(), at("2026-12-28T09:00:00").getTime());
});

// ---- 手元のリポジトリとの対応・Claude へ渡す ----

const proj = (path: string, keys: string[], over: Record<string, unknown> = {}): any => ({
  path,
  missing: false,
  local: { remotes: keys.map((key) => ({ key })) },
  remotes: [],
  lastClaudeAt: null,
  lastActivity: null,
  ...over,
});

test("照合キーは host/owner/name の小文字", () => {
  assert.equal(ib.repoKeyOf({ repoUrl: "https://github.com/LancardComDev/E-Shiirecho", repo: "x/y" }), "github.com/lancardcomdev/e-shiirecho");
  assert.equal(ib.repoKeyOf({ repoUrl: "https://ghe.example.com:8443/o/r/", repo: "o/r" }), "ghe.example.com/o/r");
  assert.equal(ib.repoKeyOf({ repoUrl: "", repo: "O/R" }), "github.com/o/r");
});

test("手元のフォルダ: remote のキーで当て、Claude を最後に使った順。フォルダの無いもの・未クローンは除く", () => {
  const it = item("1", { repoUrl: "https://github.com/o/r", repo: "o/r" });
  const ps = [
    proj("C:/a", ["github.com/o/r"], { lastClaudeAt: 1, lastActivity: 9 }),
    proj("C:/b", ["github.com/o/r"], { lastClaudeAt: 5 }),
    proj("C:/c", ["github.com/o/other"], { lastClaudeAt: 9 }),
    proj("C:/d", ["github.com/o/r"], { missing: true, lastClaudeAt: 9 }),
    { ...proj("", []), path: null, local: null, remotes: [{ key: "github.com/o/r" }] },
    proj("C:/e", [], { remotes: [{ key: "GitHub.com/O/R" }] }),
  ];
  assert.deepEqual(
    ib.localFolders(it, ps).map((p) => p.path),
    ["C:/b", "C:/a", "C:/e"],
  );
});

test("指示: 雛形に URL などを入れる。件名は入れない。既定の雛形は端末に渡せる", () => {
  const it = item("7", { webUrl: "https://github.com/o/r-x.y_z/pull/7", subjectType: "PullRequest", reason: "review_requested", repo: "o/r-x.y_z", title: 'evil" & calc' });
  const p = ib.renderPrompt("", it);
  assert.ok(p.startsWith("https://github.com/o/r-x.y_z/pull/7 を gh で読んで"));
  assert.ok(!p.includes("evil"));
  assert.equal(ib.promptProblem(p), null);
  assert.equal(ib.renderPrompt("{type} {reason} {repo} {url}", it), "PR 依頼 o/r-x.y_z https://github.com/o/r-x.y_z/pull/7");
});

test("指示に使えない文字 (Rust の safe_prompt と同じ決まり)", () => {
  // Rust の launch::safe_prompt_tests::SAMPLE と同じ文
  assert.equal(
    ib.promptProblem(
      "https://github.com/o/r-x.y_z/issues/12 を gh で読んで、内容と、このリポジトリで何をすればよいかをまとめて。変更を始める前に方針を確かめさせて。 a,b c#d e?f 「g」",
    ),
    null,
  );
  for (const bad of ['a"b', "a'b", "100%", "a!b", "a^b", "a&b", "a|b", "a<b", "a>b", "a;b", "$HOME", "a`b", "a\\b", "a(b)", "a\nb", "a\tb", "a=b", "a*b", "＂", "％", "Ａ", "  "]) {
    assert.notEqual(ib.promptProblem(bad), null, bad);
  }
  assert.notEqual(ib.promptProblem("a".repeat(1001)), null);
});

test("プロジェクトの札の数: 新着 (出す) の未読をリポジトリごとに", () => {
  const items = [
    item("1", { repoUrl: "https://github.com/o/r" }),
    item("2", { repoUrl: "https://github.com/o/r", unread: false }),
    item("3", { repoUrl: "https://github.com/o/r", reason: "author" }),
    item("4", { repoUrl: "https://github.com/o/s" }),
  ];
  const cl = ib.classify(items, [rule({ reason: ["author"], action: "dim" })], ib.emptyState(), NOW);
  assert.deepEqual([...ib.showCountByRepoKey(cl)], [
    ["github.com/o/r", 1],
    ["github.com/o/s", 1],
  ]);
});
