<script lang="ts">
  /**
   * Shown when the UI is opened in a plain browser (e.g. the Vite dev server
   * URL `http://localhost:1420/`). Agent Portal is desktop-only: there is no
   * browser portal and no admin-password login (PLAN.md §1). The desktop app's
   * window is a separate native window served by the same Vite server; opening
   * the URL in Chrome does not open the app.
   */
</script>

<main class="notice">
  <div class="card">
    <h1>Agent Portal is a desktop app</h1>
    <p class="lead">
      This browser tab is only the Vite dev server. The app itself runs in its
      own native window — look for <strong>Agent Portal</strong> in the taskbar
      or press
      <kbd>Alt</kbd>+<kbd>Tab</kbd>.
    </p>
    <p class="hint">
      There is no web portal and no admin password. If you ran <code
        >pnpm tauri dev</code
      >, switch to the app window; if it did not appear, check the terminal for
      errors.
    </p>
  </div>
</main>

<style>
  .notice {
    display: grid;
    place-items: center;
    min-height: 100vh;
    padding: var(--sp-8);
    background: var(--bg);
    color: var(--text);
    font-family: var(--font-ui);
  }
  .card {
    max-width: 560px;
    padding: var(--sp-8);
    border: var(--border-w) solid var(--border);
    border-radius: var(--radius-lg);
    background: var(--surface);
  }
  h1 {
    margin: 0 0 var(--sp-4);
    font-size: var(--fs-title-md);
    line-height: var(--lh-title-md);
  }
  .lead {
    margin: 0 0 var(--sp-4);
    color: var(--text);
    line-height: 1.5;
  }
  .hint {
    margin: 0;
    color: var(--text-2);
    font-size: var(--fs-body-sm);
    line-height: 1.5;
  }
  code,
  kbd {
    font-family: var(--font-mono);
    font-size: 0.92em;
    padding: 1px 5px;
    border-radius: var(--radius-xs);
    background: var(--surface-2);
    border: var(--border-w) solid var(--border);
  }
</style>
