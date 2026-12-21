<script lang="ts">
  import type { Project } from "$lib/derive";
  import { relative } from "$lib/format";
  import { app, errorText, inboxCountOf, offstageMarksOf, openInboxFor, prefs, setHidden, toast } from "$lib/store.svelte";
  import { heavyOf } from "$lib/vulns";
  import ProjectActions from "./ProjectActions.svelte";
  import RemoteBadges from "./RemoteBadges.svelte";
  import RepoIcon from "./RepoIcon.svelte";
  import StarButton from "./StarButton.svelte";

  let {
    project: p,
    now,
    selected,
    onselect,
    showTags = true,
    ondragstart,
    ondragend,
  }: {
    project: Project;
    now: number;
    selected: boolean;
    onselect: () => void;
    /** タグ表示ではタグ自体が見出しになるので出さない */
    showTags?: boolean;
    /** 渡されたときだけドラッグできる (タグ表示) */
    ondragstart?: (e: DragEvent) => void;
    ondragend?: () => void;
  } = $props();

  function sessionLine(p: Project): string | null {
    const s = p.lastSession;
    if (!s) return null;
    const title = s.title ?? s.firstPrompt ?? "";
    const last = s.lastPrompt && s.lastPrompt !== s.firstPrompt ? ` — ${s.lastPrompt}` : "";
    return `${title}${last}`;
  }

  /** 右端に出す時刻。Claude / git / 変更 の順で、無いものは出さない */
  function timesOf(p: Project) {
    const out: { kind: string; label: string; title: string; at: number }[] = [];
    if (p.lastClaudeAt != null) out.push({ kind: "claude", label: "Claude", title: "Claude と最後にやりとり", at: p.lastClaudeAt });
    if (p.lastGitAt != null) out.push({ kind: "git", label: "git", title: "最新のコミット", at: p.lastGitAt });
    if (p.lastEditAt != null) out.push({ kind: "edit", label: "変更", title: "未コミットのファイルを最後に変更", at: p.lastEditAt });
    if (p.lastPushAt != null) out.push({ kind: "push", label: "push", title: "リモートに最後に push された", at: p.lastPushAt });
    return out;
  }

  /** 重い脆弱性 (緊急・高) の数。詳細パネルの「隠す」で隠したものは数えない */
  const heavy = $derived(heavyOf(app.vulns, p.local?.id, prefs.vulnHide));
  // Offstage の印 (git の外の手元のファイルが消えた・動いた・機密の中身が会話に出た)。0 なら出さない
  const off = $derived(offstageMarksOf(p.path));
  /** 新着 (GitHub の通知のうち、規則で「出す」の未読) の数 */
  const inboxN = $derived(inboxCountOf(p));
  const offTip = "Offstage の印 (git の外の手元のファイル)。行の「Offstage」で、このリポジトリに絞って開く";

  async function toggleHidden() {
    try {
      await setHidden(p.prefKey, !p.hidden);
      toast(p.hidden ? `${p.name} を表示に戻しました` : `${p.name} を非表示にしました`);
    } catch (e) {
      toast(errorText(e));
    }
  }
</script>

<li
  data-key={p.key}
  class:selected
  class:hidden={p.hidden}
  class:draggable={!!ondragstart}
  draggable={ondragstart ? "true" : undefined}
  {ondragstart}
  {ondragend}
>
  <div
    class="row"
    role="button"
    tabindex="0"
    onclick={onselect}
    onkeydown={(e) => (e.key === "Enter" || e.key === " ") && (e.preventDefault(), onselect())}
  >
    <div class="line1">
      <span class="star-slot" class:starred={p.starred}><StarButton project={p} /></span>
      <RepoIcon name={p.name} path={p.path} />
      <span class="name">{p.name}</span>
      <RemoteBadges links={p.links} showNone={p.kind === "local" && !p.local?.error} />
      {#if p.kind === "folder"}<span class="host">git 以外</span>{/if}
      {#if p.missing}<span class="host" title="セッションを使ったフォルダが今は無い (消した worktree など)">フォルダなし</span>{/if}
      {#if p.isFork}<span class="host" title="ほかのリポジトリをフォークしたもの">フォーク</span>{/if}
      {#if p.isArchived}<span class="host" title="リモートでアーカイブ済み (読み取り専用)">アーカイブ</span>{/if}
      {#if p.hidden}<span class="host">非表示</span>{/if}
      {#if p.local?.branch && p.local.branch !== p.local.defaultBranch}
        <span class="branch mono">{p.local.branch}</span>
      {/if}
      {#if p.languages.length}
        <!-- 押せない札なので枠を付けない (枠のあるリモートの札と形で分ける) -->
        <span class="lang" title="言語 (置いてあるファイルとリモートの判定から)">{p.languages.join(" · ")}</span>
      {/if}
      <span class="times">
        {#each timesOf(p) as t (t.kind)}
          <span
            class="t"
            class:latest={t.at === p.lastActivity}
            title="{t.title}: {new Date(t.at).toLocaleString()}{t.at === p.lastActivity ? ' (並び替えに使っている時刻)' : ''}"
          >
            <span class="t-kind k-{t.kind}">{t.label}</span>{relative(t.at, now)}
          </span>
        {:else}
          <span class="muted">-</span>
        {/each}
      </span>
    </div>
    {#if p.path}<div class="path mono muted">{p.path}</div>{/if}
    {#if p.kind === "remote" && p.remotes[0]?.description}
      <div class="path muted">{p.remotes[0].description}</div>
    {/if}
    {#if p.leftovers.length || heavy || off || inboxN || (showTags && p.tags.length)}
      <div class="badges">
        {#each p.leftovers as l (l.kind)}
          <span class="badge {l.severity}" title={l.detail ?? ""}>{l.label}</span>
        {/each}
        {#if heavy}
          <span class="badge high" title="LockWatch の結果。緊急・高の脆弱性の数 (詳細パネルの「脆弱性」タブ)">脆弱性 {heavy}</span>
        {/if}
        {#if inboxN}
          <span class="badge info" title="GitHub の通知のうち、新着に出している未読の数。行の「新着」で、このリポジトリに絞って新着タブを開く">新着 {inboxN}</span>
        {/if}
        {#if off}
          {#if off.missing}<span class="badge high" title={offTip}>消失 {off.missing}</span>{/if}
          {#if off.secretsSent}<span class="badge high" title={offTip}>送信 {off.secretsSent}</span>{/if}
          {#if off.moved}<span class="badge mid" title={offTip}>移動 {off.moved}</span>{/if}
          {#if off.gone}<span class="badge mid" title={offTip}>Offstage: 不明</span>{/if}
        {/if}
        {#if showTags}
          {#each p.tags as t (t)}<span class="tag-chip"># {t}</span>{/each}
        {/if}
      </div>
    {/if}
    {#if sessionLine(p)}
      <div class="session"><span class="tag">Claude</span>{sessionLine(p)}</div>
    {/if}
  </div>
  <div class="row-actions">
    <ProjectActions project={p} compact />
    {#if inboxN}
      <button class="hide-btn" onclick={() => openInboxFor(p)} title="新着タブを、このリポジトリに絞って開く">🔔 新着</button>
    {/if}
    <button class="hide-btn" onclick={toggleHidden}>{p.hidden ? "表示に戻す" : "非表示"}</button>
  </div>
</li>

<style>
  li {
    position: relative;
    border-bottom: 1px solid var(--line);
    list-style: none;
  }

  li.selected {
    background: var(--accent-wash);
  }

  li.draggable .row {
    cursor: grab;
  }

  li.hidden .row {
    opacity: 0.6;
  }

  .row {
    padding: 8px 12px 8px 14px;
    cursor: pointer;
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }

  .row:hover {
    background: var(--hover);
  }

  .row:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }

  .line1 {
    display: flex;
    align-items: center;
    gap: 6px 8px;
    flex-wrap: wrap;
    min-width: 0;
  }

  .name {
    font-weight: 600;
    font-size: 14px;
  }

  .host {
    font-size: 11px;
    color: var(--ink-2);
    border: 1px solid var(--line-strong);
    border-radius: 4px;
    padding: 0 5px;
  }

  .branch {
    font-size: 11px;
    color: var(--ink-2);
  }

  .lang {
    font-size: 11px;
    color: var(--muted);
  }

  .times {
    margin-left: auto;
    display: inline-flex;
    gap: 10px;
    white-space: nowrap;
    font-size: 12px;
    color: var(--muted);
  }

  .t {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }

  /* 並び替えに使っている (一番新しい) 時刻 */
  .t.latest {
    color: var(--ink);
    font-weight: 600;
  }

  .t-kind {
    font-size: 10.5px;
    font-weight: 400;
    color: var(--ink-2);
    border: 1px solid var(--line-strong);
    border-radius: 3px;
    padding: 0 4px;
    line-height: 1.4;
  }

  /* 履歴タブの commit / Claude と同じ見分け方: Claude は青の枠 */
  .t-kind.k-claude {
    border-color: var(--accent);
  }

  .t-kind.k-edit {
    border-style: dashed;
  }

  /* push はリモート側の時刻。ローカルの作業と見分けるため地を塗らず点線で */
  .t-kind.k-push {
    border-style: dotted;
  }

  .path {
    font-size: 11.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .badges {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }

  .tag-chip {
    font-size: 12px;
    color: var(--ink-2);
    padding: 1px 6px;
    border-radius: 4px;
    border: 1px solid var(--line-strong);
  }

  .session {
    color: var(--ink-2);
    font-size: 12px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tag {
    font-size: 10.5px;
    color: var(--muted);
    border: 1px solid var(--line-strong);
    border-radius: 3px;
    padding: 0 4px;
    margin-right: 6px;
  }

  /* コンパクト: 行を詰め、Claude の一行要約は省く (詳細パネルの Claude タブで見られる) */
  :global(:root[data-density="compact"]) .row {
    padding-top: 4px;
    padding-bottom: 4px;
    gap: 1px;
  }

  :global(:root[data-density="compact"]) .name {
    font-size: 13px;
  }

  :global(:root[data-density="compact"]) .session {
    display: none;
  }

  :global(:root[data-density="compact"]) .row-actions {
    bottom: 3px;
  }

  /* スターは付いていれば常に、付いていなければカーソルを乗せたときだけ出す (位置はいつも確保してそろえる) */
  .star-slot {
    margin-left: -4px;
    visibility: hidden;
  }

  .star-slot.starred,
  li:hover .star-slot,
  li:focus-within .star-slot {
    visibility: visible;
  }

  /* 操作ボタンは行にカーソルを乗せたときだけ出す */
  .row-actions {
    position: absolute;
    right: 12px;
    bottom: 8px;
    display: none;
    gap: 4px;
    align-items: center;
    background: var(--surface);
    border-radius: var(--radius);
    padding: 2px;
    box-shadow: 0 0 0 1px var(--line);
  }

  li:hover .row-actions,
  li:focus-within .row-actions {
    display: flex;
  }

  .hide-btn {
    padding: 2px 8px;
    font-size: 12px;
  }
</style>
