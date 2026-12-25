<script lang="ts">
  // 新着タブ。GitHub の通知 (未読) を並べ、取捨選択し、ブラウザで開く。設計は docs/inbox-design.md。
  // 取捨選択: 規則 (設定に保存) で 新着 / 薄く / 隠す に分け、1 件ずつの 済 / 後で / 黙 (手元の inbox-state.json) で外す。
  // どこへ外したものも件数を出し、切り替えで見られる (黙って消さない)。GitHub には何も書かない。
  // 手元にあるリポジトリなら「Claude」で、そのフォルダで claude に URL を渡して起動する。無ければ「クローン」
  import type { InboxItem, RemoteRepo } from "$lib/types";
  import type { Project } from "$lib/derive";
  import * as api from "$lib/api";
  import * as ib from "$lib/inbox";
  import { relative, toMs } from "$lib/format";
  import { app, errorText, inboxAct, prefs, refreshInbox, savePrefs, toast } from "$lib/store.svelte";
  import InboxRules from "./InboxRules.svelte";
  import CloneDialog from "./CloneDialog.svelte";

  let { now, projects }: { now: number; projects: Project[] } = $props();

  type View = "main" | "closed" | "hide" | "snoozed" | "done" | "muted";
  let view = $state<View>("main");
  let filter = $state<ib.ViewFilter>({ ...ib.NO_FILTER });
  let showDim = $state(false);
  /** 開いているメニュー (行のスレッド ID と種類) */
  let menu = $state<{ key: string; kind: "snooze" | "more" } | null>(null);
  /** 規則の窓。from があれば、その行から新しい規則を作るところから始める */
  let rulesOpen = $state<{ from: InboxItem | null } | null>(null);
  let cloning = $state<RemoteRepo | null>(null);

  // 状態タブの「新着」から来たら、そのリポジトリで絞る
  $effect(() => {
    const repo = app.inboxFocusRepo;
    if (repo == null) return;
    view = "main";
    filter = { ...ib.NO_FILTER, repo };
    app.inboxFocusRepo = null;
  });

  /** 行ごとの、手元のフォルダ (Claude を最後に使った順) と、未クローンならリモート */
  function placeOf(it: InboxItem): { folders: Project[]; remote: RemoteRepo | null } {
    const folders = ib.localFolders(it, projects);
    if (folders.length) return { folders, remote: null };
    const key = ib.repoKeyOf(it);
    return { folders, remote: app.snapshot?.remoteRepos.find((r) => r.key.toLowerCase() === key) ?? null };
  }

  const promptOf = (it: InboxItem) => ib.renderPrompt(app.config?.inbox?.promptTemplate ?? "", it);

  async function claude(it: InboxItem, folder: string) {
    menu = null;
    try {
      await api.claudeWithPrompt(folder, promptOf(it), prefs.terminal);
      toast(`${folder} で Claude を起動しました`);
    } catch (e) {
      toast(errorText(e));
    }
  }

  async function vscode(folder: string) {
    menu = null;
    try {
      await api.openIn("vscode", folder, prefs.terminal);
    } catch (e) {
      toast(errorText(e));
    }
  }

  const configured = $derived(ib.hasInboxAccounts(app.config));
  const rules = $derived(app.config?.inbox?.rules ?? []);
  const all = $derived(ib.allItems(app.inbox));
  const classified = $derived(ib.classify(all, rules, app.inboxState, now));
  const counts = $derived(ib.bucketCounts(classified));
  const inView = $derived(
    classified.filter((c) => (view === "main" ? c.bucket === "show" || c.bucket === "dim" : c.bucket === view)),
  );
  const viewItems = $derived(inView.map((c) => c.item));
  const shownIds = $derived(new Set(ib.applyFilter(viewItems, filter).map((x) => x.accountId + ":" + x.id)));
  const shown = $derived(inView.filter((c) => shownIds.has(key(c.item))));
  const shownMain = $derived(shown.filter((c) => c.bucket !== "dim"));
  const shownDim = $derived(shown.filter((c) => c.bucket === "dim"));
  // 選択肢の件数は、今の見え方とほかの絞り込みを当てた上で数える (選ぶと何件になるかが分かる)
  const repoChoices = $derived(ib.countBy(ib.applyFilter(viewItems, { ...filter, repo: "" }), (x) => x.repo));
  const reasonChoices = $derived(ib.countBy(ib.applyFilter(viewItems, { ...filter, reason: "" }), (x) => x.reason));
  const kindCounts = $derived.by(() => {
    const base = ib.applyFilter(viewItems, { ...filter, kind: "all" });
    const c = { all: base.length, issue: 0, pr: 0, other: 0 };
    for (const it of base) c[ib.kindOf(it.subjectType)]++;
    return c;
  });
  const filtering = $derived(!!filter.repo || !!filter.reason || filter.kind !== "all");
  const errors = $derived((app.inbox?.accounts ?? []).filter((a) => a.error));
  const stateErrors = $derived((app.inbox?.accounts ?? []).filter((a) => !a.error && a.stateError));
  const ruleErrors = $derived(rules.map((r, i) => ({ i, e: ib.compileRule(r).error })).filter((x) => x.e));
  /** いちばん古い取得の時刻 (アカウントが複数あるとき) */
  const fetchedAt = $derived.by(() => {
    const ts = (app.inbox?.accounts ?? []).map((a) => toMs(a.fetchedAt)).filter((t): t is number => t != null);
    return ts.length ? Math.min(...ts) : null;
  });

  const VIEWS: { id: View; label: string; tip: string }[] = [
    { id: "main", label: "新着", tip: "規則で「出す」「薄く」になったもの (薄くは下に畳む)" },
    { id: "closed", label: "閉じた", tip: "GitHub で閉じた Issue・マージや取り下げで閉じた PR。閉じた後の返信や言及もここに入る" },
    { id: "hide", label: "隠す", tip: "規則で「隠す」になったもの" },
    { id: "snoozed", label: "後で", tip: "「後で」で期限まで外したもの" },
    { id: "done", label: "済", tip: "「済」にしたもの。新しい動きがあれば新着に戻る" },
    { id: "muted", label: "黙", tip: "「黙」にしたスレッド。今後も出さない" },
  ];
  const viewCount = (v: View) => (v === "main" ? counts.show + counts.dim : counts[v]);

  const KINDS: { id: ib.KindFilter; label: string }[] = [
    { id: "all", label: "全部" },
    { id: "issue", label: "Issue" },
    { id: "pr", label: "PR" },
    { id: "other", label: "他" },
  ];
  const SNOOZES: ib.SnoozeKind[] = ["3h", "morning", "week"];

  function key(it: InboxItem) {
    return it.accountId + ":" + it.id;
  }

  function selectView(v: View) {
    view = v;
    menu = null;
  }

  function toggleMenu(it: InboxItem, kind: "snooze" | "more") {
    const k = key(it);
    menu = menu && menu.key === k && menu.kind === kind ? null : { key: k, kind };
  }

  async function act(it: InboxItem, op: Parameters<typeof inboxAct>[1]) {
    menu = null;
    await inboxAct(it, op);
  }

  function ruleTip(c: ib.Classified): string {
    const base = ib.reasonTip(c.item.reason);
    if (c.rule == null) return base;
    return `${base}\n規則 ${c.rule + 1}: ${ib.describeRule(rules[c.rule])}`;
  }

  function untilText(it: InboxItem): string {
    const s = app.inboxState.snoozed[it.id];
    if (!s) return "";
    return new Date(s.until).toLocaleString([], { month: "numeric", day: "numeric", weekday: "short", hour: "2-digit", minute: "2-digit" });
  }

  async function open(url: string) {
    try {
      await api.openUrl(url);
    } catch (e) {
      toast(errorText(e));
    }
  }

  function goSettings() {
    prefs.tab = "settings";
    prefs.settingsTab = "accounts";
    savePrefs();
  }

  function onWindowClick(e: MouseEvent) {
    if (menu && !(e.target as HTMLElement).closest(".menu-host")) menu = null;
  }
</script>

<svelte:window onclick={onWindowClick} onkeydown={(e) => e.key === "Escape" && (menu = null)} />

{#snippet row(c: ib.Classified)}
  {@const it = c.item}
  {@const n = ib.numberOf(it)}
  {@const k = key(it)}
  {@const place = placeOf(it)}
  {@const st = ib.stateTag(it)}
  <tr class:read={!it.unread} class:dim={c.bucket === "dim"}>
    <td>
      <span class="badge {it.reason === 'assign' || it.reason === 'review_requested' ? 'mid' : it.reason === 'mention' ? 'info' : 'low'}" title={ruleTip(c)}
        >{ib.reasonLabel(it.reason)}</span
      >
    </td>
    <td title={it.repo}>{ib.repoName(it.repo)}</td>
    <td>
      <div class="c-title">
        <span class="kind">{ib.typeLabel(it.subjectType)}{#if n != null}{" "}<span class="num">#{n}</span>{/if}</span>
        {#if st}<span class="state-tag" title={st.tip}>{st.label}</span>{/if}
        <span class="title" title={it.title}>{it.title}</span>
        {#if c.bucket === "snoozed"}<span class="note">〜{untilText(it)}</span>{/if}
        {#if c.bucket === "hide" && c.rule != null}<span class="note" title={ib.describeRule(rules[c.rule])}>規則 {c.rule + 1}</span>{/if}
      </div>
    </td>
    <td class="muted num" title={new Date(it.updatedAt).toLocaleString()}>{relative(toMs(it.updatedAt), now)}</td>
    <td class="c-act">
      <div class="acts">
        {#if place.folders.length}
          <button
            class="primary"
            onclick={() => claude(it, place.folders[0].path!)}
            title="{place.folders[0].path} で claude を起動し、次の指示を渡す:
{promptOf(it)}">✦ Claude</button
          >
        {:else if place.remote}
          <button onclick={() => (cloning = place.remote)} title="手元にありません。クローンする">⇣ クローン</button>
        {/if}
        <button onclick={() => open(it.webUrl)} title="ブラウザで開く ({it.webUrl})">↗ 開く</button>
        {#if c.bucket === "show" || c.bucket === "dim" || c.bucket === "hide" || c.bucket === "closed"}
          <button onclick={() => act(it, { kind: "done" })} title="一覧から外す。このスレッドに新しい動きがあれば戻る (GitHub は既読にしない)">✓ 済</button>
          <span class="menu-host">
            <button
              onclick={() => toggleMenu(it, "snooze")}
              aria-haspopup="menu"
              aria-expanded={menu?.key === k && menu.kind === "snooze"}
              title="期限まで一覧から外す">⏰ 後で ▾</button
            >
            {#if menu?.key === k && menu.kind === "snooze"}
              <div class="menu" role="menu">
                {#each SNOOZES as s (s)}
                  {@const until = ib.snoozeUntil(s, new Date())}
                  <button role="menuitem" onclick={() => act(it, { kind: "snooze", until })}
                    >{ib.SNOOZE_LABEL[s]}<span class="muted small">{until.toLocaleString([], { month: "numeric", day: "numeric", weekday: "short", hour: "2-digit", minute: "2-digit" })}</span></button
                  >
                {/each}
              </div>
            {/if}
          </span>
          <span class="menu-host">
            <button
              onclick={() => toggleMenu(it, "more")}
              aria-haspopup="menu"
              aria-expanded={menu?.key === k && menu.kind === "more"}
              aria-label="ほかの操作"
              title="ほかの操作 (規則・黙)">⋯</button
            >
            {#if menu?.key === k && menu.kind === "more"}
              <div class="menu" role="menu">
                <button role="menuitem" onclick={() => ((menu = null), (rulesOpen = { from: it }))}
                  >⚙ 規則<span class="muted small">この行と同じものの扱いを決める</span></button
                >
                <button role="menuitem" onclick={() => act(it, { kind: "mute" })}
                  >🔕 黙<span class="muted small">このスレッドを今後も出さない</span></button
                >
                {#if place.folders.length}
                  <button role="menuitem" onclick={() => vscode(place.folders[0].path!)}
                    >VS Code<span class="muted small mono">{place.folders[0].path}</span></button
                  >
                {/if}
                {#each place.folders.slice(1) as f (f.key)}
                  <button role="menuitem" onclick={() => claude(it, f.path!)} title="このフォルダで claude を起動する"
                    >✦ Claude<span class="muted small mono">{f.path}</span></button
                  >
                {/each}
              </div>
            {/if}
          </span>
        {:else}
          <button onclick={() => act(it, { kind: "restore" })} title="新着に戻す">↩ 戻す</button>
        {/if}
      </div>
    </td>
  </tr>
{/snippet}

<div class="scroll">
  <section class="panel card">
    <div class="head">
      <h2>新着</h2>
      <span class="muted small" title="GitHub で未読の通知。定期の取得は {app.config?.inbox?.intervalMin ?? 5} 分ごと">
        {#if app.inboxBusy}取っています…{:else if fetchedAt}取得 {relative(fetchedAt, now)}{/if}
      </span>
      <span class="spacer"></span>
      <button onclick={() => (rulesOpen = { from: null })} disabled={!configured} title="取捨選択の規則を見る・並べ替える・直す"
        >⚙ 規則 <span class="num muted">{rules.length}</span></button
      >
      <button
        onclick={() => refreshInbox(true)}
        disabled={app.inboxBusy || !configured}
        title="GitHub の通知を、間隔を待たずに全部取り直す">⟳ 更新</button
      >
    </div>

    {#each errors as a (a.accountId)}
      <p class="err">{a.label}: {a.error}</p>
    {/each}
    {#each stateErrors as a (a.accountId)}
      <p class="muted small">{a.label}: {a.stateError} (状態の分からないものは新着に出しています)</p>
    {/each}
    {#each ruleErrors as r (r.i)}
      <p class="err">規則 {r.i + 1}: {r.e} (この規則はどれにも当たりません)</p>
    {/each}

    {#if !configured}
      <p class="muted">
        新着は GitHub のアカウントの通知を出します。有効な GitHub のアカウントがありません。
      </p>
      <div><button onclick={goSettings} title="設定の「アカウント」を開く">⚙ アカウント</button></div>
    {:else if !app.inbox || (app.inbox.accounts.length === 0 && app.inboxBusy)}
      <p class="muted">取っています…</p>
    {:else if !all.length}
      <p><span class="badge good">未読の通知はありません</span></p>
    {:else}
      <div class="filters">
        <div class="segmented views" role="group" aria-label="見るもの">
          {#each VIEWS as v (v.id)}
            <button class:on={view === v.id} aria-pressed={view === v.id} onclick={() => selectView(v.id)} title={v.tip}
              >{v.label} <span class="num muted">{viewCount(v.id)}</span></button
            >
          {/each}
        </div>
      </div>
      <div class="filters">
        <label class="check">
          <span class="muted">リポジトリ</span>
          <select bind:value={filter.repo} class:active={!!filter.repo}>
            <option value="">すべて</option>
            {#each repoChoices as o (o.value)}
              <option value={o.value}>{o.value} ({o.count})</option>
            {/each}
          </select>
        </label>
        <label class="check">
          <span class="muted">理由</span>
          <select bind:value={filter.reason} class:active={!!filter.reason}>
            <option value="">すべて</option>
            {#each reasonChoices as o (o.value)}
              <option value={o.value}>{ib.reasonLabel(o.value)} ({o.count})</option>
            {/each}
          </select>
        </label>
        <div class="segmented" role="group" aria-label="種類">
          {#each KINDS as k (k.id)}
            <button class:on={filter.kind === k.id} aria-pressed={filter.kind === k.id} onclick={() => (filter.kind = k.id)}
              >{k.label} <span class="num muted">{kindCounts[k.id]}</span></button
            >
          {/each}
        </div>
        {#if filtering}
          <button class="small" onclick={() => (filter = { ...ib.NO_FILTER })} title="絞り込みを外す">✕ 解除</button>
        {/if}
        <span class="spacer"></span>
        <span class="muted small num">{shown.length} / {viewItems.length} 件</span>
      </div>

      {#if !shown.length}
        <p class="muted">
          {#if filtering}絞り込みに当たる通知はありません。{:else if view === "main"}新着はありません。ほかへ外したものは上の切り替えで見られます。{:else}ここには何もありません。{/if}
        </p>
      {:else}
        <table class="results">
          <thead>
            <tr>
              <th>理由</th>
              <th>リポジトリ</th>
              <th>件名</th>
              <th>更新</th>
              <th></th>
            </tr>
          </thead>
          <tbody>
            {#each view === "main" ? shownMain : shown as c (key(c.item))}
              {@render row(c)}
            {/each}
            {#if view === "main" && shownDim.length}
              <tr class="fold">
                <td colspan="5">
                  <button class="small" aria-expanded={showDim} onclick={() => (showDim = !showDim)} title="規則で「薄く」にしたもの"
                    >{showDim ? "▾" : "▸"} 薄く <span class="num">{shownDim.length}</span> 件</button
                  >
                </td>
              </tr>
              {#if showDim}
                {#each shownDim as c (key(c.item))}
                  {@render row(c)}
                {/each}
              {/if}
            {/if}
          </tbody>
        </table>
      {/if}
    {/if}
  </section>
</div>

{#if cloning}
  <CloneDialog remote={cloning} onclose={() => (cloning = null)} />
{/if}

{#if rulesOpen}
  <InboxRules items={all} from={rulesOpen.from} onclose={() => (rulesOpen = null)} />
{/if}

<style>
  .scroll {
    overflow-y: auto;
    flex: 1;
    padding: 16px;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .card {
    padding: 14px 16px;
    max-width: 1100px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    flex: none;
  }

  .card h2 {
    margin: 0;
  }

  p {
    margin: 0;
  }

  .head,
  .filters {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 10px;
  }

  .filters {
    font-size: 12px;
  }

  .views button {
    font-size: 13px;
    padding: 4px 14px;
  }

  .spacer {
    flex: 1;
  }

  select.active {
    border-color: var(--accent);
  }

  .results {
    width: 100%;
    border-collapse: collapse;
    table-layout: fixed;
  }

  .results th {
    text-align: left;
    font-size: 12px;
    font-weight: 600;
    color: var(--ink-2);
    padding: 4px 8px;
    border-bottom: 1px solid var(--line);
    white-space: nowrap;
  }

  .results td {
    padding: 5px 8px;
    border-bottom: 1px solid var(--line);
    vertical-align: middle;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* 行は押せない (押せるのは右のボタンだけ)。乗せても色を変えない */
  .results th:nth-child(1) {
    width: 76px;
  }
  .results th:nth-child(2) {
    width: 130px;
  }
  .results th:nth-child(4) {
    width: 72px;
  }
  .results th:nth-child(5) {
    width: 312px;
  }

  .c-title {
    display: flex;
    gap: 8px;
    align-items: baseline;
    min-width: 0;
    overflow: hidden;
  }

  .kind {
    flex: none;
    font-size: 12px;
    color: var(--ink-2);
  }

  /* 状態の札 (押せない)。枠も影も付けない平らな札にし、押せるボタンと形で分ける */
  .state-tag {
    flex: none;
    padding: 0 6px;
    border-radius: 3px;
    background: var(--surface-2);
    color: var(--ink-2);
    font-size: 11.5px;
    white-space: nowrap;
    cursor: default;
  }

  .title {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* 押せない注記 (後での期限・隠した規則)。札と同じく平ら */
  .note {
    flex: none;
    font-size: 11px;
    color: var(--ink-2);
    background: var(--surface-2);
    border-radius: 3px;
    padding: 0 6px;
  }

  tr.read .title {
    color: var(--muted);
  }

  tr.dim td {
    opacity: 0.6;
  }

  tr.dim td.c-act {
    opacity: 1;
  }

  /* メニューがはみ出せるように、ボタンの欄は切らない */
  .results td.c-act {
    overflow: visible;
  }

  .acts {
    display: flex;
    gap: 4px;
    justify-content: flex-end;
  }

  .acts button {
    padding: 2px 8px;
    font-size: 12px;
  }

  .menu-host {
    position: relative;
  }

  .menu {
    position: absolute;
    right: 0;
    top: calc(100% + 4px);
    z-index: 20;
    min-width: 200px;
    padding: 4px;
    background: var(--surface);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.18);
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .menu button {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    text-align: left;
    border-color: var(--line);
    background: var(--surface-2);
    padding: 5px 8px;
    font-size: 13px;
  }

  .menu button:hover {
    background: var(--hover);
    border-color: var(--line-strong);
  }

  tr.fold td {
    border-bottom: none;
    padding-top: 8px;
  }

  .err {
    font-size: 12px;
    color: var(--st-high);
  }

  .small {
    font-size: 12px;
  }

  button.small {
    padding: 2px 8px;
  }
</style>
