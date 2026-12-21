// アプリ全体の状態。設定・取り込み結果・更新中の表示。

import * as api from "./api";
import type { Assessed, Config, Inbox, InboxItem, Link, LockwatchStatus, Session, Snapshot, ToolsReport, VulnReport } from "./types";
import * as tags_ from "./tags";
import * as inboxLib from "./inbox";

export const app = $state({
  config: null as Config | null,
  snapshot: null as Snapshot | null,
  busy: false,
  progress: "",
  error: "",
  toast: "",
  /** トーストに付けるボタン (元に戻す など) */
  toastAction: null as { label: string; run: () => void } | null,
  /** 全文を開いているセッション */
  openSession: null as Session | null,
  /** 状態タブのフォルダ表示で選んでいる階層。あれば「更新」はその下だけを読み直す */
  focusFolder: null as { path: string; label: string } | null,
  /** LockWatch の結果 (脆弱性)。LockWatch を使わない設定なら configured: false */
  vulns: null as VulnReport | null,
  /** Offstage の印 (git の外の手元のファイル)。exe が null なら Offstage は無い。まだ読んでいなければ null */
  offstage: null as api.OffstageStatus | null,
  /** LockWatch が使える状態か (osv-scanner・定期実行など)。脆弱性タブの案内に使う。まだ確かめていなければ null */
  lockwatchStatus: null as LockwatchStatus | null,
  /** ToolKeeper の結果 (PC に入れた道具の版)。ToolKeeper を使わない設定なら configured: false。まだ読んでいなければ null */
  tools: null as ToolsReport | null,
  /** pull しているリポジトリのパス。このあいだは更新 (自動も) をしない */
  pulling: null as string | null,
  /** 最後の pull の結果 (リポジトリのパスごとに、詳細パネルの「リポジトリ」タブに出す) */
  pullResult: null as { path: string; ok: boolean; text: string } | null,
  /** 状態タブで開くプロジェクト (ほかのタブから飛ぶとき)。状態タブが受け取ったら null に戻す */
  jumpTo: null as string | null,
  /** 「影響を調べる」(LockWatch の assess) を動かしているリポジトリ (LocalRepo.id)。画面を移っても続く */
  assessing: [] as string[],
  /** 前回の「影響を調べる」の HTML (LocalRepo.id ごと)。まだ聞いていなければ無い */
  assessed: {} as Record<string, Assessed>,
  /** 最後に失敗したときの理由 (LocalRepo.id ごと) */
  assessError: {} as Record<string, string>,
  /** 新着 (GitHub の通知)。まだ読んでいなければ null */
  inbox: null as Inbox | null,
  /** 新着を取りに行っている最中 */
  inboxBusy: false,
  /** 新着の手元の状態 (済・後で・黙) */
  inboxState: inboxLib.emptyState() as inboxLib.InboxState,
  /** 新着タブを開いたときに絞り込むリポジトリ (owner/name)。状態タブの「新着」から。新着タブが受け取ったら null に戻す */
  inboxFocusRepo: null as string | null,
});

/** 画面の好み (その端末だけ)。失われても困らないものだけ置く */
export const prefs = $state({
  tab: "state" as Tab,
  includeAutomated: false,
  /** 履歴タブの範囲 ("" / "tag:<タグ>" / "folder:<小文字のパス>" / "project:<key>")。src/lib/scope.ts */
  historyScope: "",
  /** 状態タブの分類: なし / フォルダ / タグ */
  stateGroup: "none" as StateGroup,
  /** 状態タブの見せ方: 一覧 / エクスプローラ (左に木、右に表) / セル (大きいアイコンを並べる) */
  stateLayout: "list" as StateLayout,
  /** ツリーで畳んでいるノード ("folder:<id>" / "tag:<id>"。エクスプローラの木は "explorer-folder:<id>" など) */
  collapsed: [] as string[],
  /** エクスプローラ表示で開いている階層 (木のノードの ID。"" はすべて) */
  explorerNode: "",
  /** エクスプローラ表示で、下の階層のプロジェクトもまとめて出す */
  explorerDeep: false,
  /** 詳細パネルで最後に開いたタブ */
  detailTab: "summary" as DetailTab,
  /** 日報の表示: 編集 / 並べて表示 / プレビュー */
  reportView: "split" as ReportViewMode,
  /** 未クローンのフォーク・アーカイブを状態タブで隠す */
  hideForkArchived: false,
  /** フォルダがもう無いもの (消した worktree など) を状態タブで隠す */
  hideMissing: true,
  /** 自動更新の間隔 (分)。0 はしない。ローカル = リポジトリ・コミット・セッション、リモート = GitHub / Gogs の一覧 */
  autoLocalMin: 15,
  autoRemoteMin: 60,
  /** 自動更新 (と起動時) に git から読み直すのは、最近この日数に作業したものだけ。0 はすべて */
  autoActiveDays: 90,
  /** リモートを更新するとき、各リポジトリで git fetch もする (既定はしない) */
  fetchOnRemote: false,
  /** テーマ: OS に合わせる / ライト / ダーク */
  theme: "system" as Theme,
  /** 開く端末 (空なら自動: Windows Terminal、無ければ PowerShell) */
  terminal: "",
  /** 一覧の密度: 標準 / コンパクト (行を詰め、Claude の一行要約を省く) */
  density: "normal" as "normal" | "compact",
  /** 設定で最後に開いたタブ */
  settingsTab: "roots" as "roots" | "authors" | "accounts" | "inbox" | "claude" | "tools" | "display" | "hidden" | "errors",
  /** 脆弱性で隠すもの (深刻度 low など、知らせの種類 unmaintained など)。一覧の印にも効く */
  vulnHide: [] as string[],
});

export type ReportViewMode = "edit" | "split" | "preview";

export type DetailTab = "summary" | "git" | "commits" | "claude" | "vulns" | "readme";

export type StateGroup = "none" | "folder" | "tag";
export type StateLayout = "list" | "explorer" | "cells";
export type Theme = "system" | "light" | "dark";

/** テーマと密度を画面に当てる (テーマはウィンドウのタイトルバーにも)。system なら OS の設定に任せる */
export function applyTheme() {
  document.documentElement.dataset.density = prefs.density;
  const t = prefs.theme;
  if (t === "system") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = t;
  api.setWindowTheme(t === "system" ? null : t).catch(() => {
    // タイトルバーの色が変わらないだけなので、失敗しても続ける
  });
}

export type Tab = "state" | "inbox" | "history" | "report" | "vulns" | "tools" | "graph" | "settings";

/** 状態タブでそのプロジェクトの詳細パネルを開く (脆弱性タブなどから) */
export function openProject(key: string, detailTab?: DetailTab) {
  if (detailTab) prefs.detailTab = detailTab;
  prefs.tab = "state";
  app.jumpTo = key;
  savePrefs();
}

const PREFS_KEY = "repotether.prefs";

function loadPrefs() {
  try {
    const raw = localStorage.getItem(PREFS_KEY);
    if (!raw) return;
    const saved = JSON.parse(raw);
    // 0.2.0 までの表示形式 (時系列 / フォルダ / タグ) を分類に読み替える
    if (typeof saved.stateView === "string" && saved.stateGroup == null) {
      saved.stateGroup = saved.stateView === "time" ? "none" : saved.stateView;
    }
    delete saved.stateView;
    Object.assign(prefs, saved);
  } catch {
    // 読めなければ既定値のまま
  }
}

export function savePrefs() {
  try {
    localStorage.setItem(PREFS_KEY, JSON.stringify(prefs));
  } catch {
    // 保存できなくても動作には影響しない
  }
}

let toastTimer: ReturnType<typeof setTimeout> | undefined;

export function toast(msg: string, action?: { label: string; run: () => void }) {
  app.toast = msg;
  app.toastAction = action ?? null;
  clearTimeout(toastTimer);
  // ボタン付きは押す時間を見て長めに出す
  toastTimer = setTimeout(() => ((app.toast = ""), (app.toastAction = null)), action ? 8000 : 4000);
}

/** 設定を prev に戻せるボタン付きのトースト (タグの操作の取り消し用) */
export function toastUndo(msg: string, prev: Config | undefined) {
  if (!prev) return toast(msg);
  toast(msg, {
    label: "元に戻す",
    run: async () => {
      try {
        await updateConfig(prev);
        toast("元に戻しました");
      } catch (e) {
        toast(errorText(e));
      }
    },
  });
}

export function errorText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

// ---- Claude ----

/** セッションの会話の全文を開く */
export function openTranscript(s: Session) {
  app.openSession = s;
}

/** セッションを再開する (選んだ端末で claude -r)。fork なら元の会話を残す */
export async function resumeSession(s: Session, fork: boolean) {
  if (!s.cwd) return toast("このセッションのフォルダが分かりません");
  try {
    await api.claudeResume(s.cwd, s.id, fork, prefs.terminal);
    toast(fork ? "分岐して再開しました (端末を見てください)" : "再開しました (端末を見てください)");
  } catch (e) {
    toast(errorText(e));
  }
}

/** そのフォルダで claude を起動する */
export async function openClaude(path: string) {
  try {
    await api.claudeOpen(path, prefs.terminal);
  } catch (e) {
    toast(errorText(e));
  }
}

/** リモートの一覧を取るアカウントがあるか */
export function hasRemoteAccounts(): boolean {
  return !!app.config?.accounts.some((a) => a.enabled);
}

/**
 * 自動更新。前回の更新 (取り込み結果に残る時刻) から間隔が過ぎていれば、裏で読み直す。
 * ウィンドウが見えていないあいだはしない (見えたときに、過ぎていればすぐ更新する)
 */
export function startAutoRefresh(): () => void {
  const check = () => {
    // 新着は手元の読み直しと別に取る (読み直しの最中でも待たない)
    if (!document.hidden && !app.inboxBusy && inboxLib.hasInboxAccounts(app.config)) {
      if (inboxLib.inboxDue(app.inbox, app.config?.inbox?.intervalMin ?? 5, Date.now())) void refreshInbox(false);
    }
    if (app.busy || app.pulling || document.hidden || !app.snapshot) return;
    const now = Date.now();
    const due = (min: number, at: string | null | undefined) =>
      min > 0 && (!at || now - Date.parse(at) >= min * 60000);
    // リモートを取るときはローカルも一緒に読み直すので、先に見る
    if (hasRemoteAccounts() && due(prefs.autoRemoteMin, app.snapshot.remoteFetchedAt)) refresh(true, autoScope());
    else if (due(prefs.autoLocalMin, app.snapshot.generatedAt)) refresh(false, autoScope());
  };
  const timer = setInterval(check, 30000);
  document.addEventListener("visibilitychange", check);
  return () => {
    clearInterval(timer);
    document.removeEventListener("visibilitychange", check);
  };
}

/** 起動時: キャッシュをすぐ表示し、裏でローカルを読み直す */
export async function init() {
  loadPrefs();
  applyTheme();
  await api.onProgress((m) => (app.progress = m));
  try {
    app.config = await api.getConfig();
    app.snapshot = await api.loadSnapshot();
  } catch (e) {
    app.error = errorText(e);
  }
  // 新着: 前回の結果をすぐ出し、間隔が過ぎていれば裏で取り直す。手元の読み直しは待たせない
  void startInbox();
  // 初回 (キャッシュなし) はリモートも取る。前回の結果が無ければ、範囲を絞ってもすべて読む
  await refresh(app.snapshot == null, autoScope());
  // Offstage: 前回の印をすぐ出し、裏で取り込ませて (窓は出ない) 終わったら出し直す。画面の更新は待たせない
  void startOffstage();
}

// ---- 新着 (GitHub の通知) ----

async function startInbox() {
  try {
    app.inboxState = inboxLib.normalizeState(await api.inboxStateGet());
    app.inbox = await api.inboxLoad();
  } catch (e) {
    console.warn("inbox", errorText(e));
  }
  if (inboxLib.hasInboxAccounts(app.config)) await refreshInbox(false);
}

/** 手元の状態を変えて書く。書けなければ知らせる (画面の状態は変えたまま) */
async function writeInboxState(next: inboxLib.InboxState) {
  app.inboxState = next;
  try {
    await api.inboxStateSet($state.snapshot(next));
  } catch (e) {
    toast(`新着の状態を保存できません: ${errorText(e)}`);
  }
}

/** 取り直しがすべて成功したときだけ、要らなくなった状態を捨てる (失敗中は一覧が古いので捨てない) */
async function pruneInboxState() {
  const inbox = app.inbox;
  if (!inbox || !inbox.accounts.length || inbox.accounts.some((a) => a.error)) return;
  const before = $state.snapshot(app.inboxState);
  const after = inboxLib.pruneState(before, inboxLib.allItems(inbox), Date.now());
  if (inboxLib.stateChanged(before, after)) await writeInboxState(after);
}

export type InboxOp = { kind: "done" } | { kind: "snooze"; until: Date } | { kind: "mute" } | { kind: "restore" };

/** 1 件ずつの操作 (済・後で・黙・戻す)。GitHub には書かない。トーストの「元に戻す」で直前に戻せる */
/** 状態タブの行に出す新着の数の元 (リポジトリのキー → 数)。通知・規則・手元の状態が変わったときだけ数え直す */
let showCounts: { inbox: unknown; rules: unknown; state: unknown; map: Map<string, number> } | null = null;

/** そのプロジェクトの新着 (規則で「出す」の未読) の数 */
export function inboxCountOf(p: inboxLib.ProjectLike): number {
  const inbox = app.inbox;
  const rules = app.config?.inbox?.rules ?? [];
  const state = app.inboxState;
  if (!inbox) return 0;
  if (!showCounts || showCounts.inbox !== inbox || showCounts.rules !== rules || showCounts.state !== state) {
    const cl = inboxLib.classify(inboxLib.allItems(inbox), rules, state, Date.now());
    showCounts = { inbox, rules, state, map: inboxLib.showCountByRepoKey(cl) };
  }
  return inboxLib.projectKeys(p).reduce((n, k) => n + (showCounts!.map.get(k) ?? 0), 0);
}

/** 新着タブを、そのプロジェクトのリポジトリで絞って開く */
export function openInboxFor(p: inboxLib.ProjectLike) {
  const keys = inboxLib.projectKeys(p);
  const it = inboxLib.allItems(app.inbox).find((x) => keys.includes(inboxLib.repoKeyOf(x)));
  app.inboxFocusRepo = it?.repo ?? null;
  prefs.tab = "inbox";
  savePrefs();
}

export async function inboxAct(it: InboxItem, op: InboxOp) {
  const prev = $state.snapshot(app.inboxState) as inboxLib.InboxState;
  const next = structuredClone(prev);
  const at = new Date().toISOString();
  delete next.done[it.id];
  delete next.snoozed[it.id];
  delete next.muted[it.id];
  let msg = "";
  if (op.kind === "done") {
    next.done[it.id] = { updatedAt: it.updatedAt, at };
    msg = "済にしました";
  } else if (op.kind === "snooze") {
    next.snoozed[it.id] = { until: op.until.toISOString(), at };
    msg = `${op.until.toLocaleString([], { month: "numeric", day: "numeric", weekday: "short", hour: "2-digit", minute: "2-digit" })} まで後にしました`;
  } else if (op.kind === "mute") {
    next.muted[it.id] = { at, seen: at, title: it.title, repo: it.repo };
    msg = "このスレッドを黙らせました";
  } else {
    msg = "新着に戻しました";
  }
  // GitHub へ書く (設定で入れているときだけ)。GitHub の既読は未読に戻せないので、すぐには書かず、
  // トーストの「元に戻す」が消えるまで待つ。その間に戻されたら書かない。待つ間にアプリを閉じたら書かない (手元は済のまま)
  const cfg = app.config?.inbox;
  const ghOp = op.kind === "done" && cfg?.markReadOnDone ? "read" : op.kind === "mute" && cfg?.ignoreOnMute ? "ignore" : null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  if (ghOp) {
    msg += ghOp === "read" ? "。少し後に GitHub でも既読にします" : "。少し後に GitHub の購読も外します";
    timer = setTimeout(() => void writeGitHub(it, ghOp), INBOX_UNDO_MS);
  }
  await writeInboxState(next);
  toast(msg, {
    label: "元に戻す",
    run: () => {
      clearTimeout(timer);
      void writeInboxState(prev);
    },
  });
}

/** 「元に戻す」が出ている時間 (toast の、操作の付いたものの表示時間と同じ) */
const INBOX_UNDO_MS = 8000;

async function writeGitHub(it: InboxItem, op: "read" | "ignore") {
  try {
    await api.inboxWrite(it.accountId, it.id, op);
  } catch (e) {
    toast(`GitHub に書けませんでした (手元はそのままです): ${errorText(e)}`);
  }
}

/**
 * 新着を取り直す。force は本人が押した「更新」: 間隔を待たず、ETag も付けずに全部を取り直す。
 * アカウントごとの失敗は app.inbox の error に入る (ここでは投げない)
 */
export async function refreshInbox(force: boolean) {
  if (app.inboxBusy) return;
  app.inboxBusy = true;
  try {
    app.inbox = await api.inboxRefresh(force);
    await pruneInboxState();
  } catch (e) {
    if (force) toast(errorText(e));
    else console.warn("inbox", errorText(e));
  } finally {
    app.inboxBusy = false;
  }
}

// ---- Offstage (git の外の手元のファイル) ----

async function startOffstage() {
  try {
    app.offstage = await api.offstageStatus();
    if (app.offstage.exe) app.offstage = await api.offstageRefresh();
  } catch (e) {
    // 印が出ないだけにする (RepoTether の画面は止めない)
    console.warn("offstage", errorText(e));
  }
}

/** そのリポジトリの Offstage の印 (無ければ null)。パスは大文字小文字と区切りの違いを無視して比べる */
export function offstageMarksOf(path: string | null | undefined): api.OffstageMarks | null {
  if (!path || !app.offstage) return null;
  const key = (p: string) => p.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();
  const want = key(path);
  for (const [repo, m] of Object.entries(app.offstage.repos)) {
    if (key(repo) === want) return m;
  }
  return null;
}

/** 自動更新と起動時に読み直す範囲: 最近作業したものだけ (設定で「すべて」にもできる) */
export function autoScope(): api.RefreshScope {
  return prefs.autoActiveDays > 0 ? { kind: "active", days: prefs.autoActiveDays } : { kind: "all" };
}

/** 読み直す。scope を省くと (手動の「更新」) すべてのリポジトリを git から読み直す */
export async function refresh(includeRemote: boolean, scope: api.RefreshScope = { kind: "all" }) {
  // pull の最中は読み直さない (同じリポジトリを同時に触らない)。pull が終わると、そのリポジトリを読み直す
  if (app.busy || app.pulling) return;
  app.busy = true;
  app.error = "";
  app.progress = includeRemote
    ? "リモートも含めて更新しています"
    : scope.kind === "under"
      ? "選んだフォルダの下を更新しています"
      : "更新しています";
  try {
    // fetch はリモートを更新するときだけ (ローカルの読み直しは速さを優先)
    app.snapshot = await api.refresh(includeRemote, includeRemote && prefs.fetchOnRemote, scope);
  } catch (e) {
    app.error = errorText(e);
  } finally {
    app.busy = false;
    app.progress = "";
  }
  // 結果は LockWatch の定期実行で変わるので、更新のたびに読み直す (targets.json も今の一覧にそろう)
  await loadVulns();
  // ToolKeeper の結果も定期実行 (週 1 回) と ToolKeeper の画面で変わるので、同じく読み直す
  await loadTools();
}

// ---- 道具 (ToolKeeper) ----

/** ToolKeeper の結果を読み直す。失敗は結果の error に入る (画面の更新は止めない) */
export async function loadTools() {
  try {
    app.tools = await api.toolkeeperResults();
  } catch (e) {
    app.tools = { configured: true, error: errorText(e), check: null };
  }
}

// ---- pull ----

/**
 * そのリポジトリで git pull --ff-only をする (早送りだけ)。結果は app.pullResult とトーストに出す。
 * 終わったら、失敗しても fetch は済んでいるので、そのリポジトリを読み直す。
 * 画面を切り替えても結果が迷子にならないよう、名前は押したときのものを受け取る
 */
export async function pullRepo(path: string, name: string) {
  if (app.busy || app.pulling) return;
  app.pulling = path;
  app.pullResult = null;
  try {
    const res = await api.pullRepo(path);
    const text =
      res.commits > 0 ? `${res.commits} 件のコミットを取り込みました` : res.before !== res.after ? "取り込みました" : "すでに最新です";
    app.pullResult = { path, ok: true, text };
    toast(`${name}: ${text}`);
  } catch (e) {
    app.pullResult = { path, ok: false, text: errorText(e) };
    toast(`${name}: pull できませんでした (詳細パネルの「リポジトリ」タブに理由があります)`);
  } finally {
    app.pulling = null;
  }
  await refresh(false, { kind: "under", path });
}

// ---- 脆弱性 (LockWatch) ----

/** LockWatch の結果を読み直す。失敗は結果の error に入る (画面の更新は止めない) */
export async function loadVulns() {
  try {
    app.vulns = await api.lockwatchResults();
    // 脆弱性タブの案内 (osv-scanner が無い・定期実行が未登録) に使う。一度確かめれば足りる
    if (app.vulns.configured && !app.vulns.error && !app.lockwatchStatus) void loadLockwatchStatus();
  } catch (e) {
    app.vulns = {
      configured: true,
      error: errorText(e),
      locations: null,
      scannedAt: null,
      osvScanner: null,
      dbDownloadedAt: null,
      byRepo: {},
    };
  }
}

/** 前回の「影響を調べる」の HTML を聞く (Claude は動かさない)。聞けなければ黙って何も出さない */
export async function loadAssessed(repoId: string) {
  try {
    app.assessed[repoId] = await api.lockwatchAssessLast(repoId);
  } catch {
    delete app.assessed[repoId];
  }
}

/** 影響を Claude Code に調べさせて HTML を開く (again)。again が false なら前回の HTML を開くだけ */
export async function runAssess(repoId: string, again: boolean) {
  if (app.assessing.includes(repoId)) return;
  delete app.assessError[repoId];
  if (again) app.assessing.push(repoId);
  try {
    const path = await api.lockwatchAssess(repoId, again);
    if (again) toast(`影響を調べ終わり、ブラウザで開きました: ${path}`);
  } catch (e) {
    app.assessError[repoId] = errorText(e);
  } finally {
    app.assessing = app.assessing.filter((x) => x !== repoId);
    await loadAssessed(repoId);
  }
}

/** LockWatch の状態を確かめ直す (設定の場所)。使わない設定・失敗なら null */
export async function loadLockwatchStatus() {
  if (!app.config?.lockwatchPath?.trim()) {
    app.lockwatchStatus = null;
    return;
  }
  try {
    app.lockwatchStatus = await api.lockwatchStatus();
  } catch {
    // 使えない理由は app.vulns.error に出るので、ここでは黙る
    app.lockwatchStatus = null;
  }
}

/** そのリポジトリだけ照合し直す。終わったら結果を差し替える。fresh ならキャッシュを使わない */
export async function scanVulns(repoId: string, fresh = false) {
  app.vulns = await api.lockwatchScan(repoId, fresh);
}

export async function updateConfig(next: Config, opts: { refresh?: boolean; remote?: boolean } = {}) {
  const lockwatchMoved = (next.lockwatchPath ?? "") !== (app.config?.lockwatchPath ?? "");
  app.config = await api.saveConfig(next);
  // LockWatch の場所が変わったら、状態は次の読み込みで確かめ直す
  if (lockwatchMoved) app.lockwatchStatus = null;
  if (opts.refresh) await refresh(opts.remote ?? false);
}

// タグの操作の本体は tags.ts。ここでは設定に反映するだけ
export { isAncestorTag, normalizeTag, tidyTags } from "./tags";

/** タグの操作を設定に反映する。取り消せるように、変更前の設定を返す */
async function applyTags(change: (cfg: Config) => Config): Promise<Config | undefined> {
  if (!app.config) return;
  const prev = JSON.parse(JSON.stringify(app.config)) as Config;
  await updateConfig(change(app.config));
  return prev;
}

export async function setTags(key: string, tags: string[]) {
  return applyTags((c) => tags_.setProjectTags(c, key, tags));
}

/**
 * タグ表示のドラッグ: from のタグから to のタグへ移す。copy なら from を残す。
 * from / to が null は「タグなし」。何も変わらなければ false
 */
export async function moveTag(
  key: string,
  current: string[],
  from: string | null,
  to: string | null,
  copy: boolean,
): Promise<Config | false | undefined> {
  if (from === to) return false;
  let next = [...current];
  if (from && !copy) next = next.filter((t) => t !== from);
  if (to && !next.includes(to)) next.push(to);
  next = tags_.tidyTags(next);
  const before = tags_.tidyTags(current);
  if (next.length === before.length && next.every((t) => before.includes(t))) return false;
  return setTags(key, next);
}

/** 空のタグを作る */
export const createTag = (raw: string) => applyTags((c) => tags_.createTag(c, raw));
/** 名前の変更・別の階層への移動 (下の階層とプロジェクトのタグも一緒に) */
export const renameTag = (from: string, to: string) => applyTags((c) => tags_.renameTag(c, from, to));
/** 削除。付いていたプロジェクトは親のタグへ */
export const deleteTag = (path: string) => applyTags((c) => tags_.deleteTag(c, path));
/** 別のタグの前・後 (並べ替え) か中 (下の階層へ) に動かす */
export const placeTag = (tag: string, target: string, pos: tags_.Placement) =>
  applyTags((c) => tags_.placeTag(c, tag, target, pos));

/** 存在するタグすべて (自分で並べた順) */
export function allTags(): string[] {
  return app.config ? tags_.definedTags(app.config) : [];
}

/** プロジェクトの関連ページを置き換える (空にしたらキーごと消す) */
export async function setLinks(key: string, links: Link[]) {
  if (!app.config) return;
  const all = { ...(app.config.links ?? {}) };
  if (links.length) all[key] = links;
  else delete all[key];
  await updateConfig({ ...app.config, links: all });
}

/** スター (お気に入り) を付ける / 外す */
export async function setStarred(key: string, on: boolean) {
  if (!app.config) return;
  const set = new Set(app.config.starred ?? []);
  if (on) set.add(key);
  else set.delete(key);
  await updateConfig({ ...app.config, starred: [...set] });
}

/** 廃止の印を付ける / 外す (key は LocalRepo.id)。LockWatch の対象 (targets.json) と結果を読み直す */
export async function setRetired(key: string, on: boolean) {
  if (!app.config) return;
  const set = new Set(app.config.retired ?? []);
  if (on) set.add(key);
  else set.delete(key);
  await updateConfig({ ...app.config, retired: [...set] });
  await loadVulns();
}

/** 言語の版を確定する / 確定を外す (version が空)。key は LocalRepo.id、lang は php / node。
 *  そのリポジトリを LockWatch で照合し直して、結果に反映する (lock ファイルが同じならすぐ終わる) */
export async function setRuntime(key: string, lang: string, version: string) {
  if (!app.config) return;
  const all = structuredClone($state.snapshot(app.config.runtimes ?? {}));
  const mine = { ...(all[key] ?? {}) };
  if (version.trim()) mine[lang] = version.trim();
  else delete mine[lang];
  if (Object.keys(mine).length) all[key] = mine;
  else delete all[key];
  await updateConfig({ ...app.config, runtimes: all });
  await scanVulns(key);
}

/** プロジェクトを一覧から外す / 戻す */
export async function setHidden(key: string, hidden: boolean) {
  if (!app.config) return;
  const set = new Set(app.config.hidden);
  if (hidden) set.add(key);
  else set.delete(key);
  await updateConfig({ ...app.config, hidden: [...set] });
}
