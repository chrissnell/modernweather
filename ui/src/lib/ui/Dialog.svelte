<!--
  A modal on the native <dialog>: focus trap, Escape and backdrop come from the browser.
  `open` is bindable; every way of closing sets it false.
-->
<script lang="ts">
  import type { Snippet } from 'svelte';
  interface Props {
    open: boolean;
    title: string;
    children?: Snippet;
    actions?: Snippet;
    onclose?: () => void;
    /** `alertdialog` for a confirmation of something destructive. */
    role?: 'dialog' | 'alertdialog';
  }
  let { open = $bindable(), title, children, actions, onclose, role = 'dialog' }: Props = $props();
  let el: HTMLDialogElement | undefined = $state();
  const id = $props.id();

  $effect(() => {
    if (!el) return;
    if (open && !el.open) el.showModal();
    if (!open && el.open) el.close();
  });
</script>

<dialog
  bind:this={el}
  {role}
  aria-labelledby={`${id}-t`}
  aria-describedby={children ? `${id}-b` : undefined}
  onclose={() => {
    open = false;
    onclose?.();
  }}
  onclick={(e) => {
    if (e.target === el) el?.close();
  }}
>
  <div class="inner">
    <h2 id={`${id}-t`}>{title}</h2>
    {#if children}<div class="body" id={`${id}-b`}>{@render children()}</div>{/if}
    {#if actions}<div class="actions">{@render actions()}</div>{/if}
  </div>
</dialog>

<style>
  dialog {
    border: 1px solid var(--rule);
    border-radius: 10px;
    padding: 0;
    width: min(480px, calc(100vw - 32px));
    background: var(--bg);
    color: var(--ink);
    box-shadow: var(--overlay-shadow);
  }
  dialog::backdrop {
    background: rgba(17, 20, 24, 0.4);
  }
  dialog[open] {
    animation: rise 180ms var(--ease);
  }
  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(6px);
    }
  }
  .inner {
    padding: var(--space-5);
  }
  .body {
    margin-top: var(--space-2);
    color: var(--ink-2);
  }
  .body :global(p + p) {
    margin-top: var(--space-2);
  }
  .actions {
    margin-top: var(--space-5);
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
  }
</style>
