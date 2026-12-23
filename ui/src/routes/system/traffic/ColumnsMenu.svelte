<!-- Choose which traffic columns show, whether long text wraps, and reset widths. -->
<script lang="ts">
  import { system as copy } from '$lib/copy';
  import { COLUMN_IDS, toggleColumn, type ColumnPrefs } from './columns';

  interface Props {
    prefs: ColumnPrefs;
    onchange: (next: ColumnPrefs) => void;
    onreset: () => void;
  }
  let { prefs, onchange, onreset }: Props = $props();

  let menu: HTMLDetailsElement | undefined = $state();

  function closeOutside(e: PointerEvent) {
    if (menu?.open && !menu.contains(e.target as Node)) menu.open = false;
  }
  /** Tabbing out of the menu closes it, so it is not left over the table. */
  function closeOnLeave(e: FocusEvent) {
    // No new target (Safari does not focus a clicked checkbox) is not leaving.
    const to = e.relatedTarget as Node | null;
    if (menu?.open && to && !menu.contains(to)) menu.open = false;
  }
  function closeOnEscape(e: KeyboardEvent) {
    if (e.key === 'Escape' && menu?.open) {
      menu.open = false;
      menu.querySelector('summary')?.focus();
    }
  }
</script>

<svelte:window onpointerdown={closeOutside} onkeydown={closeOnEscape} />

<details class="menu" bind:this={menu} onfocusout={closeOnLeave}>
  <summary class="btn btn-sm">{copy.traffic.columnsMenu}</summary>
  <div class="panel">
    <fieldset>
      <legend class="visually-hidden">{copy.traffic.columnsMenu}</legend>
      {#each COLUMN_IDS as id (id)}
        {@const on = prefs.shown.includes(id)}
        <label class="check">
          <input
            type="checkbox"
            checked={on}
            disabled={on && prefs.shown.length === 1}
            onchange={() => onchange({ ...prefs, shown: toggleColumn(prefs.shown, id) })}
          />
          {copy.traffic.columns[id]}
        </label>
      {/each}
    </fieldset>
    <hr />
    <label class="check">
      <input
        type="checkbox"
        checked={prefs.wrap}
        onchange={(e) => onchange({ ...prefs, wrap: e.currentTarget.checked })}
      />
      {copy.traffic.wrap}
    </label>
    <button class="btn btn-sm reset" type="button" onclick={onreset}>
      {copy.traffic.resetColumns}
    </button>
  </div>
</details>

<style>
  .menu {
    position: relative;
  }
  summary {
    list-style: none;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  .panel {
    position: absolute;
    right: 0;
    top: calc(100% + 4px);
    z-index: 5;
    min-width: 13rem;
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: var(--bg);
    box-shadow: 0 6px 20px rgb(0 0 0 / 0.12);
  }
  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 3px 0;
    font-size: var(--text-sm);
    cursor: pointer;
    white-space: nowrap;
  }
  hr {
    margin: var(--space-2) 0;
    border: 0;
    border-top: 1px solid var(--rule);
  }
  .reset {
    margin-top: var(--space-2);
    width: 100%;
  }
</style>
