<script lang="ts">
  import { lang, t, type Lang } from "../lib/i18n";
  import { setTheme, theme, type Theme } from "../lib/prefs/prefs";
  import Button from "../ui/Button.svelte";
  import Flag from "../ui/Flag.svelte";
  import Icon from "../ui/Icon.svelte";
  import Section from "../ui/Section.svelte";
  import Segmented from "../ui/Segmented.svelte";

  interface Props {
    /** Who is logged in. */
    user?: string | null;
  }
  let { user = null }: Props = $props();

  const initials = $derived(user ? [...user].slice(0, 2).join("").toUpperCase() : "·");
  const ICONS = { system: "monitor", light: "sun", dark: "moon" } as const;
  const themes = $derived([
    { value: "system", label: t("view.theme.system") },
    { value: "light", label: t("view.theme.light") },
    { value: "dark", label: t("view.theme.dark") },
  ]);
  // The same short names in either language: whoever switched by mistake still finds the way back.
  const langs = $derived([
    { value: "ru", label: "RU", title: t("view.lang.ru") },
    { value: "en", label: "EN", title: t("view.lang.en") },
  ]);
</script>

<Section title={t("settings.account")}>
  <div class="account">
    <span class="avatar" aria-hidden="true">{initials}</span>
    <span class="who">
      {#if user}<b title={user}>{user}</b>{/if}
      <span class="role">{t("user.role.admin")}</span>
    </span>
    <form action="/logout" method="post">
      <Button type="submit"><Icon name="logout" size={16} />{t("top.logout")}</Button>
    </form>
  </div>
</Section>

<!-- Applied at once: no footer. -->
<Section title={t("view.title")}>
  <div class="row">
    <span class="label">{t("view.theme")}</span>
    <Segmented label={t("view.theme")} options={themes} bind:value={() => theme.current, (v) => setTheme(v as Theme)}>
      {#snippet item(o)}<Icon name={ICONS[o.value as Theme]} size={16} />{o.label}{/snippet}
    </Segmented>
  </div>
  <div class="row">
    <span class="label">{t("view.lang")}</span>
    <Segmented label={t("view.lang")} options={langs} bind:value={() => lang.current, (v) => lang.set(v as Lang)}>
      {#snippet item(o)}<Flag code={o.value as Lang} />{o.label}{/snippet}
    </Segmented>
  </div>
</Section>

<style>
  .account {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .avatar {
    display: grid;
    place-items: center;
    flex: none;
    width: 40px;
    height: 40px;
    border-radius: 50%;
    background: var(--seg-on);
    color: var(--text);
    font-size: var(--text-size-md);
    font-weight: 600;
  }
  .who {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }
  .who b {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .role {
    color: var(--muted);
    font-size: var(--text-size-sm);
  }
  form {
    display: flex;
    flex: none;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px 16px;
  }
  .label {
    font-size: var(--text-size-base);
  }
</style>
