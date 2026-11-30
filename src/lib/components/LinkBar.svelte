<script lang="ts">
  // 詳細パネルの上 (タブの外) に、関連ページと開発サーバーの URL を並べる。押すとブラウザで開く。
  // 追加・編集は概要タブの「関連ページ」でする (この行は押すだけの場所)
  import * as api from "$lib/api";
  import { errorText, toast } from "$lib/store.svelte";
  import type { BarItem } from "$lib/links";

  let {
    items,
    running = {},
    waiting = null,
    ondev,
    onedit,
  }: {
    items: BarItem[];
    /** URL → 手元のポートで動いているか (手元でなければ null) */
    running?: Record<string, boolean | null>;
    /** 起動したあと、ポートが開くのを待っている URL */
    waiting?: string | null;
    /** 開発サーバーを押したとき (動いていれば開き、止まっていれば起動する) */
    ondev: (devIndex: number) => void;
    onedit: () => void;
  } = $props();

  type DevState = "on" | "off" | "wait" | "unknown";
  function devState(x: BarItem): DevState {
    if (waiting === x.url) return "wait";
    const r = running[x.url];
    return r == null ? "unknown" : r ? "on" : "off";
  }

  /** これより多いときは「他 n」で残りを出す */
  const FOLD = 5;
  let expanded = $state(false);
  const shown = $derived(expanded ? items : items.slice(0, FOLD));
  const rest = $derived(items.length - shown.length);

  function tip(x: BarItem): string {
    const from = x.file ?? "アプリの設定";
    if (x.kind === "dev") {
      const cmd = x.command ? `\n起動のコマンド: ${x.command}` : "";
      switch (devState(x)) {
        case "on":
          return `動いています。${x.url} をブラウザで開く (${from})${cmd}`;
        case "wait":
          return `起動して、ポートが開くのを待っています (${x.url})`;
        case "off":
          return x.command
            ? `止まっています。端末で起動し、ポートが開いたら ${x.url} を開く (${from})${cmd}`
            : `止まっています (${x.url})。command が無いので起動できません (${from})`;
        default:
          return `${x.url} をブラウザで開く (${from})${cmd}`;
      }
    }
    return `${x.url} をブラウザで開く (${from})`;
  }

  async function open(url: string) {
    try {
      await api.openUrl(url);
    } catch (e) {
      toast(errorText(e));
    }
  }
</script>

{#if items.length}
  <div class="bar" role="group" aria-label="関連ページ">
    {#each shown as x (x.url)}
      <button
        class="page"
        class:dev={x.kind === "dev"}
        onclick={() => (x.kind === "dev" && x.devIndex != null && devState(x) !== "unknown" ? ondev(x.devIndex) : open(x.url))}
        title={tip(x)}
      >
        {#if x.kind === "dev"}
          <span class="mark" aria-hidden="true">▶</span>
          {@const st = devState(x)}
          {#if st !== "unknown"}
            <span class="dot {st}" role="img" aria-label={st === "on" ? "動いている" : st === "wait" ? "起動中" : "止まっている"}></span>
          {/if}
        {:else}
          {#await api.linkIcon(x.url, x.file != null)}
            <span class="favicon"></span>
          {:then src}
            {#if src}<img class="favicon" {src} alt="" />{:else}<span class="favicon none"></span>{/if}
          {/await}
        {/if}
        <span class="name">{x.name}</span>
      </button>
    {/each}
    {#if rest > 0}
      <button onclick={() => (expanded = true)} title="残りの {rest} 件も出す">他 {rest}</button>
    {:else if expanded && items.length > FOLD}
      <button onclick={() => (expanded = false)} title="{FOLD} 件までに戻す">畳む</button>
    {/if}
    <button class="edit" onclick={onedit} title="概要タブの「関連ページ」で、足す・名前を変える・並べ替える">✎ 編集</button>
  </div>
{/if}

<style>
  .bar {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }

  .page {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    max-width: 160px;
  }

  .name {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* 開発サーバーは、ほかのページと頭の印で分ける */
  .mark {
    width: 16px;
    flex: none;
    text-align: center;
    font-size: 11px;
    color: var(--accent);
  }

  /* 開発サーバーが動いているか: 動いていれば塗った丸、止まっていれば白抜き、待っているあいだは点滅 */
  .dot {
    order: 10;
    width: 8px;
    height: 8px;
    flex: none;
    border-radius: 50%;
    box-sizing: border-box;
    border: 1.5px solid var(--st-low);
  }

  .dot.on {
    background: var(--st-good);
    border-color: var(--st-good);
  }

  .dot.wait {
    border-color: var(--st-good);
    animation: blink 1s steps(2) infinite;
  }

  @keyframes blink {
    50% {
      opacity: 0.2;
    }
  }

  .favicon {
    width: 16px;
    height: 16px;
    flex: none;
    object-fit: contain;
  }

  .favicon.none {
    border-radius: 50%;
    background: var(--surface-2);
    border: 1px solid var(--line);
    box-sizing: border-box;
  }

  .edit {
    margin-left: auto;
    color: var(--ink-2);
  }
</style>
