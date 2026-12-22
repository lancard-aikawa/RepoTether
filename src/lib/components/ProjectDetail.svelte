<script lang="ts">
  import { tick } from "svelte";
  import type { Project } from "$lib/derive";
  import type { Commit, Link, SessionFinding } from "$lib/types";
  import { formatDateTime, formatTime, relative, toMs, dayKey, formatDayLabel } from "$lib/format";
  import * as api from "$lib/api";
  import {
    allTags,
    app,
    isAncestorTag,
    errorText,
    normalizeTag,
    prefs,
    refresh,
    savePrefs,
    setHidden,
    setRetired,
    setRuntime,
    setLinks,
    setTags,
    toast,
    updateConfig,
    openTranscript,
    pullRepo,
    resumeSession,
    scanVulns,
    type DetailTab,
  } from "$lib/store.svelte";
  import { barItems, hostOf, normalizeUrl, titleCandidate } from "$lib/links";
  import { PROJECT_FILE_RULE } from "$lib/projectfile";
  import ProjectFileDialog from "./ProjectFileDialog.svelte";
  import DevStartDialog from "./DevStartDialog.svelte";
  import * as vulnsLib from "$lib/vulns";
  import AssessBlock from "./AssessBlock.svelte";
  import JudgeTag from "./JudgeTag.svelte";
  import LinkBar from "./LinkBar.svelte";
  import ProjectActions from "./ProjectActions.svelte";
  import ReadmeView from "./ReadmeView.svelte";
  import RemoteBadges from "./RemoteBadges.svelte";
  import RepoIcon from "./RepoIcon.svelte";
  import StarButton from "./StarButton.svelte";

  let { project, now, onclose }: { project: Project; now: number; onclose: () => void } = $props();

  let showAllCommits = $state(false);
  let newTag = $state("");
  let tagError = $state("");
  const tagChoices = $derived(allTags().filter((t) => !project.tags.includes(t)));

  async function addTag() {
    const t = normalizeTag(newTag);
    if (!t) {
      tagError = "「仕事/客先/案件」のように、/ 区切りで 3 階層までにしてください";
      return;
    }
    tagError = "";
    if (project.tags.includes(t)) {
      tagError = `「${t}」はもう付いています`;
      return;
    }
    const child = project.tags.find((x) => isAncestorTag(t, x));
    if (child) {
      tagError = `「${t}」は「${child}」に含まれるので追加しません`;
      return;
    }
    const replaced = project.tags.filter((x) => isAncestorTag(x, t));
    try {
      await setTags(project.prefKey, [...project.tags, t]);
      newTag = "";
      if (replaced.length) toast(`「${replaced.join("」「")}」を「${t}」に置き換えました`);
    } catch (e) {
      toast(errorText(e));
    }
  }

  async function removeTag(t: string) {
    try {
      await setTags(
        project.prefKey,
        project.tags.filter((x) => x !== t),
      );
    } catch (e) {
      toast(errorText(e));
    }
  }

  // ---- 関連ページ (サービスの管理画面など) ----
  const links = $derived(app.config?.links?.[project.prefKey] ?? []);

  // リポジトリの根の repotether.toml / repotether.local.toml。選んだときと、読み直したときに読む
  // 読み直しのあいだは前の中身を出しておく (行がちらつかないように)。別のプロジェクトに移ったら捨てる
  let fileState = $state<{ path: string; file: api.ProjectFile } | null>(null);
  const projectFile = $derived(fileState && fileState.path === project.path ? fileState.file : null);
  /** 雛形を作ったあとに読み直すための印 */
  let fileNonce = $state(0);
  $effect(() => {
    const path = project.path;
    void app.snapshot?.generatedAt;
    void fileNonce;
    if (!path) return;
    let cancelled = false;
    api
      .readProjectFile(path)
      .then((file) => {
        if (!cancelled) fileState = { path, file };
      })
      .catch((e) => {
        if (!cancelled) fileState = { path, file: { links: [], dev: [], problems: [errorText(e)], found: [] } };
      });
    return () => (cancelled = true);
  });
  const bar = $derived(barItems(projectFile, links));

  // ---- 開発サーバー (repotether.toml の [[dev]]) ----
  /** URL → 手元のポートで動いているか (手元の URL でなければ null) */
  let devRunning = $state<Record<string, boolean | null>>({});
  /** 起動したあと、ポートが開くのを待っている URL */
  let devWaiting = $state<string | null>(null);
  let confirmDev = $state<{ dev: api.DevEntry; index: number; key: string; folder: string } | null>(null);
  const devUrls = $derived((projectFile?.dev ?? []).flatMap((d) => (d.url ? [d.url] : [])));

  async function checkPorts(urls: string[]) {
    if (!urls.length) return;
    try {
      const r = await api.portsOpen(urls);
      devRunning = Object.fromEntries(urls.map((u, i) => [u, r[i]]));
    } catch {
      // 見えなくても困らない (押せば起動を試す)
    }
  }

  // 詳細パネルを開いているあいだ、5 秒ごとに見る (窓が隠れているあいだは見ない)
  $effect(() => {
    const urls = devUrls;
    checkPorts(urls);
    if (!urls.length) return;
    const t = setInterval(() => !document.hidden && checkPorts(urls), 5000);
    return () => clearInterval(t);
  });

  /** 動いていればブラウザで開き、止まっていれば起動する (確かめていないコマンドなら先に確かめる) */
  async function startDev(index: number) {
    const d = projectFile?.dev[index];
    if (!d || !project.path) return;
    if (d.url && devRunning[d.url]) return openLink(d.url);
    if (!d.command) {
      toast(`${d.name}: command が書いてないので起動できません`);
      return;
    }
    if (d.url && devWaiting === d.url) return;
    try {
      const r = await api.devStart(project.path, index, d.command, prefs.terminal);
      if (!r.started && r.approvalKey) {
        const folder = d.cwd && d.cwd !== "." ? `${project.path}${api.sep}${d.cwd.replace(/[\\/]/g, api.sep)}` : project.path;
        confirmDev = { dev: d, index, key: r.approvalKey, folder };
        return;
      }
      await waitAndOpen(d);
    } catch (e) {
      toast(errorText(e));
    }
  }

  async function approveAndStart() {
    const c = confirmDev;
    confirmDev = null;
    if (!c || !app.config) return;
    try {
      await updateConfig({ ...app.config, devApproved: [...(app.config.devApproved ?? []), c.key] });
    } catch (e) {
      toast(errorText(e));
      return;
    }
    await startDev(c.index);
  }

  /** 起動したあと、ポートが開いたらブラウザで開く (90 秒まで待つ) */
  async function waitAndOpen(d: api.DevEntry) {
    const url = d.url;
    if (!url) {
      toast(`${d.name} を端末で起動しました`);
      return;
    }
    devWaiting = url;
    toast(`${d.name} を端末で起動しました。ポートが開いたらブラウザで開きます`);
    const until = Date.now() + 90_000;
    while (Date.now() < until && devWaiting === url) {
      await new Promise((r) => setTimeout(r, 1000));
      const [open] = await api.portsOpen([url]).catch(() => [null]);
      if (open === null) {
        // 手元の URL でなければ、開いたかを見られないので待たない
        devWaiting = null;
        return;
      }
      if (open) {
        devRunning = { ...devRunning, [url]: true };
        devWaiting = null;
        await openLink(url);
        return;
      }
    }
    if (devWaiting === url) {
      devWaiting = null;
      toast(`${d.name}: 90 秒待ってもポートが開きませんでした。端末の表示を見てください`);
    }
  }

  // 雛形 (repotether.toml を作る) と、CLAUDE.md に貼る決まりの写し
  let makingFile = $state(false);
  const canMakeFile = $derived(
    !!project.path && !!projectFile && !(projectFile.found.includes(api.PROJECT_FILE) && projectFile.found.includes(api.PROJECT_FILE_LOCAL)),
  );
  async function copyRule() {
    try {
      await navigator.clipboard.writeText(PROJECT_FILE_RULE);
      toast("CLAUDE.md に貼る決まりを写しました (~/.claude/CLAUDE.md に貼ると、どのリポジトリでも Claude が書きます)");
    } catch (e) {
      toast(errorText(e));
    }
  }

  // 上の行の「編集」: 概要タブの関連ページの欄へ
  let linksSection = $state<HTMLElement | null>(null);
  async function goEditLinks() {
    selectTab("summary");
    await tick();
    linksSection?.scrollIntoView({ block: "start", behavior: "smooth" });
  }

  let linkUrl = $state("");
  let linkTitle = $state("");
  let linkFetching = $state(false);
  let linkError = $state("");

  /** URL が入ったら、名前が空のあいだだけページのタイトルを取って候補にする (取れなければホスト名) */
  async function suggestTitle() {
    const url = normalizeUrl(linkUrl);
    if (!url || linkTitle.trim() || linkFetching) return;
    linkFetching = true;
    let fetched = "";
    try {
      fetched = await api.pageTitle(url);
    } catch {
      // 取れなければホスト名を候補にする
    } finally {
      linkFetching = false;
    }
    // 取っているあいだに URL や名前を変えていたら、上書きしない
    if (normalizeUrl(linkUrl) === url && !linkTitle.trim()) linkTitle = titleCandidate(fetched, url);
  }

  async function addLink() {
    const url = normalizeUrl(linkUrl);
    if (!url) {
      linkError = "http:// か https:// の URL を入れてください";
      return;
    }
    if (links.some((l) => l.url === url)) {
      linkError = "この URL はもう登録してあります";
      return;
    }
    try {
      await setLinks(project.prefKey, [...links, { title: linkTitle.trim() || hostOf(url), url }]);
      linkUrl = "";
      linkTitle = "";
    } catch (e) {
      toast(errorText(e));
    }
  }

  async function removeLink(url: string) {
    try {
      await setLinks(
        project.prefKey,
        links.filter((l) => l.url !== url),
      );
    } catch (e) {
      toast(errorText(e));
    }
  }

  // 編集中の下書き (名前・URL・並び順)。null なら編集していない
  let linkEdit = $state<Link[] | null>(null);

  // 別のプロジェクトを選んだら、編集はやめる
  $effect(() => {
    void project.prefKey;
    linkEdit = null;
    linkError = "";
  });

  function startLinkEdit() {
    linkError = "";
    linkEdit = links.map((l) => ({ ...l }));
  }

  function moveLink(i: number, d: -1 | 1) {
    if (!linkEdit || !linkEdit[i + d]) return;
    [linkEdit[i], linkEdit[i + d]] = [linkEdit[i + d], linkEdit[i]];
  }

  async function saveLinkEdit() {
    if (!linkEdit) return;
    const next: Link[] = [];
    for (const l of linkEdit) {
      const url = normalizeUrl(l.url);
      if (!url) {
        linkError = `URL として読めません: ${l.url || "(空)"}`;
        return;
      }
      if (next.some((x) => x.url === url)) {
        linkError = `同じ URL が 2 つあります: ${url}`;
        return;
      }
      next.push({ title: l.title.trim() || hostOf(url), url });
    }
    try {
      await setLinks(project.prefKey, next);
      linkEdit = null;
      linkError = "";
    } catch (e) {
      toast(errorText(e));
    }
  }

  async function openLink(url: string) {
    try {
      await api.openUrl(url);
    } catch (e) {
      toast(errorText(e));
    }
  }

  const r = $derived(project.local);

  // ---- README (有無でタブを出し分けるので、選んだ時点で読む) ----
  type ReadmeState =
    | { state: "loading" }
    | { state: "found"; readme: api.Readme }
    | { state: "none" }
    | { state: "error"; message: string };
  let readme = $state<ReadmeState>({ state: "none" });

  $effect(() => {
    const path = project.path;
    if (!path) {
      readme = { state: "none" };
      return;
    }
    readme = { state: "loading" };
    let cancelled = false;
    api
      .readReadme(path)
      .then((r) => {
        if (!cancelled) readme = r ? { state: "found", readme: r } : { state: "none" };
      })
      .catch((e) => {
        if (!cancelled) readme = { state: "error", message: errorText(e) };
      });
    return () => (cancelled = true);
  });

  // ---- リポジトリタブ: 未コミットの変更と pull ----
  // pull の最中かどうかと結果はストアにある (パネルを閉じても、別のプロジェクトへ切り替えても失わないように)
  const pulling = $derived(!!r && app.pulling === r.path);
  const pullResult = $derived(r && app.pullResult?.path === r.path ? app.pullResult : null);
  let rereading = $state(false);

  /** pull できない理由。できるなら空 */
  const pullBlocked = $derived(
    !r || r.error
      ? ""
      : !r.branch
        ? "ブランチにいない (detached HEAD) ので、pull できません。"
        : !r.upstream
          ? "追跡先のブランチが無いので、pull できません。"
          : r.conflicted
            ? "競合を解決している途中なので、pull できません。"
            : r.ahead > 0 && r.behind > 0
              ? `ローカルとリモートが分岐している (未 push ${r.ahead} / 未取り込み ${r.behind}) ので、早送りできません。端末で rebase か merge をしてください。`
              : "",
  );
  const dirtyCount = $derived(r ? r.staged + r.modified + r.untracked + r.conflicted : 0);

  /** このリポジトリだけを git から読み直す */
  async function rereadRepo() {
    if (!r) return;
    rereading = true;
    await refresh(false, { kind: "under", path: r.path });
    rereading = false;
  }


  // ---- 脆弱性 (LockWatch の結果) ----
  const vulns = $derived(project.local ? app.vulns?.byRepo[project.local.id] ?? null : null);
  const vulnAll = $derived(vulnsLib.findingsOf(app.vulns, project.local?.id));
  const vulnFindings = $derived(vulnsLib.visible(vulnAll, prefs.vulnHide));
  const vulnHiddenCount = $derived(vulnAll.length - vulnFindings.length);
  const vulnChoices = $derived(vulnsLib.hideChoices(vulnAll));
  const isNewVuln = (pkg: string, id: string) => !!vulns?.new.some(([p, i]) => p === pkg && i === id);
  /** 診断の後に増えた脆弱性の自動の判断 (LockWatch の assess --new) */
  const vulnJudge = $derived(vulnsLib.judgmentMap(vulns?.auto));
  /** checking = 事前チェック中、scanning = 照合中 */
  let scanning = $state<"" | "checking" | "scanning">("");
  let scanError = $state("");
  /** 事前チェックで「前回から変わっていない」と分かったときの、その結果の時刻 (照合し直すかを選ばせる) */
  let unchangedSince = $state<string | null>(null);
  $effect(() => {
    void project.key;
    scanError = "";
    unchangedSince = null;
  });

  /** 上の「脆弱性」タブを開く (osv-scanner が無い・定期実行が未登録のときの案内から) */
  function openLockwatchSettings() {
    prefs.tab = "vulns";
    savePrefs();
  }

  function toggleHide(k: string) {
    prefs.vulnHide = prefs.vulnHide.includes(k) ? prefs.vulnHide.filter((x) => x !== k) : [...prefs.vulnHide, k];
    savePrefs();
  }

  /**
   * 「今すぐ調べる」: 先に事前チェックをし、lock ファイルも脆弱性 DB も前回から変わっていなければ
   * 照合せずに知らせて、照合し直すかを選ばせる (照合し直しても時刻が変わらず、何もしていないように見えるため)
   */
  async function runScan() {
    if (!project.local) return;
    const key = project.key;
    scanning = "checking";
    scanError = "";
    unchangedSince = null;
    try {
      const c = await api.lockwatchCheck(project.local.id);
      if (project.key !== key) return;
      if (c.cached) {
        unchangedSince = c.scannedAt;
        return;
      }
      scanning = "scanning";
      await scanVulns(project.local.id);
    } catch (e) {
      if (project.key === key) scanError = errorText(e);
    } finally {
      scanning = "";
    }
  }

  /** 前回の結果を使わずに照合し直す */
  // ---- 言語の版 (LockWatch の design.md §3.6) ----
  const RUNTIME_ORDER = ["php", "node"];
  /** 出す言語: LockWatch の結果にあるもの、確定した版のあるもの、RepoTether の判定から版を聞くもの */
  const runtimeRows = $derived.by(() => {
    const id = project.local?.id;
    if (!id || !vulns || vulns.retired) return [];
    const found = vulns.result?.runtimes ?? [];
    const confirmed = app.config?.runtimes?.[id] ?? {};
    const langs = new Set([...found.map((r) => r.name), ...Object.keys(confirmed), ...vulnsLib.expectedRuntimes(project.languages)]);
    return RUNTIME_ORDER.filter((l) => langs.has(l)).map((lang) => ({
      lang,
      result: found.find((r) => r.name === lang) ?? null,
      confirmed: confirmed[lang] ?? "",
    }));
  });
  let runtimeDraft = $state<Record<string, string>>({});
  let runtimeSaving = $state("");

  /** 版の項目を更新する (空なら確定を外す)。そのリポジトリを照合し直して結果に反映する */
  async function saveRuntime(lang: string, version: string) {
    if (!project.local) return;
    const key = project.key;
    const label = vulnsLib.RUNTIME_LABEL[lang] ?? lang;
    runtimeSaving = lang;
    try {
      await setRuntime(project.local.id, lang, version);
      if (project.key === key) runtimeDraft = { ...runtimeDraft, [lang]: "" };
      toast(version.trim() ? `${label} の版を ${version.trim()} にしました` : `${label} の確定を外しました`);
    } catch (e) {
      toast(errorText(e));
    } finally {
      runtimeSaving = "";
    }
  }

  async function rescan() {
    if (!project.local) return;
    const key = project.key;
    scanning = "scanning";
    scanError = "";
    unchangedSince = null;
    try {
      await scanVulns(project.local.id, true);
    } catch (e) {
      if (project.key === key) scanError = errorText(e);
    } finally {
      scanning = "";
    }
  }

  const MODE_LABEL: Record<string, string> = {
    online: "オンライン (api.osv.dev)",
    offline: "手元の脆弱性 DB",
  };
  const VISIBILITY_NOTE: Record<string, string> = {
    public: "公開リポジトリなので、オンライン (api.osv.dev) で照合します。",
    private: "非公開リポジトリなので、パッケージ名を外に出さず、手元の脆弱性 DB で照合します。",
    unknown: "公開か分からない (リモートが無い・リモートの一覧に無い) ので、手元の脆弱性 DB で照合します。",
  };

  // ---- タブ ----
  const tabs = $derived(
    (
      [
        { id: "summary", label: "概要", show: true },
        { id: "git", label: "リポジトリ", show: project.kind !== "folder" },
        {
          id: "commits",
          label: "コミット",
          count: project.myCommits.length || undefined,
          show: project.commits.length > 0 || (project.kind === "local" && !project.local?.error),
        },
        { id: "claude", label: "Claude", count: project.sessions.length, show: project.sessions.length > 0 },
        // LockWatch を使う設定で、手元にあるリポジトリだけ
        {
          id: "vulns",
          label: "脆弱性",
          count: vulnFindings.length || undefined,
          show: !!app.vulns?.configured && !!project.local,
        },
        // 読み込み中は出しておき、無いと分かったら消す (タブがちらつかないように)
        { id: "readme", label: "README", show: readme.state === "loading" || readme.state === "found" },
      ] as { id: DetailTab; label: string; count?: number; show: boolean }[]
    ).filter((t) => t.show),
  );
  // 最後に開いたタブを覚える。そのプロジェクトに無いタブなら概要
  const tab = $derived(tabs.some((t) => t.id === prefs.detailTab) ? prefs.detailTab : "summary");

  function selectTab(t: DetailTab) {
    prefs.detailTab = t;
    savePrefs();
  }

  // 一覧は多いときだけ「さらに表示」
  let sessionLimit = $state(30);
  let commitLimit = $state(50);
  // 別のプロジェクトを選んだら元に戻す
  $effect(() => {
    void project.key;
    sessionLimit = 30;
    commitLimit = 50;
  });
  const sessions = $derived(project.sessions.slice(0, sessionLimit));

  // ---- セッションのログの検査 (SessionVault)。10 秒近くかかるので、押したときだけ ----
  type CheckState =
    | { state: "idle" }
    | { state: "running" }
    | { state: "done"; findings: SessionFinding[]; at: number }
    | { state: "error"; message: string };
  let check = $state<CheckState>({ state: "idle" });
  // サブフォルダで始めた会話は別のフォルダに入るので、このプロジェクトのセッションのフォルダをすべて渡す
  const projectDirs = $derived([...new Set(project.sessions.map((s) => s.projectDir).filter((d): d is string => !!d))]);
  $effect(() => {
    void project.key;
    check = { state: "idle" };
  });

  async function runCheck() {
    const key = project.key;
    check = { state: "running" };
    try {
      const findings = await api.sessionvaultVerify(projectDirs);
      if (project.key === key) check = { state: "done", findings, at: Date.now() };
    } catch (e) {
      if (project.key === key) check = { state: "error", message: errorText(e) };
    }
  }

  const CHECK_LABEL: Record<string, string> = {
    "bad-json": "読めない行",
    "truncated-tail": "最後の行が途中まで",
    "no-newline": "末尾に改行が無い",
    "dangling-parent": "会話のつながりが切れている",
    "duplicate-uuid": "同じ記録が 2 回",
    diverged: "保管庫の版と食い違う",
    "src-missing": "Claude Code から消えた (保管庫にはある)",
    unreadable: "開けない",
  };
  const SEVERITY_BADGE: Record<string, string> = { error: "high", warning: "mid", info: "info" };
  const SEVERITY_LABEL: Record<string, string> = { error: "エラー", warning: "警告", info: "情報" };
  const sessionTitle = (id: string | null) =>
    (id && project.sessions.find((s) => s.id === id)?.title) || (id ? id.slice(0, 8) + "…" : "(セッション外)");
  const findingCounts = $derived.by(() => {
    if (check.state !== "done") return [];
    const found = check.findings;
    return (["error", "warning", "info"] as const)
      .map((sev) => [sev, found.filter((f) => f.severity === sev).length] as const)
      .filter(([, n]) => n > 0);
  });
  const commitSource = $derived(showAllCommits ? project.commits : project.myCommits);
  const commits = $derived(commitSource.slice(0, commitLimit));

  // ---- 期間より前のコミット (git から 10 件ずつ) ----
  const PAGE = 10;
  let older = $state<Commit[]>([]);
  let olderDone = $state(false);
  let olderLoading = $state(false);
  let olderError = $state("");

  // 別のプロジェクト・「他の人の分も」を切り替えたら読み直す
  $effect(() => {
    void project.key;
    void showAllCommits;
    older = [];
    olderDone = false;
    olderError = "";
  });

  /** 期間内のコミットを出し切ったら、git から続きを読む */
  const windowDone = $derived(commits.length >= commitSource.length);

  async function loadOlder() {
    if (!project.path) return;
    olderLoading = true;
    olderError = "";
    try {
      // 取り込みと同じ並びなので、表示済みの件数だけ飛ばせば続きになる
      const got = await api.repoLog(project.path, commitSource.length + older.length, PAGE, !showAllCommits);
      const seen = new Set([...commitSource, ...older].map((c) => c.hash));
      older = [...older, ...got.filter((c) => !seen.has(c.hash))];
      if (got.length < PAGE) olderDone = true;
    } catch (e) {
      olderError = errorText(e);
    } finally {
      olderLoading = false;
    }
  }
  const webLink = $derived(project.links[0] ?? null);


  async function trust() {
    if (!project.path) return;
    if (
      !confirm(
        `${project.path} を git の safe.directory に追加します。\n` +
          `(ユーザーのグローバル設定 ~/.gitconfig に書き込みます。自分のフォルダであることを確認してから進めてください)`,
      )
    )
      return;
    try {
      await api.trustRepo(project.path);
      toast("safe.directory に追加しました");
      await refresh(false);
    } catch (e) {
      toast(errorText(e));
    }
  }

  function when(s: string | null): string {
    const t = toMs(s);
    return t == null ? "-" : relative(t, now);
  }

  function sessionSpan(start: string | null, end: string | null): string {
    const a = toMs(start);
    const b = toMs(end);
    if (a == null || b == null) return "";
    const sameDay = dayKey(a) === dayKey(b);
    return sameDay
      ? `${formatDayLabel(dayKey(a))} ${formatTime(a)}〜${formatTime(b)}`
      : `${formatDateTime(a)} 〜 ${formatDateTime(b)}`;
  }
</script>

<aside class="detail">
  <div class="head">
    <div class="title">
      <h2><StarButton {project} big /> <RepoIcon name={project.name} path={project.path} size={26} /> {project.name}</h2>
      <button class="ghost" onclick={onclose} aria-label="閉じる">閉じる</button>
    </div>
    {#if project.path}<div class="mono muted path">{project.path}</div>{/if}
    {#if project.languages.length}<div class="muted small">言語: {project.languages.join(" · ")}</div>{/if}
    <ProjectActions {project} />
    <LinkBar items={bar} running={devRunning} waiting={devWaiting} ondev={(i) => startDev(i)} onedit={goEditLinks} />
  </div>

  <div class="tabs" role="tablist">
    {#each tabs as t (t.id)}
      <button role="tab" class="tab" class:on={tab === t.id} aria-selected={tab === t.id} onclick={() => selectTab(t.id)}>
        {t.label}{#if t.count != null}<span class="count num">{t.count}</span>{/if}
      </button>
    {/each}
  </div>

  <div class="body">
    {#if tab === "summary"}
    <section>
      <h3>タグ</h3>
      {#if project.tags.length}
        <div class="tags">
          {#each project.tags as t (t)}
            <span class="tag-chip">
              {t}
              <button class="x" onclick={() => removeTag(t)} aria-label="タグ {t} を外す">×</button>
            </span>
          {/each}
        </div>
      {/if}
      <div class="tag-add">
        <input
          type="text"
          list="tag-choices"
          placeholder="仕事/客先/案件 (3 階層まで)"
          bind:value={newTag}
          oninput={() => (tagError = "")}
          onkeydown={(e) => e.key === "Enter" && !e.isComposing && addTag()}
        />
        <button onclick={addTag} disabled={!newTag.trim()}>追加</button>
        <datalist id="tag-choices">
          {#each tagChoices as t (t)}<option value={t}></option>{/each}
        </datalist>
      </div>
      {#if tagError}<p class="small err">{tagError}</p>{/if}
    </section>

    <section bind:this={linksSection}>
      <h3>
        関連ページ
        {#if linkEdit}
          <button class="small-btn primary" onclick={saveLinkEdit}>保存</button>
          <button class="small-btn" onclick={() => ((linkEdit = null), (linkError = ""))}>やめる</button>
        {:else if links.length}
          <button class="small-btn" onclick={startLinkEdit} title="名前・URL・並び順を変える">編集</button>
        {/if}
        {#if !linkEdit}
          {#if canMakeFile}
            <button
              class="small-btn"
              onclick={() => (makingFile = true)}
              title="{api.PROJECT_FILE} (リポジトリに書く関連ページと開発サーバー) を、見つけた設定から作る"
            >＋ 雛形</button>
          {/if}
          <button class="small-btn" onclick={copyRule} title="{api.PROJECT_FILE} の書き方を Claude に伝える決まりを写す (CLAUDE.md に貼る)">⧉ ルール</button>
        {/if}
      </h3>
      {#if projectFile && (projectFile.links.length || projectFile.dev.length || projectFile.problems.length)}
        <ul class="plain links">
          {#each projectFile.dev as d, i (i)}
            <li>
              {#if d.url}
                <button class="page" onclick={() => openLink(d.url!)} title="{d.url} をブラウザで開く{d.command ? `\n起動のコマンド: ${d.command}` : ''}">
                  <span class="dev-mark" aria-hidden="true">▶</span>
                  <span class="page-title">{d.name}</span>
                  <span class="muted small">{hostOf(d.url)}</span>
                </button>
              {:else}
                <span class="page plain-row" title="URL が書いてないので開けません">
                  <span class="dev-mark" aria-hidden="true">▶</span>
                  <span class="page-title">{d.name}</span>
                </span>
              {/if}
              {#if d.url && devRunning[d.url]}
                <span class="state-tag on" title="{d.url} のポートで動いています">● 動作中</span>
              {:else if d.url && devWaiting === d.url}
                <span class="state-tag" title="ポートが開くのを待っています">起動中…</span>
              {:else if d.command}
                <button class="run" onclick={() => startDev(i)} title="端末で {d.command} を動かす{d.url ? '。ポートが開いたらブラウザで開く' : ''}">▶ 起動</button>
              {/if}
              <span class="file-tag" title="{d.file} に書いてあります (アプリでは変えられません){d.command ? `\n起動のコマンド: ${d.command}` : ''}">{d.file}</span>
            </li>
          {/each}
          {#each projectFile.links as l (l.url)}
            <li>
              <button class="page" onclick={() => openLink(l.url)} title="{l.url} をブラウザで開く">
                {#await api.linkIcon(l.url, true)}
                  <span class="favicon"></span>
                {:then src}
                  {#if src}<img class="favicon" {src} alt="" />{:else}<span class="favicon none"></span>{/if}
                {/await}
                <span class="page-title">{l.name}</span>
                <span class="muted small">{hostOf(l.url)}</span>
              </button>
              <span class="file-tag" title="{l.file} に書いてあります (アプリでは変えられません)">{l.file}</span>
            </li>
          {/each}
        </ul>
        {#each projectFile.problems as p (p)}<p class="small err">{p}</p>{/each}
      {/if}
      {#if linkEdit}
        <ul class="plain link-edit">
          {#each linkEdit as l, i}
            <li>
              <div class="fields">
                <input type="text" placeholder="名前 (空ならホスト名)" aria-label="名前" bind:value={l.title} />
                <input type="text" class="mono" placeholder="URL" aria-label="URL" bind:value={l.url} oninput={() => (linkError = "")} />
              </div>
              <button onclick={() => moveLink(i, -1)} disabled={i === 0} title="上へ" aria-label="上へ">↑</button>
              <button onclick={() => moveLink(i, 1)} disabled={i === linkEdit!.length - 1} title="下へ" aria-label="下へ">↓</button>
              <button onclick={() => linkEdit!.splice(i, 1)} title="外す (保存で反映)">外す</button>
            </li>
          {/each}
        </ul>
        {#if linkError}<p class="small err">{linkError}</p>{/if}
      {:else}
      {#if links.length}
        <ul class="plain links">
          {#each links as l (l.url)}
            <li>
              <button class="page" onclick={() => openLink(l.url)} title="{l.url} をブラウザで開く">
                {#await api.linkIcon(l.url)}
                  <span class="favicon"></span>
                {:then src}
                  {#if src}<img class="favicon" {src} alt="" />{:else}<span class="favicon none"></span>{/if}
                {/await}
                <span class="page-title">{l.title}</span>
                <span class="muted small">{hostOf(l.url)}</span>
              </button>
              <button class="x" onclick={() => removeLink(l.url)} title="外す" aria-label="関連ページ {l.title} を外す">×</button>
            </li>
          {/each}
        </ul>
      {/if}
      <div class="link-add">
        <input
          type="text"
          class="mono"
          placeholder="URL (管理画面・ドキュメントなど)"
          bind:value={linkUrl}
          oninput={() => (linkError = "")}
          onchange={suggestTitle}
          onpaste={() => setTimeout(suggestTitle)}
          onkeydown={(e) => e.key === "Enter" && !e.isComposing && (linkTitle.trim() ? addLink() : suggestTitle())}
        />
        <input
          type="text"
          placeholder={linkFetching ? "タイトルを取っています…" : "名前 (空ならホスト名)"}
          bind:value={linkTitle}
          onkeydown={(e) => e.key === "Enter" && !e.isComposing && addLink()}
        />
        <button onclick={addLink} disabled={!linkUrl.trim() || linkFetching}>追加</button>
      </div>
      {#if linkError}<p class="small err">{linkError}</p>{/if}
      {/if}
    </section>

    {#if project.leftovers.length}
      <section>
        <h3>取り残し</h3>
        <ul class="plain">
          {#each project.leftovers as l (l.kind)}
            <li>
              <span class="badge {l.severity}">{l.label}</span>
              {#if l.detail}<span class="muted small">{l.detail}</span>{/if}
            </li>
          {/each}
        </ul>
        {#if project.leftovers.some((l) => l.kind === "dubious")}
          <p class="small">
            git がフォルダの所有者を確認できないため読めません。自分のフォルダなら、safe.directory に追加すると読めるようになります。
          </p>
          <button onclick={trust}>safe.directory に追加</button>
        {/if}
        {#if r?.error && !project.leftovers.some((l) => l.kind === "dubious")}
          <pre class="small">{r.error}</pre>
        {/if}
      </section>
    {/if}

    <section>
      {#if project.hidden}
        <button onclick={() => setHidden(project.prefKey, false)}>表示に戻す</button>
      {:else}
        <button onclick={() => setHidden(project.prefKey, true)} title="状態タブの「非表示」で見られます。履歴・グラフ・日報には出なくなります">非表示にする</button>
      {/if}
    </section>
    {/if}

    {#if tab === "git"}
    {#if r && !r.error}
      <section>
        <h3>
          未コミットの変更
          <button class="small-btn" onclick={rereadRepo} disabled={app.busy || !!app.pulling} title="このリポジトリの状態を git から読み直す">
            {rereading ? "読み直しています…" : "読み直す"}
          </button>
        </h3>
        <p class="wt">
          {#if dirtyCount === 0}
            <span class="badge good">ありません</span>
          {:else}
            {#if r.conflicted}<span class="badge high">競合 {r.conflicted}</span>{/if}
            {#if r.staged}<span class="badge mid">ステージ済み {r.staged}</span>{/if}
            {#if r.modified}<span class="badge mid">変更 {r.modified}</span>{/if}
            {#if r.untracked}<span class="badge low">未追跡 {r.untracked}</span>{/if}
            {#if r.dirtyModifiedAt}<span class="muted small">最後の変更 {when(r.dirtyModifiedAt)}</span>{/if}
          {/if}
          {#if r.stashes}<span class="badge low">stash {r.stashes}</span>{/if}
        </p>
      </section>

      <section>
        <h3>
          取り込み (pull)
          <button
            class="small-btn"
            class:primary={(r.behind > 0 || !!r.remoteNew) && !pullBlocked}
            onclick={() => pullRepo(r.path, project.name)}
            disabled={!!pullBlocked || !!app.pulling || app.busy}
            title="git pull --ff-only。早送りだけをして、マージコミットは作らない"
          >
            {pulling ? "取り込んでいます…" : "pull する"}
          </button>
        </h3>
        {#if pullBlocked}
          <p class="muted small">{pullBlocked}</p>
        {:else}
          <p class="small">
            <span class="mono">{r.upstream}</span> から
            {#if r.behind}<span class="badge info">未取り込み {r.behind}</span>{:else}<span class="muted">未取り込みなし</span>{/if}
            <span class="muted">(最後の fetch {when(r.lastFetchAt)} の時点。pull のときに取り直す)</span>
          </p>
          {#if r.remoteNew}
            <p class="small">
              <span class="badge info">取り込み待ち</span>
              リモートの <span class="mono">{r.remoteNew.branch}</span> の先頭
              <span class="mono">{r.remoteNew.head.slice(0, 7)}</span>
              {#if r.remoteNew.at}<span class="muted">({when(r.remoteNew.at)})</span>{/if}
              が、まだ手元にありません
              <span class="muted">(リモートの一覧を更新した時点)</span>
            </p>
          {/if}
          {#if dirtyCount}
            <p class="muted small">
              未コミットの変更があります。取り込むファイルと重ならなければそのまま残り、重なるときは git が何も変えずに止めます (変更は失われません)。
            </p>
          {/if}
        {/if}
        {#if pullResult?.ok}<p class="small"><span class="badge good">{pullResult.text}</span></p>{/if}
        {#if pullResult && !pullResult.ok}<p class="err small pre">{pullResult.text}</p>{/if}
      </section>

      <section>
        <h3>ブランチ</h3>
        <dl>
          <dt>現在</dt>
          <dd class="mono">{r.branch ?? "(detached)"}{r.head ? ` @ ${r.head.slice(0, 8)}` : ""}</dd>
          <dt>追跡先</dt>
          <dd class="mono">
            {r.upstream ?? "なし"}
            {#if r.upstream}<span class="muted"> (未 push {r.ahead} / 未取り込み {r.behind})</span>{/if}
          </dd>
          <dt>既定</dt>
          <dd class="mono">{r.defaultBranch ?? "-"}</dd>
          <dt>最後の fetch</dt>
          <dd>{when(r.lastFetchAt)}</dd>
          <dt>最新コミット</dt>
          <dd>{when(r.lastCommitAt)}</dd>
        </dl>
        {#if r.branches.length}
          <table>
            <thead><tr><th>ブランチ</th><th>状態</th><th>最新</th></tr></thead>
            <tbody>
              {#each r.branches as b (b.name)}
                <tr>
                  <td class="mono">{b.name}</td>
                  <td class="small">
                    {[
                      b.merged ? "マージ済み" : "未マージ",
                      b.gone ? "リモートで削除済み" : b.upstream ? null : "upstream なし",
                      b.ahead ? `未 push ${b.ahead}` : null,
                    ]
                      .filter(Boolean)
                      .join(" / ")}
                  </td>
                  <td class="small muted">{when(b.lastCommitAt)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        {/if}
      </section>
    {/if}

    {#if r?.error}<p class="muted small">git の状態を読めません。概要タブを見てください。</p>{/if}
    {#if project.kind !== "folder"}
      <section>
        <h3>リモート</h3>
        <div class="remotes">
          <RemoteBadges links={project.links} />
        </div>
        {#each project.remotes as rr (rr.key)}
          <p class="small muted">
            {rr.fullName}
            {#if rr.private}(非公開){/if}
            {#if rr.archived}(アーカイブ){/if}
            {#if rr.pushedAt || rr.updatedAt}/ 最終 push {when(rr.pushedAt ?? rr.updatedAt)}{/if}
            {#if rr.description}<br />{rr.description}{/if}
          </p>
        {/each}
      </section>
    {/if}

    {/if}

    {#if tab === "claude"}
      <section>
        <h3>
          ログの検査
          <button class="small-btn" onclick={runCheck} disabled={check.state === "running" || projectDirs.length === 0}>
            {check.state === "running" ? "検査中…" : check.state === "done" ? "もう一度" : "検査する"}
          </button>
        </h3>
        {#if check.state === "idle"}
          <p class="muted small">
            SessionVault で、このプロジェクトのセッションのログが壊れていないか (読めない行・途中で切れた行・会話のつながり)、
            保管庫の版と食い違っていないかを調べます。ログは書き換えません。
          </p>
        {:else if check.state === "error"}
          <p class="err small">{check.message}</p>
        {:else if check.state === "done"}
          {#if check.findings.length === 0}
            <p class="small"><span class="badge good">問題なし</span> <span class="muted">{formatTime(check.at)}</span></p>
          {:else}
            <p class="small">
              {#each findingCounts as [sev, n]}<span class="badge {SEVERITY_BADGE[sev]}">{SEVERITY_LABEL[sev]} {n}</span> {/each}
              <span class="muted">{formatTime(check.at)}</span>
            </p>
            <ul class="findings">
              {#each check.findings as f, i (i)}
                <li>
                  <span class="badge {SEVERITY_BADGE[f.severity]}">{CHECK_LABEL[f.check] ?? f.check}</span>
                  <span class="small">{sessionTitle(f.session)}</span>
                  <div class="muted small mono">{f.path}{f.line ? `:${f.line}` : ""} {f.detail}</div>
                </li>
              {/each}
            </ul>
            {#if check.findings.some((f) => f.severity === "error")}
              <p class="muted small">直すときは SessionVault の repair / restore を使います (Claude Code で開いていないときに)。</p>
            {/if}
          {/if}
        {/if}
      </section>

      <section>
        <h3>Claude のセッション <span class="muted small">{project.sessions.length} 件 (新しい順)</span></h3>
        <ul class="sessions">
          {#each sessions as s (s.id)}
            <li class:auto={!s.interactive}>
              <div class="s-head">
                <button class="s-title" onclick={() => openTranscript(s)} title="会話の全文を見る">{s.title ?? "(無題)"}</button>
                {#if !s.interactive}<span class="host">自動</span>{/if}
                <span class="s-actions">
                  <button class="small-btn" onclick={() => openTranscript(s)}>全文</button>
                  {#if s.interactive && s.cwd}
                    <button class="small-btn" onclick={() => resumeSession(s, false)} title="端末で claude -r を実行して続ける">再開</button>
                  {/if}
                </span>
              </div>
              <div class="muted small">
                {sessionSpan(s.startedAt, s.endedAt)} / プロンプト {s.promptCount} 回
                {#if s.gitBranch}/ <span class="mono">{s.gitBranch}</span>{/if}
              </div>
              {#if s.firstPrompt}<div class="small"><span class="muted">最初:</span> {s.firstPrompt}</div>{/if}
              {#if s.lastPrompt && s.lastPrompt !== s.firstPrompt}
                <div class="small"><span class="muted">最後:</span> {s.lastPrompt}</div>
              {/if}
              {#if s.lastReply}
                <div class="reply small">{s.lastReply}</div>
              {/if}
            </li>
          {/each}
        </ul>
        {#if project.sessions.length > sessions.length}
          <button class="more" onclick={() => (sessionLimit += 30)}>さらに表示 (残り {project.sessions.length - sessions.length} 件)</button>
        {/if}
      </section>
    {/if}

    {#if tab === "commits"}
      <section>
        <h3>
          最近のコミット
          <label class="check small muted">
            <input type="checkbox" bind:checked={showAllCommits} /> 他の人の分も
          </label>
        </h3>
        <ul class="plain commits">
          {#each [...commits, ...(windowDone ? older : [])] as c (c.hash)}
            <li>
              <span class="muted small num">{formatDateTime(toMs(c.at) ?? 0)}</span>
              <span class="subject">{c.subject}</span>
              {#if showAllCommits}<span class="muted small">{c.authorName}</span>{/if}
            </li>
          {:else}
            {#if olderDone}
              <li class="muted small">{showAllCommits ? "コミットはありません" : "自分のコミットはありません"}</li>
            {:else}
              <li class="muted small">
                過去 {app.config?.historyDays ?? 365} 日の{showAllCommits ? "" : "自分の"}コミットはありません。下のボタンで、それより前を読めます
              </li>
            {/if}
          {/each}
        </ul>
        {#if !windowDone}
          <button class="more" onclick={() => (commitLimit += 50)}>さらに表示 (残り {commitSource.length - commits.length} 件)</button>
        {:else if olderError}
          <p class="small err">{olderError}</p>
        {:else if !olderDone}
          <button class="more" onclick={loadOlder} disabled={olderLoading}>
            {olderLoading ? "読んでいます…" : `次の ${PAGE} 件を読む${older.length ? "" : " (それより前のコミット)"}`}
          </button>
        {:else if commits.length || older.length}
          <p class="muted small">これより前のコミットはありません</p>
        {/if}
      </section>
    {/if}

    {#if tab === "vulns"}
      <section>
        <h3>
          脆弱性
          <button class="small-btn" onclick={runScan} disabled={!!scanning || !vulns || vulns.retired} title="LockWatch で、このリポジトリだけ照合し直す">
            {scanning === "checking" ? "確かめています…" : scanning === "scanning" ? "調べています…" : "今すぐ調べる"}
          </button>
          {#if vulns && project.local}
            {@const localId = project.local.id}
            <button
              class="small-btn"
              onclick={() => setRetired(localId, !vulns.retired)}
              title={vulns.retired
                ? "LockWatch の照合に戻す"
                : "更新しないと決めたプロジェクトに付ける。LockWatch で照合せず、社員向けの一覧では「廃止」の欄に名前だけ出す"}
              >{vulns.retired ? "廃止をやめる" : "廃止にする"}</button
            >
          {/if}
        </h3>
        {#if unchangedSince}
          <div class="notice small">
            <p>
              前回の照合 ({when(unchangedSince)}) から、lock ファイルも脆弱性 DB も変わっていません。下の結果がそのまま最新です。
              そのあとに公表された脆弱性も拾うなら、照合し直してください。
            </p>
            <button class="small-btn" onclick={() => (unchangedSince = null)}>この結果のまま</button>
            <button class="small-btn" onclick={rescan}>もう一度照合する</button>
          </div>
        {/if}
        {#if app.vulns?.error}
          <p class="err small">{app.vulns.error}</p>
        {:else if !vulns}
          <p class="muted small">このリポジトリは LockWatch の対象にありません (非表示にしたものは対象外です)。</p>
        {:else if vulns.retired}
          <p class="small"><span class="badge low">廃止</span> 更新しないと決めたプロジェクトです。LockWatch で照合しません。</p>
          {#if vulns.share}
            <p class="muted small">社員向けの一覧では「{vulns.share}」の「廃止」の欄に名前だけ出ます。</p>
          {/if}
        {:else}
          <p class="muted small">{VISIBILITY_NOTE[vulns.visibility]}</p>
          <p class="muted small">
            {vulns.share ? `社員向けの一覧に「${vulns.share}」として載せます。` : "社員向けの一覧には載せません (上の「脆弱性」タブの「社員向けに載せる場所」に当てはまらないため)。"}
          </p>
          {@const lws = app.lockwatchStatus}
          {#if lws?.osvScanner.error}
            <p class="small"><span class="badge high">osv-scanner が使えません</span> {lws.osvScanner.error}</p>
          {/if}
          {#if lws?.task.registered === false}
            <p class="small muted">
              LockWatch の定期実行が登録されていないので、全体の照合は「今すぐ調べる」を押したものだけです。
            </p>
          {/if}
          {#if lws?.osvScanner.error || lws?.task.registered === false}
            <button class="small-btn" onclick={openLockwatchSettings}>上の「脆弱性」タブを開く</button>
          {/if}
          {#if scanError}<p class="err small">{scanError}</p>{/if}
          {#if runtimeRows.length}
            <div class="runtimes small">
              <p>
                <strong>言語</strong>
                <span class="muted">言語そのもの (PHP・Node.js) のサポート終了と修正版。版を上げたら、ここの版を更新してください</span>
              </p>
              {#each runtimeRows as row (row.lang)}
                {@const r = row.result}
                <div class="rt">
                  <span class="rt-name">{vulnsLib.RUNTIME_LABEL[row.lang]}</span>
                  {#if r}
                    <span class="mono">{r.version}</span>
                    <span class="host">{r.confirmed ? "確定" : r.lowerBound ? "推定 (下限)" : "推定"}</span>
                    {#if r.status === "ended"}
                      <span class="badge high">サポート終了 ({r.eol})</span>
                    {:else if r.status === "soon"}
                      <span class="badge mid">終了が近い ({r.eol} まで)</span>
                    {/if}
                    {#if r.security.length}
                      <span class="badge high">修正版あり</span>
                      <span><span class="mono">{r.upgradeTo}</span> に上げる (この版より後のセキュリティリリース {r.security.length} 件。最新 {r.security[r.security.length - 1].date ?? "-"})</span>
                    {:else if r.exact && r.status === "ended" && !r.upgradeTo}
                      <span class="muted">この系列の最後の版です (これ以上の修正は出ません)</span>
                    {:else if r.exact && r.status !== "unknown" && !r.upgradeTo}
                      <span class="badge good">最新</span>
                    {:else if r.exact && r.upgradeTo}
                      <span class="muted"><span class="mono">{r.upgradeTo}</span> が出ています (セキュリティリリースではない)</span>
                    {:else if !r.exact && r.latest}
                      <span class="muted">系列の最新は <span class="mono">{r.latest}</span>。動かしている版を入れると、修正版の有無が分かります</span>
                    {/if}
                    <div class="muted">{r.source}</div>
                  {:else if row.confirmed}
                    <span class="mono">{row.confirmed}</span> <span class="host">確定</span>
                    <span class="muted">結果は次の照合で出ます</span>
                  {:else}
                    <span class="muted">版が分かりません。動かしている版を入れてください</span>
                  {/if}
                  <div class="rt-edit">
                    <input
                      type="text"
                      class="mono"
                      placeholder={row.lang === "php" ? "例: 8.2.20" : "例: 22.23.1"}
                      aria-label="{vulnsLib.RUNTIME_LABEL[row.lang]} の版"
                      bind:value={runtimeDraft[row.lang]}
                      onkeydown={(e) => e.key === "Enter" && (runtimeDraft[row.lang] ?? "").trim() && saveRuntime(row.lang, runtimeDraft[row.lang])}
                    />
                    <button
                      class="small-btn"
                      onclick={() => saveRuntime(row.lang, runtimeDraft[row.lang] ?? "")}
                      disabled={!!runtimeSaving || !(runtimeDraft[row.lang] ?? "").trim()}
                      >{runtimeSaving === row.lang ? "反映しています…" : "版を更新"}</button
                    >
                    {#if row.confirmed}
                      <button class="small-btn" onclick={() => saveRuntime(row.lang, "")} disabled={!!runtimeSaving}>確定を外す</button>
                    {/if}
                  </div>
                </div>
              {/each}
            </div>
          {/if}
          {@const res = vulns.result}
          {#if !res}
            <p class="small">まだ照合していません。「今すぐ調べる」か、LockWatch の定期実行を待ってください。</p>
          {:else if res.status === "error"}
            <p class="small"><span class="badge high">照合できません</span></p>
            <pre class="small">{res.error}</pre>
          {:else if res.status === "no-lockfile"}
            <p class="small"><span class="badge low">lock ファイルなし</span></p>
            <p class="muted small">
              git が管理している lock ファイル (package-lock.json・pnpm-lock.yaml・uv.lock・Cargo.lock など) がありません。
              lock ファイルの無いプロジェクトは、LockWatch では調べられません。
            </p>
          {:else}
            <p class="small">
              {#if vulnAll.length === 0}
                <span class="badge good">見つかりません</span>
              {:else}
                {#each vulnsLib.counts(vulnFindings) as [sev, n] (sev)}
                  <span class="badge {vulnsLib.SEVERITY_BADGE[sev]}">{vulnsLib.SEVERITY_LABEL[sev]} {n}</span>
                {/each}
              {/if}
              <span class="muted">{when(res.scannedAt)} / {MODE_LABEL[res.mode] ?? res.mode}</span>
            </p>
            <p class="muted small mono">{res.lockfiles.join(", ")}</p>
            {#if project.local && (vulnAll.some((f) => !f.informational) || res.runtimes.some(vulnsLib.runtimeAttention))}
              <AssessBlock repoId={project.local.id} visibility={vulns.visibility} {now} />
            {/if}
            {#if vulnChoices.length}
              <div class="hide-row small">
                <span class="muted">隠す:</span>
                {#each vulnChoices as k (k)}
                  <label class="check">
                    <input type="checkbox" checked={prefs.vulnHide.includes(k)} onchange={() => toggleHide(k)} />
                    {vulnsLib.choiceLabel(k)}
                  </label>
                {/each}
              </div>
            {/if}
            <ul class="findings">
              {#each vulnFindings as f (f.lockfile + f.package + f.version + f.id)}
                {@const judged = vulnsLib.judgmentOf(vulnJudge, f)}
                <li>
                  <span class="badge {vulnsLib.SEVERITY_BADGE[f.severity]}">{vulnsLib.SEVERITY_LABEL[f.severity]}</span>
                  <span class="mono">{f.package} {f.version}</span>
                  {#if f.malicious}<span class="badge high">{vulnsLib.MALICIOUS_LABEL}</span>{/if}
                  {#if f.informational}<span class="host">{vulnsLib.choiceLabel(f.informational)}</span>{/if}
                  {#if isNewVuln(f.package, f.id)}<span class="host new">新しく出た</span>{/if}
                  {#if judged}<JudgeTag judgment={judged} />{/if}
                  <div class="small">
                    <button class="link mono" onclick={() => api.openUrl(`https://osv.dev/vulnerability/${encodeURIComponent(f.id)}`)} title="osv.dev で詳しく見る">{f.id}</button>
                    {#if f.fixed.length}<span class="muted">直る版</span> <span class="mono">{f.fixed.join(", ")}</span>{:else}<span class="muted">直る版なし</span>{/if}
                    {#if f.published}<span class="muted">発行日</span> <span class="mono">{f.published.slice(0, 10)}</span>{/if}
                  </div>
                  {#if f.summary}<div class="small">{f.summary}</div>{/if}
                  <div class="muted small mono">{f.lockfile}</div>
                </li>
              {/each}
            </ul>
            {#if vulnHiddenCount}<p class="muted small">{vulnHiddenCount} 件を隠しています</p>{/if}
            {#if res.notices.length}
              <p class="small">
                <span class="badge mid">注意 {res.notices.length}</span>
                <span class="muted">脆弱性の照合とは別に、lock ファイルを読んで分かったこと</span>
              </p>
              <ul class="findings">
                {#each res.notices as n (n.lockfile + n.kind + n.package + n.version + n.detail)}
                  <li>
                    <span class="host">{vulnsLib.noticeLabel(n.kind)}</span>
                    {#if n.package}<span class="mono">{n.package} {n.version}</span>{/if}
                    {#if n.fresh}<span class="host new">新しく出た</span>{/if}
                    <div class="small">{vulnsLib.noticeText(n)}</div>
                    <div class="muted small mono">{n.lockfile}</div>
                  </li>
                {/each}
              </ul>
            {/if}
          {/if}
        {/if}
      </section>
    {/if}

    {#if tab === "readme"}
      {#if readme.state === "found"}
        <ReadmeView readme={readme.readme} link={webLink} />
      {:else if readme.state === "loading"}
        <p class="muted">読み込んでいます…</p>
      {/if}
    {/if}
  </div>
{#if makingFile && project.path && projectFile}
  <ProjectFileDialog
    path={project.path}
    {links}
    found={projectFile.found}
    onclose={() => (makingFile = false)}
    oncreated={() => fileNonce++}
  />
{/if}
{#if confirmDev}
  <DevStartDialog dev={confirmDev.dev} folder={confirmDev.folder} onclose={() => (confirmDev = null)} onstart={approveAndStart} />
{/if}
</aside>

<style>
  .detail {
    width: 480px;
    flex: none;
    border-left: 1px solid var(--line);
    background: var(--surface);
    display: flex;
    flex-direction: column;
    min-height: 0;
  }

  .head {
    padding: 12px 16px;
    border-bottom: 1px solid var(--line);
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .title {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .title h2 {
    margin: 0;
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .path {
    font-size: 11.5px;
    word-break: break-all;
  }

  /* タブ: 選んでいるものは下線と太字で、はっきり分かるように */
  .tabs {
    display: flex;
    gap: 2px;
    padding: 0 10px;
    border-bottom: 1px solid var(--line);
    flex: none;
  }

  .tab {
    border: none;
    border-radius: 0;
    background: transparent;
    padding: 7px 10px 6px;
    color: var(--muted);
    border-bottom: 2px solid transparent;
    margin-bottom: -1px;
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }

  .tab:hover:not(:disabled) {
    background: var(--hover);
    color: var(--ink);
  }

  .tab.on {
    color: var(--ink);
    font-weight: 600;
    border-bottom-color: var(--accent);
  }

  .count {
    font-size: 11px;
    font-weight: 400;
    color: var(--ink-2);
    background: var(--surface-2);
    border-radius: 999px;
    padding: 0 6px;
  }

  .more {
    margin-top: 8px;
  }

  .body {
    overflow-y: auto;
    padding: 12px 16px 24px;
    display: flex;
    flex-direction: column;
    gap: 18px;
  }

  h3 {
    display: flex;
    align-items: baseline;
    gap: 8px;
  }

  .small {
    font-size: 12px;
  }

  .plain {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .plain li {
    display: flex;
    gap: 6px;
    align-items: baseline;
    flex-wrap: wrap;
  }

  dl {
    display: grid;
    grid-template-columns: 90px 1fr;
    gap: 2px 8px;
    margin: 0 0 8px;
  }

  dt {
    color: var(--muted);
  }

  dd {
    margin: 0;
  }

  table {
    width: 100%;
    border-collapse: collapse;
  }

  th,
  td {
    text-align: left;
    padding: 3px 6px 3px 0;
    border-bottom: 1px solid var(--line);
    vertical-align: top;
  }

  th {
    font-weight: 500;
    color: var(--muted);
    font-size: 12px;
  }

  .sessions {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .sessions li {
    border-left: 2px solid var(--accent);
    padding-left: 10px;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .sessions li.auto {
    border-left-color: var(--line-strong);
  }

  .s-head {
    display: flex;
    gap: 6px;
    align-items: baseline;
  }

  /* タイトルを押すと全文。見た目はリンク風の太字 */
  .s-title {
    border: none;
    background: transparent;
    padding: 0;
    font-weight: 600;
    text-align: left;
    white-space: normal;
  }

  .s-title:hover:not(:disabled) {
    background: transparent;
    color: var(--accent);
    text-decoration: underline;
  }

  .s-actions {
    margin-left: auto;
    display: inline-flex;
    gap: 4px;
    flex: none;
  }

  .runtimes {
    margin: 6px 0;
    padding: 6px 10px;
    border: 1px solid var(--line);
    border-radius: var(--radius);
  }

  .runtimes p {
    margin: 0 0 2px;
  }

  .rt {
    padding: 5px 0;
    border-top: 1px solid var(--line);
  }

  .rt-name {
    font-weight: 600;
    margin-right: 4px;
  }

  .rt-edit {
    display: flex;
    gap: 6px;
    align-items: center;
    margin-top: 3px;
  }

  .rt-edit input {
    width: 9em;
  }

  .small-btn {
    font-size: 12px;
    padding: 1px 8px;
  }

  /* リポジトリタブ: 未コミットの変更の札 */
  .wt {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 6px;
    margin: 0;
  }

  /* git の文は改行ごと出す */
  .pre {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .host {
    font-size: 11px;
    color: var(--ink-2);
    border: 1px solid var(--line-strong);
    border-radius: 4px;
    padding: 0 5px;
  }

  .tags {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin-bottom: 6px;
  }

  .tag-chip {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    font-size: 12px;
    padding: 1px 2px 1px 8px;
    border-radius: 4px;
    border: 1px solid var(--line-strong);
    background: var(--surface-2);
  }

  .tag-chip .x {
    border: none;
    background: transparent;
    padding: 0 5px;
    line-height: 1.2;
    color: var(--ink-2);
  }

  .tag-add {
    display: flex;
    gap: 6px;
  }

  .links {
    margin-bottom: 6px;
  }

  .links li {
    flex-wrap: nowrap;
    align-items: stretch;
  }

  /* 押せば開くと分かるように、行ごとに枠のあるボタンにする */
  .links .page {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    text-align: left;
  }

  .page-title {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .links .page .small {
    margin-left: auto;
    flex: none;
  }

  .favicon {
    width: 16px;
    height: 16px;
    flex: none;
    object-fit: contain;
  }

  /* アイコンが無いサイトは、同じ大きさの丸で場所をそろえる */
  .favicon.none {
    border-radius: 50%;
    background: var(--surface-2);
    border: 1px solid var(--line);
    box-sizing: border-box;
  }

  /* URL の無い開発サーバー: 押せないので枠を付けない */
  .links .plain-row {
    border: 1px solid transparent;
    padding: 4px 10px;
    cursor: default;
  }

  .dev-mark {
    width: 16px;
    flex: none;
    text-align: center;
    font-size: 11px;
    color: var(--accent);
  }

  .links .run {
    flex: none;
    padding: 0 8px;
  }

  /* 開発サーバーの状態。押せない札 */
  .state-tag {
    align-self: center;
    flex: none;
    font-size: 11px;
    color: var(--ink-2);
    cursor: default;
  }

  .state-tag.on {
    color: var(--st-good);
  }

  /* どのファイルに書いてあるか。押せない札なので、枠の無い平らな形にする */
  .file-tag {
    align-self: center;
    flex: none;
    font-size: 11px;
    padding: 1px 6px;
    border-radius: 3px;
    background: var(--surface-2);
    color: var(--ink-2);
    cursor: default;
  }

  .links .x {
    padding: 0 8px;
    color: var(--ink-2);
  }

  .link-edit li {
    flex-wrap: nowrap;
    align-items: center;
    padding-bottom: 6px;
    border-bottom: 1px solid var(--line);
  }

  .link-edit .fields {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .link-edit button {
    padding: 2px 8px;
  }

  .link-add {
    display: flex;
    gap: 6px;
  }

  .link-add input {
    flex: 1;
    min-width: 0;
  }

  .tag-add input {
    flex: 1;
  }

  .err {
    color: var(--st-high);
  }

  .findings {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .findings .mono {
    word-break: break-all;
  }

  /* 「今すぐ調べる」で前回から変わっていなかったときの知らせ */
  .notice {
    border: 1px solid var(--line-strong);
    background: var(--surface-2);
    border-radius: 6px;
    padding: 6px 10px 8px;
    margin-bottom: 8px;
  }

  .notice p {
    margin: 0 0 6px;
  }

  .hide-row {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 10px;
    align-items: center;
    margin-bottom: 8px;
  }

  .host.new {
    color: var(--st-high);
    border-color: var(--st-high);
  }

  /* 脆弱性の ID: 押すと osv.dev を開く */
  .link {
    border: none;
    background: transparent;
    padding: 0;
    color: var(--accent);
    text-decoration: underline;
  }

  .link:hover:not(:disabled) {
    background: transparent;
  }

  .remotes {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 4px;
    min-width: 0;
  }

  .remotes :global(.remote) {
    max-width: 100%;
  }

  .reply {
    color: var(--ink-2);
    background: var(--surface-2);
    border-radius: 4px;
    padding: 4px 8px;
    white-space: pre-wrap;
    max-height: 7.5em;
    overflow: hidden;
  }

  .commits .subject {
    flex: 1;
    min-width: 0;
  }

  pre {
    white-space: pre-wrap;
    margin: 4px 0 0;
    font-family: var(--mono);
  }

  p {
    margin: 6px 0;
  }
</style>
