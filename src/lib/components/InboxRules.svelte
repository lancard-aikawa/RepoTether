<script lang="ts">
  // 新着の取捨選択の規則 (設計 §4.2)。一覧 (並べ替え・削除) と編集を 1 つの窓でする。
  // 行の「規則」から開くと、その行の中身を入れた新しい規則の編集から始まる。保存は設定 (config.json) に書く
  import { untrack } from "svelte";
  import type { InboxAction, InboxItem, InboxRule } from "$lib/types";
  import * as ib from "$lib/inbox";
  import { app, errorText, toast, toastUndo, updateConfig } from "$lib/store.svelte";

  let {
    items,
    from = null,
    onclose,
  }: {
    /** 今の通知 (当たる件数の見積もりに使う) */
    items: InboxItem[];
    /** 行から開いたときのその行 */
    from?: InboxItem | null;
    onclose: () => void;
  } = $props();

  const rules = $derived(app.config?.inbox?.rules ?? []);
  const compiled = $derived(rules.map(ib.compileRule));
  /** 規則ごとに、今の通知で最初に当たる件数 (前の規則に取られたものは数えない) */
  const firstHits = $derived.by(() => {
    const n = rules.map(() => 0);
    for (const it of items) {
      const i = compiled.findIndex((c) => c.test(it));
      if (i >= 0) n[i]++;
    }
    return n;
  });

  // ---- 編集 ----
  /** 編集中の規則の番号。null は新しい規則 (いちばん上に入れる)。editing が false なら一覧を出す */
  // 開いたときの行だけを使う (開いている間に from が変わっても作り直さない)
  const start = untrack(() => from);
  let editing = $state(start != null);
  let editIndex = $state<number | null>(null);
  let draft = $state<InboxRule>(start ? ib.ruleFromItem(start, "repo", "dim") : blank());
  let saving = $state(false);

  function blank(): InboxRule {
    return { repo: "", reason: [], type: [], title: "", action: "dim", note: "" };
  }

  const draftCompiled = $derived(ib.compileRule(draft));
  const draftHits = $derived(items.filter((it) => draftCompiled.test(it)));
  const reasonChoices = $derived([...new Set([...items.map((x) => x.reason), ...draft.reason])].sort());
  const typeChoices = $derived([...new Set([...items.map((x) => x.subjectType), ...draft.type])].sort());
  const owner = $derived(from ? from.repo.split("/")[0] : "");

  function toggle(list: string[], v: string): string[] {
    return list.includes(v) ? list.filter((x) => x !== v) : [...list, v];
  }

  function startNew() {
    editIndex = null;
    draft = blank();
    editing = true;
  }

  function startEdit(i: number) {
    editIndex = i;
    draft = structuredClone($state.snapshot(rules[i]));
    editing = true;
  }

  async function saveRules(next: InboxRule[], msg: string) {
    if (!app.config) return;
    const prev = $state.snapshot(app.config);
    saving = true;
    try {
      await updateConfig({ ...prev, inbox: { ...prev.inbox, rules: next } });
      toastUndo(msg, prev);
      return true;
    } catch (e) {
      toast(errorText(e));
      return false;
    } finally {
      saving = false;
    }
  }

  async function saveDraft() {
    const r = $state.snapshot(draft) as InboxRule;
    const base = $state.snapshot(rules) as InboxRule[];
    const next = editIndex == null ? [r, ...base] : base.map((x, i) => (i === editIndex ? r : x));
    if (await saveRules(next, editIndex == null ? "規則を足しました" : "規則を直しました")) {
      // 行から開いたときは、保存したら閉じる (一覧に用は無い)
      if (from) onclose();
      else editing = false;
    }
  }

  async function remove(i: number) {
    await saveRules(
      rules.filter((_, j) => j !== i),
      "規則を消しました",
    );
    if (editing && editIndex === i) editing = false;
  }

  async function move(i: number, d: -1 | 1) {
    const j = i + d;
    if (j < 0 || j >= rules.length) return;
    const next = [...($state.snapshot(rules) as InboxRule[])];
    [next[i], next[j]] = [next[j], next[i]];
    await saveRules(next, "規則の順番を変えました");
  }

  const ACTIONS: InboxAction[] = ["show", "dim", "hide"];
  const ACTION_TIP: Record<InboxAction, string> = {
    show: "新着に普通に出す (下の規則より先に当てて、例外を作るときに使う)",
    dim: "新着の下の「薄く」に畳む。件数は見える",
    hide: "新着に出さない。「隠す」で見られる",
  };
</script>

<div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && onclose()}>
  <div class="dialog panel" role="dialog" aria-modal="true" aria-labelledby="rules-title">
    <h2 id="rules-title">⚙ 規則</h2>

    {#if !editing}
      <p class="muted small">上から順に見て、最初に当たった規則で決まります。どれにも当たらなければ新着に出します。</p>
      {#if !rules.length}
        <p class="muted">規則はまだありません。新着の行の「⋯」→「規則」から作ると、その行の中身が入ります。</p>
      {:else}
        <ol class="rules">
          {#each rules as r, i (i)}
            <li>
              <span class="no num muted">{i + 1}</span>
              <div class="body">
                <div>{ib.describeRule(r)}</div>
                {#if r.note}<div class="muted small">{r.note}</div>{/if}
                {#if compiled[i].error}<div class="err">{compiled[i].error}</div>{/if}
              </div>
              <span class="hits num muted" title="今の通知のうち、この規則で決まるもの (前の規則に当たったものは数えない)">{firstHits[i]} 件</span>
              <div class="ops">
                <button class="small" disabled={saving || i === 0} onclick={() => move(i, -1)} title="上へ (先に当てる)" aria-label="上へ">↑</button>
                <button class="small" disabled={saving || i === rules.length - 1} onclick={() => move(i, 1)} title="下へ" aria-label="下へ">↓</button>
                <button class="small" disabled={saving} onclick={() => startEdit(i)}>✎ 編集</button>
                <button class="small danger" disabled={saving} onclick={() => remove(i)}>🗑 削除</button>
              </div>
            </li>
          {/each}
        </ol>
      {/if}
      <div class="buttons">
        <button onclick={startNew}>＋ 追加</button>
        <span class="spacer"></span>
        <button onclick={onclose}>閉じる</button>
      </div>
    {:else}
      <div class="form">
        <label for="rule-repo">リポジトリ</label>
        <div class="row">
          <input id="rule-repo" type="text" bind:value={draft.repo} placeholder="空ならすべて。owner/* のように * が使える" />
          {#if from}
            <button class="small" onclick={() => (draft.repo = from.repo)} title={from.repo}>この 1 つ</button>
            <button class="small" onclick={() => (draft.repo = `${owner}/*`)} title="{owner}/*">{owner} 全部</button>
          {/if}
          <button class="small" onclick={() => (draft.repo = "")}>すべて</button>
        </div>

        <span class="lbl">理由</span>
        <div class="row wrap">
          {#each reasonChoices as r (r)}
            <label class="check" title={ib.reasonTip(r)}
              ><input type="checkbox" checked={draft.reason.includes(r)} onchange={() => (draft.reason = toggle(draft.reason, r))} />{ib.reasonLabel(r)}</label
            >
          {/each}
          <span class="muted small">{draft.reason.length ? "" : "(選ばなければすべて)"}</span>
        </div>

        <span class="lbl">種類</span>
        <div class="row wrap">
          {#each typeChoices as t (t)}
            <label class="check"
              ><input type="checkbox" checked={draft.type.includes(t)} onchange={() => (draft.type = toggle(draft.type, t))} />{ib.typeLabel(t)}</label
            >
          {/each}
          <span class="muted small">{draft.type.length ? "" : "(選ばなければすべて)"}</span>
        </div>

        <label for="rule-title">件名</label>
        <div class="row">
          <input id="rule-title" type="text" class="mono" bind:value={draft.title} placeholder="正規表現。空なら見ない (例: ^\[bot\])" />
        </div>

        <span class="lbl">扱い</span>
        <div class="row">
          <div class="segmented" role="group" aria-label="扱い">
            {#each ACTIONS as a (a)}
              <button class:on={draft.action === a} aria-pressed={draft.action === a} onclick={() => (draft.action = a)} title={ACTION_TIP[a]}
                >{ib.ACTION_LABEL[a]}</button
              >
            {/each}
          </div>
        </div>

        <label for="rule-note">覚え書き</label>
        <div class="row">
          <input id="rule-note" type="text" bind:value={draft.note} placeholder="なぜこうしたか (任意)" />
        </div>
      </div>

      <div class="preview">
        {#if draftCompiled.error}
          <span class="err">{draftCompiled.error}</span>
        {:else}
          <span>今の通知で <b class="num">{draftHits.length}</b> 件に当たります</span>
          {#if editIndex == null && rules.length}<span class="muted small">(いちばん上に入れるので、ほかの規則より先に当たります)</span>{/if}
          <ul>
            {#each draftHits.slice(0, 4) as it (it.accountId + it.id)}
              <li class="small"><span class="muted">{ib.repoName(it.repo)} {ib.reasonLabel(it.reason)}</span> {it.title}</li>
            {/each}
            {#if draftHits.length > 4}<li class="small muted">ほか {draftHits.length - 4} 件</li>{/if}
          </ul>
        {/if}
      </div>

      <div class="buttons">
        {#if !from}<button onclick={() => (editing = false)}>← 一覧</button>{/if}
        <span class="spacer"></span>
        <button onclick={onclose}>やめる</button>
        <button class="primary" disabled={saving || !!draftCompiled.error} onclick={saveDraft}>✓ 保存</button>
      </div>
    {/if}
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.35);
    display: grid;
    place-items: center;
    z-index: 50;
  }

  .dialog {
    width: min(720px, calc(100vw - 32px));
    max-height: calc(100vh - 48px);
    overflow-y: auto;
    padding: 16px 20px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  h2,
  p {
    margin: 0;
  }

  .rules {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
  }

  .rules li {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 0;
    border-bottom: 1px solid var(--line);
  }

  .no {
    width: 1.5em;
    text-align: right;
  }

  .body {
    flex: 1;
    min-width: 0;
  }

  .hits {
    font-size: 12px;
    white-space: nowrap;
  }

  .ops {
    display: flex;
    gap: 4px;
  }

  .form {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: 8px 12px;
    align-items: center;
  }

  .form > label,
  .lbl {
    font-size: 12px;
    color: var(--ink-2);
  }

  .row {
    display: flex;
    gap: 6px;
    align-items: center;
  }

  .row.wrap {
    flex-wrap: wrap;
    gap: 4px 12px;
  }

  .row input[type="text"] {
    flex: 1;
  }

  .preview {
    padding: 8px 10px;
    background: var(--surface-2);
    border-radius: var(--radius);
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .preview ul {
    margin: 0;
    padding-left: 18px;
  }

  .preview li {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .buttons {
    display: flex;
    gap: 8px;
    align-items: center;
  }

  .spacer {
    flex: 1;
  }

  button.small {
    padding: 2px 8px;
    font-size: 12px;
  }

  button.danger {
    color: var(--st-high);
  }

  .err {
    font-size: 12px;
    color: var(--st-high);
  }

  .small {
    font-size: 12px;
  }
</style>
