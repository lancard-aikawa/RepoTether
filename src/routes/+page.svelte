<script lang="ts">
  import { onMount } from "svelte";
  import { app, prefs, init, refresh, savePrefs, startAutoRefresh, type Tab } from "$lib/store.svelte";
  import { buildProjects } from "$lib/derive";
  import { inTauri } from "$lib/api";
  import { relative, toMs } from "$lib/format";
  import StateView from "$lib/components/StateView.svelte";
  import HistoryView from "$lib/components/HistoryView.svelte";
  import GraphView from "$lib/components/GraphView.svelte";
  import ReportView from "$lib/components/ReportView.svelte";
  import SettingsView from "$lib/components/SettingsView.svelte";
  import VulnsView from "$lib/components/VulnsView.svelte";
  import { heavyOf } from "$lib/vulns";
  import { tabCount } from "$lib/tools";
  import ToolsView from "$lib/components/ToolsView.svelte";
  import InboxView from "$lib/components/InboxView.svelte";
  import { allItems, tabCount as inboxTabCount } from "$lib/inbox";
  import SessionTranscript from "$lib/components/SessionTranscript.svelte";

  const tabs: { id: Tab; label: string }[] = [
    { id: "state", label: "状態" },
    { id: "inbox", label: "新着" },
    { id: "history", label: "履歴" },
    { id: "report", label: "日報" },
    { id: "vulns", label: "脆弱性" },
    { id: "tools", label: "道具" },
    { id: "graph", label: "グラフ" },
    { id: "settings", label: "設定" },
  ];

  const projects = $derived(
    app.snapshot && app.config
      ? buildProjects(app.snapshot, app.config, { includeAutomated: prefs.includeAutomated })
      : [],
  );
  // 非表示にしたものは、状態タブの絞り込みでだけ見られる。履歴・グラフ・日報には出さない
  const visible = $derived(projects.filter((p) => !p.hidden));

  /** 脆弱性タブに出す数: 緊急・高の合計 (「隠す」で隠したものは数えない) */
  const heavyTotal = $derived(visible.reduce((n, p) => n + heavyOf(app.vulns, p.local?.id, prefs.vulnHide), 0));
  /** 道具タブに出す数: 更新できる道具とサポートが終わった道具 (ToolKeeper) */
  const toolsTotal = $derived(tabCount(app.tools?.check));

  // 相対時刻の表示を 1 分ごとに進める
  let now = $state(Date.now());

  /** 新着タブに出す数: 規則で「出す」になった未読 (薄く・隠す・済・後で・黙は数えない) */
  const inboxTotal = $derived(inboxTabCount(allItems(app.inbox), app.config?.inbox?.rules ?? [], app.inboxState, now));

  onMount(() => {
    init();
    const stopAuto = startAutoRefresh();
    const t = setInterval(() => (now = Date.now()), 60000);
    return () => {
      clearInterval(t);
      stopAuto();
    };
  });

  function selectTab(t: Tab) {
    prefs.tab = t;
    savePrefs();
  }

  /** タブが描けなかったときの説明。SvelteKit が {status, message} に包み直していることがある (元の例外はコンソールに出す) */
  function failedText(e: unknown): string {
    if (e instanceof Error) return e.message;
    const m = (e as { message?: unknown } | null)?.message;
    return typeof m === "string" ? m : String(e);
  }
</script>

<div class="shell">
  <header>
    <div class="brand">RepoTether</div>
    <div class="tabs" role="tablist">
      {#each tabs as t (t.id)}
        <button
          role="tab"
          class="tab"
          class:on={prefs.tab === t.id}
          aria-selected={prefs.tab === t.id}
          onclick={() => selectTab(t.id)}
          >{t.label}{#if t.id === "inbox" && inboxTotal}<span class="tab-count num" title="新着に出している未読の通知の数 (薄く・隠す・済・後で・黙は数えない)">{inboxTotal}</span
            >{:else if t.id === "vulns" && heavyTotal}<span class="tab-count num" title="緊急・高の脆弱性の数">{heavyTotal}</span
            >{:else if t.id === "tools" && toolsTotal}<span class="tab-count num" title="更新できる道具とサポートが終わった道具の数 (ToolKeeper)"
              >{toolsTotal}</span
            >{/if}</button
        >
      {/each}
    </div>
    <div class="status">
      {#if app.busy}
        <span class="spinner" aria-hidden="true"></span>
        <span>{app.progress}</span>
      {:else if app.pulling}
        <span class="spinner" aria-hidden="true"></span>
        <span title={app.pulling}>pull しています</span>
      {:else if app.snapshot}
        <span
          class="muted"
          title="ローカル: {app.snapshot.generatedAt}{app.snapshot.remoteFetchedAt
            ? `\nリモート: ${app.snapshot.remoteFetchedAt}`
            : ''}"
          >更新 {relative(toMs(app.snapshot.generatedAt), now)}{#if app.snapshot.remoteFetchedAt}{" / "}リモート
            {relative(toMs(app.snapshot.remoteFetchedAt), now)}{/if}</span
        >
      {/if}
      {#if !inTauri}<span class="badge info">ブラウザ表示 (読み取りのみ)</span>{/if}
      {#if app.focusFolder && prefs.tab === "state"}
        {@const f = app.focusFolder}
        <!-- フォルダ表示で階層を選んでいるときは、その下だけを読み直す (速い) -->
        <button
          onclick={() => refresh(false, { kind: "under", path: f.path })}
          disabled={app.busy || !!app.pulling}
          title="{f.path} の下のリポジトリと、Claude のセッションを読み直す">{f.label} 以下を更新</button
        >
        <button
          onclick={() => refresh(false)}
          disabled={app.busy || !!app.pulling}
          title="ローカルのリポジトリをすべてと、Claude のセッションを読み直す">すべて更新</button
        >
      {:else}
        <button
          onclick={() => refresh(false)}
          disabled={app.busy || !!app.pulling}
          title="ローカルのリポジトリをすべてと、Claude のセッションを読み直す">更新</button
        >
      {/if}
      <button
        onclick={() => refresh(true)}
        disabled={app.busy || !!app.pulling || !app.config?.accounts.some((a) => a.enabled)}
        title="GitHub / Gogs のリポジトリ一覧も取り直す">リモートも更新</button
      >
    </div>
  </header>

  {#if app.error}
    <div class="error-bar" role="alert">
      <span>{app.error}</span>
      <button class="ghost" onclick={() => (app.error = "")}>閉じる</button>
    </div>
  {/if}

  <main>
    {#if !app.snapshot || !app.config}
      <div class="empty">
        {#if app.busy}
          <p>{app.progress || "読み込んでいます"}</p>
          <p class="muted">初回は Claude のセッションログをすべて読むため、30 秒ほどかかります。</p>
        {:else}
          <p>データがありません。「更新」を押してください。</p>
        {/if}
      </div>
    {:else}
      <!-- タブの中で例外が起きても、窓全体を SvelteKit の 500 にしない。そのタブにだけエラーを出し、ほかのタブは使えるままにする
           (タブを替えたら囲みを作り直す) -->
      {#key prefs.tab}
        <svelte:boundary onerror={(e) => console.error("tab", prefs.tab, e)}>
          {#if prefs.tab === "state"}
            <StateView {projects} {now} />
          {:else if prefs.tab === "inbox"}
            <InboxView {now} {projects} />
          {:else if prefs.tab === "history"}
            <HistoryView projects={visible} />
          {:else if prefs.tab === "graph"}
            <GraphView projects={visible} {now} />
          {:else if prefs.tab === "report"}
            <ReportView projects={visible} />
          {:else if prefs.tab === "vulns"}
            <VulnsView projects={visible} {now} />
          {:else if prefs.tab === "tools"}
            <ToolsView {now} />
          {:else}
            <SettingsView {projects} />
          {/if}
          {#snippet failed(error, reset)}
            <div class="empty tab-failed" role="alert">
              <p><span class="badge high">表示エラー</span> このタブを表示できませんでした。ほかのタブは使えます。</p>
              <p class="muted mono small">{failedText(error)}</p>
              <div><button class="primary" onclick={reset} title="このタブを描き直す">↻ 再表示</button></div>
            </div>
          {/snippet}
        </svelte:boundary>
      {/key}
    {/if}
  </main>

  {#if app.openSession}
    <SessionTranscript session={app.openSession} onclose={() => (app.openSession = null)} />
  {/if}

  {#if app.toast}
    <div class="toast" role="status">
      <span>{app.toast}</span>
      {#if app.toastAction}
        <button
          class="toast-btn"
          onclick={() => {
            // 消す前に取り出す (消すと app.toastAction は null になる)
            const action = app.toastAction;
            app.toast = "";
            app.toastAction = null;
            action?.run();
          }}>{app.toastAction.label}</button
        >
      {/if}
    </div>
  {/if}
</div>

<style>
  .shell {
    display: flex;
    flex-direction: column;
    height: 100vh;
  }

  header {
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 0 12px;
    height: 44px;
    border-bottom: 1px solid var(--line);
    background: var(--surface);
    flex: none;
  }

  .brand {
    font-weight: 700;
    font-size: 14px;
    letter-spacing: 0.02em;
  }

  .tabs {
    display: flex;
    gap: 2px;
    align-self: stretch;
  }

  .tab {
    border: none;
    border-radius: 0;
    background: transparent;
    padding: 0 14px;
    color: var(--muted);
    border-bottom: 2px solid transparent;
    margin-bottom: -1px;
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

  /* タブに付ける数 (押せるものではないので平らな札) */
  .tab-count {
    margin-left: 6px;
    font-size: 11px;
    font-weight: 600;
    color: #fff;
    background: var(--st-high);
    border-radius: 999px;
    padding: 0 6px;
  }

  .status {
    margin-left: auto;
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .status > span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .spinner {
    width: 12px;
    height: 12px;
    border: 2px solid var(--line-strong);
    border-top-color: var(--accent);
    border-radius: 50%;
    animation: spin 0.8s linear infinite;
    flex: none;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  .error-bar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 12px;
    background: color-mix(in srgb, var(--st-high) 12%, var(--surface));
    border-bottom: 1px solid var(--line);
  }

  .error-bar span {
    flex: 1;
  }

  main {
    flex: 1;
    min-height: 0;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  .empty {
    margin: auto;
    text-align: center;
  }

  .tab-failed {
    max-width: 640px;
    padding: 16px;
    overflow-wrap: anywhere;
  }

  .toast {
    position: fixed;
    bottom: 16px;
    left: 50%;
    transform: translateX(-50%);
    background: var(--ink);
    color: var(--bg);
    padding: 8px 16px;
    border-radius: var(--radius);
    max-width: 80vw;
    box-shadow: 0 4px 16px rgba(0, 0, 0, 0.2);
    z-index: 100;
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .toast-btn {
    background: transparent;
    color: var(--bg);
    border-color: color-mix(in srgb, var(--bg) 50%, transparent);
    padding: 2px 10px;
  }

  .toast-btn:hover:not(:disabled) {
    background: color-mix(in srgb, var(--bg) 15%, transparent);
  }
</style>
