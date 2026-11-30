<script lang="ts">
  // repotether.toml / repotether.local.toml の雛形を見せ、直してから書き出す。
  // RepoTether がリポジトリに書き込むのは、ここで「作成」を押したときだけ
  import * as api from "$lib/api";
  import { errorText, toast } from "$lib/store.svelte";
  import type { Link } from "$lib/types";

  let {
    path,
    links,
    found,
    onclose,
    oncreated,
  }: { path: string; links: Link[]; found: string[]; onclose: () => void; oncreated: () => void } = $props();

  // 初期値を一度だけ取る (props の変化には追従しない)
  const init = (() => ({ hasMain: found.includes(api.PROJECT_FILE), hasLocal: found.includes(api.PROJECT_FILE_LOCAL) }))();
  let local = $state(init.hasMain);
  let exclude = $state(true);
  let content = $state("");
  let loading = $state(true);
  let running = $state(false);
  let error = $state("");

  const target = $derived(local ? api.PROJECT_FILE_LOCAL : api.PROJECT_FILE);
  const exists = $derived(local ? init.hasLocal : init.hasMain);

  $effect(() => {
    api
      .suggestProjectFile(path, links)
      .then((s) => (content = s))
      .catch((e) => (error = errorText(e)))
      .finally(() => (loading = false));
  });

  async function run() {
    running = true;
    error = "";
    try {
      const r = await api.createProjectFile(path, local, content, local && exclude);
      toast([`${r.path} を作りました`, ...r.notes].join("。"));
      oncreated();
      onclose();
    } catch (e) {
      error = errorText(e);
    } finally {
      running = false;
    }
  }
</script>

<div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && !running && onclose()}>
  <div class="dialog panel" role="dialog" aria-modal="true" aria-labelledby="pf-title">
    <h2 id="pf-title">関連ページのファイルを作る</h2>

    <div class="field">
      <span>書き先</span>
      <div class="seg" role="radiogroup" aria-label="書き先">
        <button
          role="radio"
          aria-checked={!local}
          class:on={!local}
          onclick={() => (local = false)}
          title="リポジトリにコミットする。本番の URL や localhost など、ほかの人に見えてよいものだけ"
        >
          コミット <span class="mono small">{api.PROJECT_FILE}</span>
        </button>
        <button
          role="radio"
          aria-checked={local}
          class:on={local}
          onclick={() => (local = true)}
          title="この PC にだけ置く。社内の管理画面などや、共有のリポジトリではこちら"
        >
          手元 <span class="mono small">{api.PROJECT_FILE_LOCAL}</span>
        </button>
      </div>
      <p class="muted small">共有のリポジトリ (ほかの人も触るもの) では「手元」にしてください。</p>
    </div>

    {#if local}
      <label class="check">
        <input type="checkbox" bind:checked={exclude} />
        .git/info/exclude に足す (コミットに混ざらないように。.gitignore は書き換えない)
      </label>
    {/if}

    <label class="field">
      <span>中身 (見つけた設定から作った候補。直してから作れます)</span>
      <textarea class="mono" rows="16" spellcheck="false" bind:value={content} disabled={loading}></textarea>
    </label>

    {#if exists}<p class="err">{target} はもうあります。書き換えないので、直すときはファイルを開いてください。</p>{/if}
    {#if error}<p class="err">{error}</p>{/if}

    <div class="buttons">
      <button onclick={onclose} disabled={running}>やめる</button>
      <button class="primary" onclick={run} disabled={running || loading || exists || !content.trim()}>
        {running ? "作っています…" : "作成"}
      </button>
    </div>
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
    width: min(640px, calc(100vw - 32px));
    max-height: calc(100vh - 32px);
    overflow: auto;
    padding: 16px 20px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .field > span {
    color: var(--ink-2);
    font-size: 12px;
  }

  .seg {
    display: flex;
  }

  .seg button {
    flex: 1;
    border-radius: 0;
  }

  .seg button:first-child {
    border-radius: var(--radius) 0 0 var(--radius);
  }

  .seg button:last-child {
    border-radius: 0 var(--radius) var(--radius) 0;
    border-left: none;
  }

  /* 選んでいる方は塗る */
  .seg button.on {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--accent-ink);
  }

  .seg button.on:hover {
    background: var(--accent);
  }

  textarea {
    width: 100%;
    box-sizing: border-box;
    font-size: 12px;
    resize: vertical;
  }

  .check {
    display: flex;
    gap: 6px;
    align-items: center;
    font-size: 13px;
  }

  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }

  .err {
    color: var(--st-high);
    white-space: pre-wrap;
    margin: 0;
  }

  p {
    margin: 0;
  }
</style>
