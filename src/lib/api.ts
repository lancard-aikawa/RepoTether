// バックエンド (Tauri コマンド) の呼び出し口。
// ブラウザで `pnpm dev` だけを開いたとき (Tauri の外) は、static/dev-snapshot.json を読む表示確認用のモードになる。
// dev-snapshot.json は `cargo run --example dump -- ../static/dev-snapshot.json` で作る (git には入れない)。

import type {
  Commit,
  Config,
  Inbox,
  LockwatchStatus,
  SessionFinding,
  Snapshot,
  ToolkeeperStatus,
  ToolsReport,
  TranscriptEntry,
  VulnCheck,
  Assessed,
  VulnReport,
} from "./types";

/** LockWatch の入手先 (設定と詳細パネルの案内に出す) */
export const LOCKWATCH_URL = "https://github.com/lancard-aikawa/LockWatch";
/** osv-scanner を入れるコマンド (LockWatch の README と同じ。版を固定する) */
export const OSV_SCANNER_INSTALL = "winget install --id Google.OSVScanner --version 2.6.0 --exact";
/** LockWatch の定期実行を登録するコマンド (LockWatch のフォルダで)。pwsh は入っていない環境があるので、Windows に最初からある powershell で書く */
export const LOCKWATCH_REGISTER = "powershell -NoProfile -ExecutionPolicy Bypass -File scripts\\register-task.ps1";
/** 自動の判断 (LockWatch の assess --new) を入れるコマンド (LockWatch のフォルダで)。RepoTether は LockWatch の設定を書き換えない */
export const LOCKWATCH_AUTO_ASSESS_ON = "uv run lockwatch config set auto_assess true";
/** ToolKeeper の定期実行 (週 1 回、調べるだけ) を登録するコマンド (ToolKeeper のフォルダで)。LockWatch と同じ書き方 */
export const TOOLKEEPER_REGISTER = LOCKWATCH_REGISTER;

export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export const isMac = typeof navigator !== "undefined" && /Mac/.test(navigator.userAgent);
export const isWindows = typeof navigator !== "undefined" && /Windows/.test(navigator.userAgent);
/** パスの区切り */
export const sep = isWindows ? "\\" : "/";
/** OS の資格情報の保管庫の呼び名 */
export const secretStoreName = isMac ? "キーチェーン" : isWindows ? "資格情報マネージャー" : "資格情報の保管庫";
export const secretStoreApp = isMac ? "キーチェーンアクセス" : secretStoreName;

/** gh でログインしているアカウント名。ログインしていなければ理由を投げる */
export async function checkGh(baseUrl: string): Promise<string> {
  if (!inTauri) {
    const user = hooks().__mockGhUser;
    if (user) return user;
    throw new Error("ブラウザ表示では確認できません");
  }
  return call("check_gh", { baseUrl });
}

export async function openSecretStore(): Promise<void> {
  if (!inTauri) throw new Error("ブラウザ表示では開けません");
  return call("open_credential_manager");
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}

const mockConfig: Config = {
  roots: [isWindows ? "C:\\Repos" : "~/Repos"],
  scanDepth: 3,
  includeSessionFolders: true,
  claudeDir: null,
  historyDays: 365,
  authorEmails: [],
  accounts: [],
  cloneRoot: null,
  hidden: [],
  tags: {},
  tagDefs: [],
  starred: [],
  sessionvaultPath: null,
  lockwatchPath: null,
  toolkeeperPath: null,
  externalTools: [],
  links: {},
  shareLocations: [],
  retired: [],
  runtimes: {},
  devApproved: [],
  inbox: { accountsOff: [], participating: false, intervalMin: 5, rules: [], promptTemplate: "", markReadOnDone: false, ignoreOnMute: false },
};

/** ブラウザ表示の確認用に、外から差し込める値 (tools/manual-shots.mjs がマニュアルの画面を撮るときに使う) */
type MockHooks = {
  __mockConfig?: Config;
  __mockReadme?: Record<string, string>;
  __noReadme?: string[];
  __mockGhUser?: string;
  __mockTranscript?: TranscriptEntry[];
  __mockFindings?: SessionFinding[];
  __mockVulns?: VulnReport;
  __mockVulnCheck?: VulnCheck;
  __mockLockwatchStatus?: LockwatchStatus;
  __mockTools?: ToolsReport;
  __mockToolkeeperStatus?: ToolkeeperStatus;
  __mockOffstage?: OffstageStatus;
  /** 道具 id → 入れた状態と最新版 (ブラウザ表示・画面の画像用) */
  __mockToolInstall?: Record<string, { info: ToolInfo; latest: ToolLatest | string }>;
  __mockPull?: PullResult | string;
  __mockPullDelay?: number;
  /** パス → アイコンの URL (data: など) */
  __mockIcons?: Record<string, string>;
  /** サイト (origin) → 関連ページのアイコンの URL */
  __mockLinkIcons?: Record<string, string>;
  /** パス → repotether.toml の中身 (ブラウザ表示・画面の画像用) */
  __mockProjectFile?: Record<string, ProjectFile>;
};
const hooks = () => (typeof window === "undefined" ? {} : (window as unknown as MockHooks));

export async function getConfig(): Promise<Config> {
  if (!inTauri) {
    const injected = hooks().__mockConfig;
    if (injected) Object.assign(mockConfig, structuredClone(injected));
    return structuredClone(mockConfig);
  }
  return call("get_config");
}

/** 保存後の設定 (トークンは抜いたもの) を返す */
export async function saveConfig(config: Config): Promise<Config> {
  if (!inTauri) {
    // Svelte の $state (Proxy) は structuredClone できないので JSON で写す (本番の invoke も JSON で送る)
    const next: Config = JSON.parse(JSON.stringify(config));
    for (const a of next.accounts) {
      if (a.clearToken) a.hasToken = false;
      else if (a.token.trim()) a.hasToken = true;
      a.token = "";
      a.clearToken = false;
    }
    Object.assign(mockConfig, next);
    return structuredClone(next);
  }
  return call("save_config", { config });
}

/** 新着: 前回取った GitHub の通知 (通信しない)。ブラウザ表示では空 */
export async function inboxLoad(): Promise<Inbox> {
  if (!inTauri) return { accounts: [] };
  return call("inbox_load");
}

/** 新着: GitHub の通知を取り直す。force でなければ、間隔が経っていないアカウントは前回のまま */
export async function inboxRefresh(force: boolean): Promise<Inbox> {
  if (!inTauri) return { accounts: [] };
  return call("inbox_refresh", { force });
}

/** 新着: GitHub の通知のスレッドに書く (read = 既読、ignore = 購読を外す)。設定で入れていなければバックエンドが断る */
export async function inboxWrite(accountId: string, threadId: string, op: "read" | "ignore"): Promise<void> {
  if (!inTauri) throw new Error("ブラウザ表示では GitHub に書けません");
  return call("inbox_write", { accountId, threadId, op });
}

/** 新着の手元の状態 (済・後で・黙)。無ければ null。ブラウザ表示では localStorage */
export async function inboxStateGet(): Promise<unknown> {
  if (!inTauri) {
    const raw = localStorage.getItem("repotether.inboxState");
    return raw ? JSON.parse(raw) : null;
  }
  return call("inbox_state_get");
}

/** 新着の手元の状態を丸ごと書く (GitHub には書かない) */
export async function inboxStateSet(value: unknown): Promise<void> {
  if (!inTauri) {
    localStorage.setItem("repotether.inboxState", JSON.stringify(value));
    return;
  }
  return call("inbox_state_set", { value });
}

export async function loadSnapshot(): Promise<Snapshot | null> {
  if (!inTauri) {
    const r = await fetch("/dev-snapshot.json");
    return r.ok ? r.json() : null;
  }
  return call("load_snapshot");
}

/**
 * 更新で git から読み直すリポジトリ。読み直さないものは前回の結果を引き継ぐ。
 * all = すべて、active = 最近 days 日に作業したものと .git の中が変わったもの、under = path の下のもの
 */
export type RefreshScope = { kind: "all" } | { kind: "active"; days: number } | { kind: "under"; path: string };

export async function refresh(
  includeRemote: boolean,
  fetch = false,
  scope: RefreshScope = { kind: "all" },
): Promise<Snapshot> {
  if (!inTauri) {
    const s = await loadSnapshot();
    if (!s) throw new Error("static/dev-snapshot.json がありません");
    return s;
  }
  return call("refresh", { includeRemote, fetch, scope });
}

export async function onProgress(f: (msg: string) => void): Promise<() => void> {
  if (!inTauri) return () => {};
  const { listen } = await import("@tauri-apps/api/event");
  return listen<string>("refresh-progress", (e) => f(e.payload));
}

export type OpenTarget = "vscode" | "terminal" | "explorer";

/** terminal は端末の種類 (空なら自動)。target が terminal のときだけ使う */
export async function openIn(target: OpenTarget, path: string, terminal = ""): Promise<void> {
  if (!inTauri) throw new Error("ブラウザ表示では開けません");
  return call("open_in", { target, path, terminal });
}

/** 設定の外部ツール (ExternalTool.id) を、フォルダを渡して起動する */
export async function openExternal(tool: string, path: string): Promise<void> {
  if (!inTauri) throw new Error("ブラウザ表示では開けません");
  return call("open_external", { tool, path });
}

/** Web ページのタイトル (関連ページの名前の候補)。title が無ければ空文字 */
export async function pageTitle(url: string): Promise<string> {
  if (!inTauri) throw new Error("ブラウザ表示では取れません");
  return call("page_title", { url });
}

/** 期間に関係なく、新しい方から skip 件を飛ばして limit 件のコミット (詳細パネルの「次の 10 件」) */
export async function repoLog(path: string, skip: number, limit: number, mineOnly: boolean): Promise<Commit[]> {
  if (!inTauri) {
    // ブラウザ表示ではリポジトリを読めないので、画面の確認用に古い日付の見本を返す (60 件で終わり)
    const total = 60;
    return Array.from({ length: Math.max(0, Math.min(limit, total - skip)) }, (_, i) => {
      const n = skip + i;
      return {
        repoId: path,
        hash: `sample${n}`,
        at: new Date(Date.UTC(2021, 0, 1) - n * 86400000 * 7).toISOString(),
        authorName: mineOnly ? "自分" : n % 2 ? "自分" : "ほかの人",
        authorEmail: "sample@example.com",
        subject: `見本のコミット ${n + 1}`,
        isMerge: false,
      };
    });
  }
  return call("repo_log", { path, skip, limit, mineOnly });
}

/** そのフォルダで claude を起動する (選んだ端末で) */
export async function claudeOpen(path: string, terminal = ""): Promise<void> {
  if (!inTauri) throw new Error("ブラウザ表示では開けません");
  return call("claude_open", { path, terminal });
}

/** そのフォルダで claude を起動し、最初の指示を渡す (新着の「Claude」)。使える文字はバックエンドが確かめる */
export async function claudeWithPrompt(path: string, prompt: string, terminal = ""): Promise<void> {
  if (!inTauri) throw new Error("ブラウザ表示では開けません");
  return call("claude_with_prompt", { path, prompt, terminal });
}

/** セッションを再開する (claude -r)。fork なら元の会話を残して別の会話として続ける */
export async function claudeResume(cwd: string, sessionId: string, fork: boolean, terminal = ""): Promise<void> {
  if (!inTauri) throw new Error("ブラウザ表示では再開できません");
  return call("claude_resume", { cwd, sessionId, fork, terminal });
}

/** セッションの会話の全文 */
export async function sessionTranscript(sessionId: string): Promise<TranscriptEntry[]> {
  if (!inTauri) {
    const given = hooks().__mockTranscript;
    if (given) return given;
    return [
      { role: "user", at: new Date().toISOString(), text: "ブラウザ表示では、会話の全文の代わりに見本を出します", tools: [] },
      { role: "assistant", at: new Date().toISOString(), text: "**見本**の返答です。\n\n- 箇条書き\n- `code`", tools: ["Read", "Edit"] },
    ];
  }
  return call("session_transcript", { sessionId });
}

/** SessionVault でセッションのログを検査する (読むだけ)。projectDirs はログのあるフォルダの名前 */
export async function sessionvaultVerify(projectDirs: string[]): Promise<SessionFinding[]> {
  if (!inTauri) return hooks().__mockFindings ?? [];
  return call("sessionvault_verify", { projectDirs });
}

const noVulns: VulnReport = {
  configured: false,
  error: null,
  locations: null,
  scannedAt: null,
  osvScanner: null,
  dbDownloadedAt: null,
  byRepo: {},
};

// ---- Offstage (同じリポジトリの apps/offstage) ----

/** Offstage の印 (リポジトリごと)。summary.json の中身で、ファイル名は無い */
export interface OffstageMarks {
  missing: number;
  moved: number;
  secretsSent: number;
  gone: boolean;
}

/** exe が null なら Offstage は無い (ボタンも印も出さない) */
export interface OffstageStatus {
  exe: string | null;
  generatedAt: number | null;
  repos: Record<string, OffstageMarks>;
}

const noOffstage: OffstageStatus = { exe: null, generatedAt: null, repos: {} };

/** Offstage が見つかるかと、前回の取り込みの印 */
export async function offstageStatus(): Promise<OffstageStatus> {
  if (!inTauri) return hooks().__mockOffstage ?? noOffstage;
  return call("offstage_status");
}

/** 裏で Offstage に取り込ませ (窓は出ない)、終わったら読み直した印を返す */
export async function offstageRefresh(): Promise<OffstageStatus> {
  if (!inTauri) return hooks().__mockOffstage ?? noOffstage;
  return call("offstage_refresh");
}

/** Offstage の画面を開く。repo を渡せば、そのリポジトリで絞って開く */
export async function offstageOpen(repo?: string | null): Promise<void> {
  if (!inTauri) throw new Error("ブラウザ表示では開けません");
  return call("offstage_open", { repo: repo ?? null });
}

// ---- RepoTether から入れる道具 (LockWatch・ToolKeeper、docs/tools-install.md) ----

export type ToolId = "lockwatch" | "toolkeeper";

/** 入れた状態。installed が null ならまだ入れていない。dir は入れる場所 (入れる前から決まっている) */
export interface ToolInfo {
  id: ToolId;
  name: string;
  dir: string;
  installed: string | null;
}

/** GitHub の Release の最新版 */
export interface ToolLatest {
  version: string;
  asset: string;
  size: number;
}

function mockTool(id: ToolId) {
  const m = hooks().__mockToolInstall?.[id];
  if (!m) throw new Error("ブラウザ表示では入れられません");
  return m;
}

/** 入れた版と入れる場所 (ネットにはつながない) */
export async function toolInfo(id: ToolId): Promise<ToolInfo> {
  if (!inTauri) return mockTool(id).info;
  return call("tool_info", { id });
}

/** 入れられる最新版 (GitHub につなぐ) */
export async function toolLatest(id: ToolId): Promise<ToolLatest> {
  if (!inTauri) {
    const l = mockTool(id).latest;
    if (typeof l === "string") throw new Error(l);
    return l;
  }
  return call("tool_latest", { id });
}

/** 最新版を入れる (入れてあれば設定とデータを残して入れ替える)。LockWatch なら osv-scanner も (PATH に無ければ) */
export async function toolInstall(id: ToolId): Promise<ToolInfo> {
  if (!inTauri) throw new Error("ブラウザ表示では入れられません");
  return call("tool_install", { id });
}

/** LockWatch の結果 (手元のリポジトリごと)。LockWatch を使わない設定なら configured: false */
export async function lockwatchResults(): Promise<VulnReport> {
  if (!inTauri) return hooks().__mockVulns ?? noVulns;
  return call("lockwatch_results");
}

/** LockWatch が使える状態か。path を渡せばその場所 (保存前の入力)、省けば設定の場所 */
export async function lockwatchStatus(path?: string | null): Promise<LockwatchStatus> {
  if (!inTauri) {
    const given = hooks().__mockLockwatchStatus;
    if (given) return given;
    throw new Error("ブラウザ表示では確かめられません");
  }
  return call("lockwatch_status", { path: path ?? null });
}

/** LockWatch の画面 (状態・結果・設定) を開く。path を渡せばその場所、省けば設定の場所 */
export async function lockwatchOpenGui(path?: string | null): Promise<void> {
  if (!inTauri) throw new Error("ブラウザ表示では開けません");
  return call("lockwatch_open_gui", { path: path ?? null });
}

/** ToolKeeper の結果 (PC に入れた道具の版)。ToolKeeper を使わない設定なら configured: false */
export async function toolkeeperResults(): Promise<ToolsReport> {
  if (!inTauri) return hooks().__mockTools ?? { configured: false, error: null, check: null };
  return call("toolkeeper_results");
}

/** ToolKeeper が使える状態か。path を渡せばその場所 (保存前の入力)、省けば設定の場所 */
export async function toolkeeperStatus(path?: string | null): Promise<ToolkeeperStatus> {
  if (!inTauri) {
    const given = hooks().__mockToolkeeperStatus;
    if (given) return given;
    throw new Error("ブラウザ表示では確かめられません");
  }
  return call("toolkeeper_status", { path: path ?? null });
}

/** ToolKeeper の画面 (一覧・更新・履歴) を開く。道具の更新はそこでする */
export async function toolkeeperOpenGui(path?: string | null): Promise<void> {
  if (!inTauri) throw new Error("ブラウザ表示では開けません");
  return call("toolkeeper_open_gui", { path: path ?? null });
}

/** 「今すぐ調べる」の事前チェック: 今照合したら前回の結果がそのまま返るか (照合はしない) */
export async function lockwatchCheck(repoId: string): Promise<VulnCheck> {
  if (!inTauri) {
    const given = hooks().__mockVulnCheck;
    if (given) return given;
    throw new Error("ブラウザ表示では調べられません");
  }
  return call("lockwatch_check", { repoId });
}

/** そのリポジトリだけ LockWatch で照合し直す。repoId は LocalRepo.id。fresh ならキャッシュを使わない */
export async function lockwatchScan(repoId: string, fresh = false): Promise<VulnReport> {
  if (!inTauri) throw new Error("ブラウザ表示では調べられません");
  return call("lockwatch_scan", { repoId, fresh });
}

/** 社員向けの一覧 (LockWatch の report --share) を書いて、ブラウザで開く。書いた index.html の場所を返す */
export async function lockwatchShare(): Promise<string> {
  if (!inTauri) throw new Error("ブラウザ表示では作れません");
  return call("lockwatch_share");
}

/** 診断書 (LockWatch の report --html) を書いて、ブラウザで開く。開いたファイルの場所を返す。
 * repoId (LocalRepo.id) があればそのリポジトリの診断書だけ、無ければ全部と一覧。hide は「隠す」で選んだもの */
export async function lockwatchReportHtml(hide: string[], repoId?: string | null): Promise<string> {
  if (!inTauri) throw new Error("ブラウザ表示では作れません");
  return call("lockwatch_report_html", { hide, repoId: repoId ?? null });
}

/** 前回の「影響を調べる」の HTML (Claude は動かさない)。repoId は LocalRepo.id */
export async function lockwatchAssessLast(repoId: string): Promise<Assessed> {
  if (!inTauri) return { path: "", exists: false, madeAt: null, changed: null };
  return call("lockwatch_assess_last", { repoId });
}

/** 脆弱性がビルド・リリースにどう効くかを LockWatch から Claude Code に調べさせ、HTML をブラウザで開く (数分かかる)。
 * again が false なら調べずに前回の HTML を開く。開いた HTML の場所を返す */
export async function lockwatchAssess(repoId: string, again: boolean): Promise<string> {
  if (!inTauri) throw new Error("ブラウザ表示では調べられません");
  return call("lockwatch_assess", { repoId, again });
}

/** 診断の後に増えた脆弱性を自動で調べた分の HTML をブラウザで開く (調べはしない)。開いた HTML の場所を返す */
export async function lockwatchAssessOpenNew(repoId: string): Promise<string> {
  if (!inTauri) throw new Error("ブラウザ表示では開けません");
  return call("lockwatch_assess_open_new", { repoId });
}

/** ファイル選択ダイアログ。キャンセルなら null */
export async function pickFile(title: string, defaultPath?: string, extensions?: string[]): Promise<string | null> {
  if (!inTauri) return window.prompt(title, defaultPath ?? "") || null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const filters = extensions ? [{ name: extensions.join(", "), extensions }] : undefined;
  const r = await open({ directory: false, multiple: false, title, defaultPath, filters });
  return typeof r === "string" ? r : null;
}

export interface TerminalChoice {
  id: string;
  label: string;
}

export interface ClaudeRetention {
  /** ~/.claude/settings.json の場所 */
  path: string;
  /** 書かれている保存期間 (日)。null なら既定 */
  days: number | null;
  defaultDays: number;
}

// ブラウザ表示では Claude Code の設定を読めないので、画面の確認用に覚えておくだけ
let mockRetention: ClaudeRetention = { path: "%USERPROFILE%\\.claude\\settings.json", days: null, defaultDays: 30 };

/** Claude Code のセッションの保存期間 (cleanupPeriodDays) */
export async function getClaudeRetention(): Promise<ClaudeRetention> {
  if (!inTauri) return { ...mockRetention };
  return call("get_claude_retention");
}

/** 保存期間を書く。null なら既定に戻す (項目を消す) */
export async function setClaudeRetention(days: number | null): Promise<ClaudeRetention> {
  if (!inTauri) {
    mockRetention = { ...mockRetention, days };
    return { ...mockRetention };
  }
  return call("set_claude_retention", { days });
}

/** この PC で見つかった端末 */
export async function listTerminals(): Promise<TerminalChoice[]> {
  if (!inTauri) return [{ id: "wt", label: "Windows Terminal" }, { id: "pwsh", label: "PowerShell 7" }];
  return call("list_terminals");
}

export async function openUrl(url: string): Promise<void> {
  if (!inTauri) {
    window.open(url, "_blank");
    return;
  }
  const { openUrl } = await import("@tauri-apps/plugin-opener");
  return openUrl(url);
}

export async function cloneRepo(url: string, dest: string): Promise<string> {
  if (!inTauri) throw new Error("ブラウザ表示ではクローンできません");
  return call("clone_repo", { url, dest });
}

/** pull の結果。before / after は前後の HEAD、commits は取り込んだコミットの数 (0 なら最新だった) */
export interface PullResult {
  before: string | null;
  after: string | null;
  commits: number;
}

/** そのリポジトリで git pull --ff-only をする (早送りだけ)。失敗の理由は例外の文に入る */
export async function pullRepo(path: string): Promise<PullResult> {
  if (!inTauri) {
    // 画面の確認用: __mockPull が文字列なら失敗の文、そうでなければ結果。__mockPullDelay ミリ秒だけ待ってから返す
    const given = hooks().__mockPull;
    const delay = hooks().__mockPullDelay;
    if (delay) await new Promise((r) => setTimeout(r, delay));
    if (typeof given === "string") throw new Error(given);
    if (given) return given;
    throw new Error("ブラウザ表示では pull できません");
  }
  return call("pull_repo", { path });
}

export async function trustRepo(path: string): Promise<void> {
  if (!inTauri) throw new Error("ブラウザ表示では使えません");
  return call("trust_repo", { path });
}

/** ウィンドウのタイトルバーの明暗。null なら OS に合わせる */
export async function setWindowTheme(theme: "light" | "dark" | null): Promise<void> {
  if (!inTauri) return;
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  await getCurrentWindow().setTheme(theme);
}

/** 保存ダイアログを出して書く。キャンセルなら null */
export async function saveTextWithDialog(defaultName: string, content: string): Promise<string | null> {
  if (!inTauri) {
    const a = document.createElement("a");
    a.href = URL.createObjectURL(new Blob([content], { type: "text/markdown" }));
    a.download = defaultName;
    a.click();
    return defaultName;
  }
  return call("save_text_with_dialog", { defaultName, content });
}

export interface Readme {
  name: string;
  content: string;
  markdown: boolean;
  truncated: boolean;
}

/** リポジトリ直下の README。無ければ null */
export async function readReadme(path: string): Promise<Readme | null> {
  if (!inTauri) {
    // ブラウザ表示ではファイルを読めないので、無害化の確認を兼ねた見本を返す。
    // 画面の確認用に window.__noReadme に入れたパスは「README なし」、__mockReadme にあればその中身にする
    if (hooks().__noReadme?.includes(path)) return null;
    const given = hooks().__mockReadme;
    if (given) return given[path] ? { name: "README.md", content: given[path], markdown: true, truncated: false } : null;
    return {
      name: "README.md (ブラウザ表示の見本)",
      markdown: true,
      truncated: false,
      content: [
        `# 見本の README`,
        ``,
        `${path} の README は、アプリで開くと表示されます。`,
        ``,
        `## 表`,
        ``,
        `| 項目 | 値 |`,
        `|---|---|`,
        `| a | \`code\` |`,
        ``,
        "```sh\npnpm install\n```",
        ``,
        `- [外部リンク](https://github.com/)`,
        `- [相対リンク](docs/setup.md)`,
        ``,
        `<script>document.title = "XSS"</script>`,
        `<img src="x" onerror="document.title='XSS'">`,
        `<a href="javascript:document.title='XSS'">javascript リンク</a>`,
      ].join("\n"),
    };
  }
  return call("read_readme", { path });
}

/** repotether.toml / repotether.local.toml の関連ページ */
export interface FileLink {
  name: string;
  url: string;
  /** どのファイルに書いてあったか */
  file: string;
}

/** repotether.toml / repotether.local.toml の開発サーバー */
export interface DevEntry {
  name: string;
  command: string;
  cwd: string | null;
  url: string | null;
  file: string;
}

export interface ProjectFile {
  links: FileLink[];
  dev: DevEntry[];
  /** 読めなかったファイル・書き方の誤り */
  problems: string[];
  /** 見つかったファイルの名前 */
  found: string[];
}

export const PROJECT_FILE = "repotether.toml";
export const PROJECT_FILE_LOCAL = "repotether.local.toml";

/** リポジトリの根の repotether.toml などを読む。無ければ中身が空 */
export async function readProjectFile(path: string): Promise<ProjectFile> {
  if (!inTauri) {
    // ブラウザ表示ではファイルを読めないので、window.__mockProjectFile にあればその中身にする
    const empty: ProjectFile = { links: [], dev: [], problems: [], found: [] };
    return structuredClone(hooks().__mockProjectFile?.[path] ?? empty);
  }
  return call("read_project_file", { path });
}

/** repotether.toml の雛形 (フォルダの設定ファイルと、アプリで登録した関連ページから) */
export async function suggestProjectFile(path: string, links: { title: string; url: string }[]): Promise<string> {
  const pairs = links.map((l) => [l.title, l.url] as [string, string]);
  if (!inTauri) {
    return `# ブラウザ表示の見本\n\n[[dev]]\nname    = "開発"\ncommand = "pnpm dev"\nurl     = "http://localhost:5173"\n${pairs
      .map(([n, u]) => `\n[[link]]\nname = ${JSON.stringify(n)}\nurl  = ${JSON.stringify(u)}\n`)
      .join("")}`;
  }
  return call("suggest_project_file", { path, links: pairs });
}

/** 雛形を書き出す。すでにあれば失敗する。notes は知らせること (.git/info/exclude に足したなど) */
export async function createProjectFile(
  path: string,
  local: boolean,
  content: string,
  exclude: boolean,
): Promise<{ path: string; notes: string[] }> {
  if (!inTauri) throw new Error("ブラウザ表示では作れません");
  return call("create_project_file", { path, local, content, exclude });
}

/**
 * repotether.toml の [[dev]] の index 番目を、選んだ端末で起動する。command は画面で見せたもの (食い違えば起動しない)。
 * まだ確かめていないコマンドなら起動せず、設定の devApproved に入れるキーを返す
 */
export async function devStart(
  path: string,
  index: number,
  command: string,
  terminal = "",
): Promise<{ started: boolean; approvalKey: string | null }> {
  if (!inTauri) throw new Error("ブラウザ表示では起動できません");
  return call("dev_start", { path, index, command, terminal });
}

/** URL ごとに、手元のポートで何かが待ち受けているか。手元の URL でなければ null */
export async function portsOpen(urls: string[]): Promise<(boolean | null)[]> {
  if (!inTauri) return urls.map(() => null);
  return call("ports_open", { urls });
}

/** 画像の中身から種類を見分ける (SVG は種類を付けないと img で出ない) */
function imageType(b: Uint8Array): string | null {
  const at = (i: number, ...xs: number[]) => xs.every((x, k) => b[i + k] === x);
  if (at(0, 0x89, 0x50, 0x4e, 0x47)) return "image/png";
  if (at(0, 0xff, 0xd8, 0xff)) return "image/jpeg";
  if (at(0, 0x47, 0x49, 0x46)) return "image/gif";
  if (at(0, 0x52, 0x49, 0x46, 0x46) && at(8, 0x57, 0x45, 0x42, 0x50)) return "image/webp";
  if (at(0, 0x00, 0x00, 0x01, 0x00)) return "image/x-icon";
  // SVG は先頭に <?xml や コメントが付くことがあるので、最初の部分に <svg があるかで見る
  const head = new TextDecoder().decode(b.subarray(0, 512)).toLowerCase();
  return head.includes("<svg") ? "image/svg+xml" : null;
}

const iconCache = new Map<string, Promise<string | null>>();

/**
 * プロジェクトのフォルダの中のアプリのアイコン (表示用の URL)。無ければ null。
 * アイコンはめったに変わらないので、一度読んだものはアプリを閉じるまで覚えておく
 */
export function repoIcon(path: string): Promise<string | null> {
  let p = iconCache.get(path);
  if (!p) {
    // 読めなかったとき (ドライブが一時的に見えないなど) は覚えず、次に表示したときにもう一度読む
    p = loadIcon(path).catch(() => {
      iconCache.delete(path);
      return null;
    });
    iconCache.set(path, p);
  }
  return p;
}

async function loadIcon(path: string): Promise<string | null> {
  if (!inTauri) return hooks().__mockIcons?.[path] ?? null;
  const buf = await call<ArrayBuffer>("repo_icon", { path });
  const bytes = new Uint8Array(buf);
  const type = bytes.length ? imageType(bytes) : null;
  return type ? URL.createObjectURL(new Blob([bytes], { type })) : null;
}

const linkIconCache = new Map<string, Promise<string | null>>();

/**
 * 関連ページのサイトのアイコン (favicon。表示用の URL)。無ければ null。
 * サイト (origin) ごとに、アプリを閉じるまで覚えておく。
 * untrusted は repotether.toml に書いてあった URL (人が書いたかもしれない)。外のサイトの /favicon.ico だけを取る
 */
export function linkIcon(url: string, untrusted = false): Promise<string | null> {
  let origin: string;
  try {
    origin = new URL(url).origin;
  } catch {
    return Promise.resolve(null);
  }
  // 信頼できない URL は取り方が狭い (取れないことがある) ので、覚えておく先を分ける
  const key = untrusted ? `untrusted:${origin}` : origin;
  let p = linkIconCache.get(key);
  if (!p) {
    p = (async () => {
      if (!inTauri) return hooks().__mockLinkIcons?.[origin] ?? null;
      // 信頼できない URL は、書いてあるパスや問い合わせを渡さない (サイトだけ)
      const args = untrusted ? { url: origin, untrusted: true } : { url };
      const bytes = new Uint8Array(await call<ArrayBuffer>("page_icon", args));
      const type = bytes.length ? imageType(bytes) : null;
      return type ? URL.createObjectURL(new Blob([bytes], { type })) : null;
    })().catch(() => null);
    linkIconCache.set(key, p);
  }
  return p;
}

/** フォルダ選択ダイアログ。キャンセルなら null */
export async function pickFolder(title: string, defaultPath?: string): Promise<string | null> {
  if (!inTauri) return window.prompt(title, defaultPath ?? "") || null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ directory: true, multiple: false, title, defaultPath });
  return typeof r === "string" ? r : null;
}
