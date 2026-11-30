<script lang="ts">
  // repotether.toml の [[dev]] のコマンドを初めて起動するとき (と、コマンドが変わったとき) に、中身を見せて確かめる。
  // リポジトリのファイルに書いてあるコマンドがそのまま端末で動くので、クローンしただけのリポジトリで勝手に動かさない
  import type { DevEntry } from "$lib/api";

  let {
    dev,
    folder,
    onclose,
    onstart,
  }: { dev: DevEntry; folder: string; onclose: () => void; onstart: () => void } = $props();
</script>

<div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && onclose()}>
  <div class="dialog panel" role="dialog" aria-modal="true" aria-labelledby="dev-title">
    <h2 id="dev-title">▶ {dev.name} を起動</h2>

    <dl>
      <dt>コマンド</dt>
      <dd><code class="mono">{dev.command}</code></dd>
      <dt>場所</dt>
      <dd class="mono small">{folder}</dd>
      <dt>書いてある所</dt>
      <dd class="mono small">{dev.file}</dd>
    </dl>

    <p class="warn">
      このコマンドはリポジトリのファイルに書いてあり、端末でそのまま動きます。
      自分で書いた・中身を確かめたリポジトリのときだけ起動してください。
      一度起動すると、コマンドか場所が変わるまでは聞きません。
    </p>

    <div class="buttons">
      <button onclick={onclose}>やめる</button>
      <button class="primary" onclick={onstart}>▶ 起動</button>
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
    width: min(560px, calc(100vw - 32px));
    padding: 16px 20px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  h2 {
    margin: 0;
  }

  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: 4px 12px;
    margin: 0;
  }

  dt {
    color: var(--ink-2);
    font-size: 12px;
    padding-top: 2px;
  }

  dd {
    margin: 0;
    word-break: break-all;
  }

  code {
    display: block;
    padding: 4px 8px;
    background: var(--surface-2);
    border-radius: 4px;
    white-space: pre-wrap;
  }

  .warn {
    margin: 0;
    font-size: 13px;
    padding: 8px 10px;
    border-left: 3px solid var(--st-mid, #d08700);
    background: var(--surface-2);
  }

  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
</style>
