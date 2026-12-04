<script lang="ts">
  let { size = 16, label }: { size?: number; label?: string } = $props();
</script>

<svg
  class="spin"
  width={size}
  height={size}
  viewBox="0 0 16 16"
  role={label ? 'img' : undefined}
  aria-label={label}
  aria-hidden={label ? undefined : 'true'}
>
  <circle cx="8" cy="8" r="6.5" fill="none" stroke="currentColor" stroke-opacity="0.2" stroke-width="2" />
  <path d="M8 1.5a6.5 6.5 0 0 1 6.5 6.5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" />
</svg>

<style>
  .spin {
    flex: none;
    animation: turn 0.8s linear infinite;
  }
  @keyframes turn {
    to {
      transform: rotate(360deg);
    }
  }
</style>
