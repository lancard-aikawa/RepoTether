// 新着タブ (GitHub の通知) の並べ方・絞り込み・言葉。画面に依存しない純粋な関数だけを置く (tests/inbox.test.mts)。
// 設計は docs/inbox-design.md

import type { Inbox, InboxAction, InboxItem, InboxRule } from "./types";

/** reason の表示 (単語 1 つ)。知らないものは原文のまま */
const REASONS: Record<string, string> = {
  assign: "担当",
  mention: "言及",
  team_mention: "言及",
  review_requested: "依頼",
  author: "自分",
  comment: "返信",
  ci_activity: "CI",
  state_change: "変化",
  manual: "購読",
  subscribed: "購読",
  security_alert: "警告",
  invitation: "招待",
  approval_requested: "承認",
  member_feature_requested: "要望",
  security_advisory_credit: "謝辞",
};

export function reasonLabel(reason: string): string {
  return REASONS[reason] ?? reason;
}

/** reason の説明 (tooltip) */
const REASON_TIPS: Record<string, string> = {
  assign: "担当に割り当てられた",
  mention: "自分が言及された",
  team_mention: "自分のチームが言及された",
  review_requested: "レビューを頼まれた",
  author: "自分が作ったもの",
  comment: "自分が書き込んだスレッドに返信があった",
  ci_activity: "自分が動かした CI が終わった",
  state_change: "自分が開け閉めしたもの",
  manual: "手で購読した",
  subscribed: "watch しているリポジトリ",
  security_alert: "脆弱性の警告",
};

export function reasonTip(reason: string): string {
  return REASON_TIPS[reason] ?? reason;
}

/** 種類の絞り込みの区分 */
export type KindFilter = "all" | "issue" | "pr" | "other";

export function kindOf(subjectType: string): Exclude<KindFilter, "all"> {
  if (subjectType === "Issue") return "issue";
  if (subjectType === "PullRequest") return "pr";
  return "other";
}

const TYPES: Record<string, string> = {
  Issue: "Issue",
  PullRequest: "PR",
  CheckSuite: "CI",
  Release: "リリース",
  Discussion: "議論",
  Commit: "コミット",
  RepositoryVulnerabilityAlert: "脆弱性",
  RepositoryDependabotAlertsThread: "Dependabot",
};

export function typeLabel(subjectType: string): string {
  return TYPES[subjectType] ?? subjectType;
}

/** Issue / PR の番号 (web の URL の末尾から)。無ければ null */
export function numberOf(item: Pick<InboxItem, "webUrl">): number | null {
  const m = /\/(?:issues|pull)\/(\d+)(?:[/?#]|$)/.exec(item.webUrl);
  return m ? Number(m[1]) : null;
}

/** owner/name の name */
export function repoName(repo: string): string {
  const i = repo.indexOf("/");
  return i < 0 ? repo : repo.slice(i + 1);
}

/** 全アカウントの通知を 1 つに並べる。未読が先、その中は更新の新しい順 */
export function allItems(inbox: Inbox | null): InboxItem[] {
  if (!inbox) return [];
  // 同じ通知が 2 度入っていることがある (取る途中で新しい通知が来て、ページの境目がずれる)。
  // 一覧は「アカウント:ID」を鍵に並べるので、重なると Svelte が例外を投げる。先に出た方 (新しいページ) を残す
  const seen = new Set<string>();
  const items = inbox.accounts.flatMap((a) => a.items).filter((x) => {
    const k = x.accountId + ":" + x.id;
    if (seen.has(k)) return false;
    seen.add(k);
    return true;
  });
  return items.sort((a, b) => Number(b.unread) - Number(a.unread) || Date.parse(b.updatedAt) - Date.parse(a.updatedAt));
}

export interface ViewFilter {
  /** owner/name。空なら全部 */
  repo: string;
  /** reason。空なら全部 */
  reason: string;
  kind: KindFilter;
}

export const NO_FILTER: ViewFilter = { repo: "", reason: "", kind: "all" };

export function applyFilter(items: InboxItem[], f: ViewFilter): InboxItem[] {
  return items.filter(
    (it) => (!f.repo || it.repo === f.repo) && (!f.reason || it.reason === f.reason) && (f.kind === "all" || kindOf(it.subjectType) === f.kind),
  );
}

/** 選択肢と件数 (件数の多い順、同じなら名前順) */
export function countBy(items: InboxItem[], key: (it: InboxItem) => string): { value: string; count: number }[] {
  const m = new Map<string, number>();
  for (const it of items) m.set(key(it), (m.get(key(it)) ?? 0) + 1);
  return [...m].map(([value, count]) => ({ value, count })).sort((a, b) => b.count - a.count || a.value.localeCompare(b.value));
}

/**
 * 定期の取得の時期か。どれかのアカウントが、前回から設定の間隔と X-Poll-Interval の長い方を過ぎていれば真。
 * まだ一度も取っていない (アカウントが無い) なら真。間隔が 0 なら定期には取らない
 */
export function inboxDue(inbox: Inbox | null, intervalMin: number, now: number): boolean {
  if (intervalMin <= 0) return false;
  if (!inbox || inbox.accounts.length === 0) return true;
  return inbox.accounts.some((a) => {
    if (!a.fetchedAt) return true;
    const wait = Math.max(intervalMin * 60, a.pollInterval ?? 0) * 1000;
    return now - Date.parse(a.fetchedAt) >= wait;
  });
}

/** 新着を取るアカウントがあるか (有効な GitHub のアカウントのうち、新着を切っていないもの) */
export function hasInboxAccounts(cfg: { accounts: { id: string; kind: string; enabled: boolean }[]; inbox?: { accountsOff: string[] } } | null): boolean {
  if (!cfg) return false;
  const off = cfg.inbox?.accountsOff ?? [];
  return cfg.accounts.some((a) => a.enabled && a.kind === "github" && !off.includes(a.id));
}

// ---- 取捨選択 (設計 §4) ----

/** 一覧での行き先。show / dim / hide は規則で、snoozed / done / muted は 1 件ずつの操作で、closed は GitHub の状態で決まる */
export type Bucket = "show" | "dim" | "hide" | "snoozed" | "done" | "muted" | "closed";

export const BUCKET_LABEL: Record<Bucket, string> = {
  show: "新着",
  dim: "薄く",
  hide: "隠す",
  snoozed: "後で",
  done: "済",
  muted: "黙",
  closed: "閉じた",
};

/** Issue / PR がもう終わっているか (閉じた・マージ済み)。状態が分からないものは終わっていない扱い (新着に出す) */
export function isClosed(it: Pick<InboxItem, "state">): boolean {
  return it.state === "closed" || it.state === "merged";
}

/** 行に出す状態の札。開いているもの・分からないものは null (札を付けない) */
export function stateTag(it: Pick<InboxItem, "state" | "stateReason" | "subjectType">): { label: string; tip: string } | null {
  if (it.state === "merged") return { label: "⇄ マージ済", tip: "この PR はマージされています" };
  if (it.state !== "closed") return null;
  if (it.subjectType === "PullRequest") return { label: "⊘ 取り下げ", tip: "この PR はマージされずに閉じられています" };
  if (it.stateReason === "not_planned") return { label: "⊘ 見送り", tip: "この Issue は「対応しない」で閉じられています" };
  if (it.stateReason === "duplicate") return { label: "⊘ 重複", tip: "この Issue は重複として閉じられています" };
  return { label: "✓ 閉じた", tip: "この Issue は閉じられています" };
}

/** 手元の状態 (キャッシュのフォルダの inbox-state.json)。GitHub には書かない */
export interface InboxState {
  version: 1;
  /** 済: そのときの updatedAt。updatedAt が進めば (新しい動きがあれば) 戻ってくる */
  done: Record<string, { updatedAt: string; at: string }>;
  /** 後で: until まで隠す */
  snoozed: Record<string, { until: string; at: string }>;
  /** 黙: 今後も出さない。seen は最後に一覧で見かけた時刻 (90 日見かけなければ捨てる) */
  muted: Record<string, { at: string; seen: string; title: string; repo: string }>;
}

export function emptyState(): InboxState {
  return { version: 1, done: {}, snoozed: {}, muted: {} };
}

/** 読んだものを InboxState にする。形が違うものは捨てる */
export function normalizeState(v: unknown): InboxState {
  const s = emptyState();
  if (!v || typeof v !== "object") return s;
  const o = v as Record<string, unknown>;
  const rec = (x: unknown) => (x && typeof x === "object" ? (x as Record<string, any>) : {});
  for (const [id, e] of Object.entries(rec(o.done))) if (typeof e?.updatedAt === "string") s.done[id] = { updatedAt: e.updatedAt, at: String(e.at ?? "") };
  for (const [id, e] of Object.entries(rec(o.snoozed))) if (typeof e?.until === "string") s.snoozed[id] = { until: e.until, at: String(e.at ?? "") };
  for (const [id, e] of Object.entries(rec(o.muted)))
    if (e && typeof e === "object") s.muted[id] = { at: String(e.at ?? ""), seen: String(e.seen ?? e.at ?? ""), title: String(e.title ?? ""), repo: String(e.repo ?? "") };
  return s;
}

const MUTE_KEEP_MS = 90 * 24 * 3600 * 1000;

/**
 * 要らなくなった状態を捨てる。済・後では一覧から消えたもの (GitHub で既読になったもの) を捨てる。
 * 黙は、スレッドに新しい動きがあると未読で戻ってくるので、一覧から消えても 90 日は覚えておく
 */
export function pruneState(state: InboxState, items: InboxItem[], now: number): InboxState {
  const ids = new Set(items.map((x) => x.id));
  const nowIso = new Date(now).toISOString();
  const out = emptyState();
  for (const [id, e] of Object.entries(state.done)) if (ids.has(id)) out.done[id] = e;
  for (const [id, e] of Object.entries(state.snoozed)) if (ids.has(id) && Date.parse(e.until) > now) out.snoozed[id] = e;
  for (const [id, e] of Object.entries(state.muted)) {
    if (ids.has(id)) out.muted[id] = { ...e, seen: nowIso };
    else if (now - (Date.parse(e.seen) || 0) < MUTE_KEEP_MS) out.muted[id] = e;
  }
  return out;
}

function sameState(a: InboxState, b: InboxState): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/** 刈り込みで変わったか (変わったときだけ書く) */
export function stateChanged(before: InboxState, after: InboxState): boolean {
  return !sameState(before, after);
}

/** glob (* だけ) を正規表現にする。大文字小文字は区別しない */
export function globToRegExp(glob: string): RegExp {
  const body = glob
    .trim()
    .split("*")
    .map((p) => p.replace(/[.+?^${}()|[\]\\]/g, "\\$&"))
    .join(".*");
  return new RegExp(`^${body}$`, "i");
}

export interface CompiledRule {
  rule: InboxRule;
  /** 件名の正規表現が書けていないときの理由。この規則はどれにも合わない */
  error: string | null;
  test: (it: InboxItem) => boolean;
}

export function compileRule(rule: InboxRule): CompiledRule {
  let title: RegExp | null = null;
  let error: string | null = null;
  if (rule.title.trim()) {
    try {
      title = new RegExp(rule.title, "i");
    } catch (e) {
      error = `件名の正規表現が読めません: ${e instanceof Error ? e.message : String(e)}`;
    }
  }
  const repo = rule.repo.trim() ? globToRegExp(rule.repo) : null;
  const test = (it: InboxItem) =>
    !error &&
    (!repo || repo.test(it.repo)) &&
    (!rule.reason.length || rule.reason.includes(it.reason)) &&
    (!rule.type.length || rule.type.includes(it.subjectType)) &&
    (!title || title.test(it.title));
  return { rule, error, test };
}

export interface Classified {
  item: InboxItem;
  bucket: Bucket;
  /** 規則で決まったなら、その規則の番号 (0 始まり)。どれにも合わずに出したもの・1 件ずつの操作で決まったものは null */
  rule: number | null;
}

/**
 * 1 件ずつの行き先を決める。
 * 順番: 黙 > 済 (その後に動きが無いもの) > 閉じた (GitHub で閉じた・マージ済み) > 後で (期限の前) > 規則 (最初に合ったもの) > 出す
 */
export function classify(items: InboxItem[], rules: InboxRule[], state: InboxState, now: number): Classified[] {
  const compiled = rules.map(compileRule);
  return items.map((item) => {
    if (state.muted[item.id]) return { item, bucket: "muted", rule: null };
    const d = state.done[item.id];
    if (d && Date.parse(item.updatedAt) <= Date.parse(d.updatedAt)) return { item, bucket: "done", rule: null };
    if (isClosed(item)) return { item, bucket: "closed", rule: null };
    const s = state.snoozed[item.id];
    if (s && Date.parse(s.until) > now) return { item, bucket: "snoozed", rule: null };
    const i = compiled.findIndex((c) => c.test(item));
    if (i < 0) return { item, bucket: "show", rule: null };
    return { item, bucket: compiled[i].rule.action, rule: i };
  });
}

export function bucketCounts(cl: Classified[]): Record<Bucket, number> {
  const c: Record<Bucket, number> = { show: 0, dim: 0, hide: 0, snoozed: 0, done: 0, muted: 0, closed: 0 };
  for (const x of cl) c[x.bucket]++;
  return c;
}

/** タブに出す数: 規則で「出す」になった未読 */
export function tabCount(items: InboxItem[], rules: InboxRule[], state: InboxState, now: number): number {
  return classify(items, rules, state, now).filter((x) => x.bucket === "show" && x.item.unread).length;
}

export type RuleScope = "repo" | "owner" | "all";

/** 行から規則を作る: その行の reason・種類を入れ、リポジトリは選んだ広さにする */
export function ruleFromItem(it: InboxItem, scope: RuleScope, action: InboxAction): InboxRule {
  const owner = it.repo.split("/")[0];
  return {
    repo: scope === "repo" ? it.repo : scope === "owner" ? `${owner}/*` : "",
    reason: [it.reason],
    type: [it.subjectType],
    title: "",
    action,
    note: "",
  };
}

export const ACTION_LABEL: Record<InboxAction, string> = { show: "出す", dim: "薄く", hide: "隠す" };

/** 規則を 1 行の文にする (tooltip・規則の一覧) */
export function describeRule(r: InboxRule): string {
  const parts = [
    r.repo.trim() ? r.repo.trim() : "全リポジトリ",
    r.reason.length ? r.reason.map(reasonLabel).join("・") : "理由すべて",
    r.type.length ? r.type.map(typeLabel).join("・") : "種類すべて",
  ];
  if (r.title.trim()) parts.push(`件名 /${r.title.trim()}/`);
  return `${parts.join(" / ")} → ${ACTION_LABEL[r.action] ?? r.action}`;
}

export type SnoozeKind = "3h" | "morning" | "week";

export const SNOOZE_LABEL: Record<SnoozeKind, string> = { "3h": "3 時間", morning: "明朝", week: "来週" };

/** 後での期限 (手元の時刻で)。明朝 = 次の 9:00、来週 = 次の月曜 9:00 */
export function snoozeUntil(kind: SnoozeKind, now: Date): Date {
  if (kind === "3h") return new Date(now.getTime() + 3 * 3600 * 1000);
  const d = new Date(now);
  d.setHours(9, 0, 0, 0);
  if (kind === "morning") {
    if (d.getTime() <= now.getTime()) d.setDate(d.getDate() + 1);
    return d;
  }
  // 来週: 次の月曜 (今日が月曜なら 7 日後)
  const add = ((8 - d.getDay()) % 7) || 7;
  d.setDate(d.getDate() + add);
  return d;
}

// ---- 手元のリポジトリとの対応・Claude へ渡す (設計 §5・§6) ----

/** 通知のリポジトリの照合キー (host/owner/name の小文字)。Rust の util::remote_key と同じ形 */
export function repoKeyOf(it: Pick<InboxItem, "repoUrl" | "repo">): string {
  const m = /^[a-z][a-z0-9+.-]*:\/\/(?:[^@/]+@)?([^/:]+)(?::\d+)?\/(.+?)\/?$/i.exec(it.repoUrl.trim());
  if (!m) return `github.com/${it.repo}`.toLowerCase();
  const segs = m[2].replace(/\.git$/, "").split("/").filter(Boolean);
  return `${m[1]}/${segs.slice(-2).join("/")}`.toLowerCase();
}

/** 照合に要るプロジェクトの形 (derive.ts の Project の一部) */
export interface ProjectLike {
  path: string | null;
  missing: boolean;
  local: { remotes: { key: string | null }[] } | null;
  remotes: { key: string }[];
  lastClaudeAt: number | null;
  lastActivity: number | null;
}

/** プロジェクトが指すリポジトリのキー (ローカルの remote と、照合済みのリモート) */
export function projectKeys(p: ProjectLike): string[] {
  const keys = new Set<string>();
  for (const r of p.local?.remotes ?? []) if (r.key) keys.add(r.key.toLowerCase());
  for (const r of p.remotes) keys.add(r.key.toLowerCase());
  return [...keys];
}

/**
 * 通知のリポジトリが手元にあるフォルダ。いくつもあれば (worktree など) Claude を最後に使った順、次に作業の新しい順。
 * フォルダが無いものは除く
 */
export function localFolders<P extends ProjectLike>(it: InboxItem, projects: P[]): P[] {
  const key = repoKeyOf(it);
  return projects
    .filter((p) => p.local && p.path && !p.missing && projectKeys(p).includes(key))
    .sort((a, b) => (b.lastClaudeAt ?? 0) - (a.lastClaudeAt ?? 0) || (b.lastActivity ?? 0) - (a.lastActivity ?? 0));
}

export const DEFAULT_PROMPT = "{url} を gh で読んで、内容と、このリポジトリで何をすればよいかをまとめて。変更を始める前に方針を確かめさせて。";

/** 雛形に通知の中身を入れる。件名・本文は入れない (他人が書いた文なので。Claude が gh で読む) */
export function renderPrompt(template: string, it: InboxItem): string {
  const t = template.trim() || DEFAULT_PROMPT;
  return t
    .replaceAll("{url}", it.webUrl)
    .replaceAll("{type}", typeLabel(it.subjectType))
    .replaceAll("{reason}", reasonLabel(it.reason))
    .replaceAll("{repo}", it.repo);
}

/**
 * 端末に渡せない文字があれば、その文字を返す (無ければ null)。Rust の launch::safe_prompt と同じ決まり。
 * 最後に確かめるのはバックエンド。ここは設定の画面で先に知らせるため
 */
export function promptProblem(p: string): string | null {
  if (!p.trim()) return "指示が空です";
  if ([...p].length > 1000) return "指示が長すぎます (1000 文字まで)";
  for (const c of p) {
    const cp = c.codePointAt(0)!;
    if (cp >= 0xff00 && cp <= 0xffef) return `使えない文字があります: ${c}`;
    const ascii = cp < 0x80;
    const ok =
      (ascii && /[A-Za-z0-9 .,:/\-#_?]/.test(c)) || (!ascii && (/[\p{L}\p{N}]/u.test(c) || "、。「」『』・".includes(c)));
    if (!ok) return `使えない文字があります: ${JSON.stringify(c)} (文字・数字・空白と . , : / - # _ ? だけ)`;
  }
  return null;
}

/** プロジェクトごとの、新着 (規則で「出す」の未読) の数。キーは projectKeys と同じ */
export function showCountByRepoKey(cl: Classified[]): Map<string, number> {
  const m = new Map<string, number>();
  for (const c of cl) {
    if (c.bucket !== "show" || !c.item.unread) continue;
    const k = repoKeyOf(c.item);
    m.set(k, (m.get(k) ?? 0) + 1);
  }
  return m;
}
